//! Çoklu-IDE MCP yapılandırma içe aktarıcısı: JSON (`mcpServers`) ve `claude mcp add ...`.

use crate::{McpPermissionMode, McpRegistryStore, McpServerDef, RESERVED_SERVER_NAMES};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

pub fn is_valid_mcp_server_name(name: &str) -> bool {
    let t = name.trim();
    !t.is_empty()
        && t.len() <= 128
        && !t.contains("..")
        && !t.starts_with('.')
        && t.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

pub fn has_control_chars(s: &str) -> bool {
    s.chars().any(|c| c.is_control())
}

const MAX_IMPORT_CONFIG_BYTES: usize = 1024 * 1024;

/// Tırnak duyarlı CLI token ayrıştırıcı (boşluklu dosya yollarını korur; kapatılmamış tırnağı reddeder).
pub fn split_cli_tokens(raw: &str) -> Result<Vec<String>, String> {
    let mut tokens = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        match quote {
            Some('"') if c == '\\' => {
                cur.push(chars.next_if(|&next| next == '"' || next == '\\').unwrap_or(c));
            }
            Some(q) if c == q => {
                quote = None;
            }
            Some(_) => cur.push(c),
            None if c == '"' || c == '\'' => {
                quote = Some(c);
            }
            None if c.is_whitespace() => {
                if !cur.is_empty() {
                    tokens.push(std::mem::take(&mut cur));
                }
            }
            None => cur.push(c),
        }
    }
    if quote.is_some() {
        return Err("Kapatılmamış tırnak işareti.".into());
    }
    if !cur.is_empty() {
        tokens.push(cur);
    }
    Ok(tokens)
}

/// Hazır yapılandırmadaki bir ad Minus'un kendi ad alanına denk gelirse sonek alır; yoksa araçları hiç çağrılamazdı.
fn usable_name(raw: &str) -> Result<String, String> {
    let name = raw.trim();
    if !is_valid_mcp_server_name(name) {
        return Err(format!("Geçersiz MCP sunucu adı: '{name}'"));
    }
    let reserved = RESERVED_SERVER_NAMES.iter().any(|r| r.eq_ignore_ascii_case(name));
    Ok(if reserved { format!("{name}-mcp") } else { name.to_string() })
}

/// JSON'daki değişkenler metin olmalıdır; sayı ve mantıksal değer metne çevrilir.
fn string_map(name: &str, field: &str, value: Option<&Value>) -> Result<BTreeMap<String, String>, String> {
    let empty = Map::new();
    let entries = match value {
        None | Some(Value::Null) => &empty,
        Some(Value::Object(map)) => map,
        Some(_) => return Err(format!("'{name}' için '{field}' bir nesne olmalı.")),
    };
    entries.iter().map(|(key, value)| match value {
        Value::String(text) => Ok((key.clone(), text.clone())),
        Value::Number(_) | Value::Bool(_) => Ok((key.clone(), value.to_string())),
        _ => Err(format!("'{name}' için '{field}.{key}' metin olmalı.")),
    }).collect()
}

fn from_json(raw_name: &str, cfg: &Value) -> Result<(McpServerDef, bool, Vec<String>), String> {
    let name = usable_name(raw_name)?;
    let text = |keys: &[&str]| keys.iter().find_map(|k| cfg.get(*k)?.as_str()).unwrap_or_default().trim().to_string();
    let args = match cfg.get("args") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(items)) => items.iter().map(|i| i.as_str().map(String::from)).collect::<Option<_>>()
            .ok_or_else(|| format!("'{name}' argümanları yalnızca metin olabilir."))?,
        Some(_) => return Err(format!("'{name}' için 'args' bir dizi olmalı.")),
    };
    let def = McpServerDef {
        command: text(&["command"]),
        args,
        env: string_map(&name, "env", cfg.get("env"))?,
        url: text(&["url", "serverUrl", "httpUrl"]),
        headers: string_map(&name, "headers", cfg.get("headers"))?,
        name,
    };
    let enabled = cfg.get("disabled").and_then(Value::as_bool).map(|off| !off).or_else(|| cfg.get("enabled")?.as_bool()).unwrap_or(true);
    let known = ["command", "args", "env", "url", "serverUrl", "httpUrl", "headers", "type", "transport", "disabled", "enabled", "name"];
    let ignored = cfg.as_object().into_iter().flatten().map(|(k, _)| k).filter(|k| !known.contains(&k.as_str())).map(|k| format!("{}.{k}", def.name)).collect();
    Ok((def, enabled, ignored))
}

/// `claude mcp add [bayraklar] <ad> [bayraklar] [--] <komut veya adres> [argümanlar]`.
fn from_cli(rest: &str) -> Result<McpServerDef, String> {
    const USAGE: &str = "Kullanım: claude mcp add [bayraklar] <ad> [--] <komut veya adres> [argümanlar...]";
    let mut def = McpServerDef::default();
    let mut transport = String::new();
    let mut words: Vec<String> = Vec::new();
    let mut tokens = split_cli_tokens(rest)?.into_iter().peekable();
    while let Some(token) = tokens.next() {
        // Komut başladıktan sonraki her şey sunucunun kendi argümanıdır; adresin argümanı olmaz.
        let in_command = words.get(1).is_some_and(|target| !is_address(&transport, target));
        if token == "--" || in_command {
            if in_command {
                words.push(token);
            }
            words.extend(tokens);
            break;
        }
        let (flag, inline) = match token.split_once('=') {
            Some((flag, value)) if flag.starts_with("--") => (flag.to_string(), Some(value.to_string())),
            _ => (token.clone(), None),
        };
        let mut value = || inline.clone().or_else(|| tokens.next()).ok_or_else(|| format!("'{flag}' bir değer ister. {USAGE}"));
        match flag.as_str() {
            "--transport" | "-t" => transport = value()?,
            "--scope" | "-s" => drop(value()?),
            "--env" | "-e" => {
                let first = value()?;
                let (key, text) = first.split_once('=').ok_or_else(|| format!("'{first}' AD=değer biçiminde olmalı."))?;
                def.env.insert(key.into(), text.into());
                // Tek bayrak birden çok değişken taşıyabilir: `-e A=1 B=2`.
                while let Some((key, text)) = tokens.peek().filter(|_| inline.is_none()).and_then(|t| t.split_once('=')).filter(|(k, _)| is_env_name(k)) {
                    def.env.insert(key.into(), text.into());
                    tokens.next();
                }
            }
            "--header" | "-H" => {
                let text = value()?;
                let (key, text) = text.split_once(':').ok_or("Başlık 'Ad: değer' biçiminde olmalı.")?;
                def.headers.insert(key.trim().into(), text.trim().into());
            }
            other if other.starts_with('-') => return Err(format!("Tanınmayan bayrak: {other}. {USAGE}")),
            _ => words.push(token),
        }
    }
    let mut words = words.into_iter();
    let (Some(name), Some(target)) = (words.next(), words.next()) else {
        return Err(USAGE.into());
    };
    def.name = usable_name(&name)?;
    if is_address(&transport, &target) {
        def.url = target;
    } else {
        def.command = target;
        def.args = words.collect();
    }
    Ok(def)
}

fn is_address(transport: &str, target: &str) -> bool {
    matches!(transport, "http" | "sse" | "streamable-http") || target.starts_with("http://") || target.starts_with("https://")
}

fn is_env_name(text: &str) -> bool {
    !text.is_empty() && !text.starts_with(|c: char| c.is_ascii_digit()) && text.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Claude Desktop, Cursor, VS Code JSON (`mcpServers`, `servers`) veya `claude mcp add ...` metnini kaydeder.
/// `${VAR}` yer tutucuları açılmadan saklanır. Ya hepsi kaydedilir ya hiçbiri.
pub fn import_mcp_config(store: &McpRegistryStore, raw: &str) -> Result<Value, String> {
    if raw.len() > MAX_IMPORT_CONFIG_BYTES {
        return Err(format!("MCP yapılandırması çok büyük (en fazla {MAX_IMPORT_CONFIG_BYTES} bayt)."));
    }
    let trimmed = raw.trim_start_matches('\u{feff}').trim();
    if trimmed.is_empty() {
        return Err("Boş MCP yapılandırması.".into());
    }
    let mut found = Vec::new();
    let mut ignored = Vec::new();
    if trimmed.starts_with('{') {
        let config: Value = serde_json::from_str(trimmed).map_err(|e| format!("JSON hatası: {e}"))?;
        let servers = config.get("mcpServers").or_else(|| config.get("servers")).unwrap_or(&config).as_object()
            .ok_or("Geçerli mcpServers nesnesi bulunamadı.")?;
        for (name, cfg) in servers {
            let (def, enabled, unused) = from_json(name, cfg)?;
            ignored.extend(unused);
            found.push((def, enabled));
        }
    } else if let Some(rest) = trimmed.strip_prefix("claude mcp add ") {
        found.push((from_cli(rest)?, true));
    } else {
        return Err("Desteklenen format: JSON (`mcpServers`) veya `claude mcp add ...`".into());
    }
    store.upsert_all(&found, McpPermissionMode::AskBeforeChanges)?;
    let names: Vec<&str> = found.iter().map(|(def, _)| def.name.as_str()).collect();
    Ok(json!({ "ok": true, "imported": names, "ignored_fields": ignored }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imports_both_json_and_claude_cli_mcp_configs() {
        let tmp = std::env::temp_dir().join(format!("minus_mcp_imp_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let store = McpRegistryStore::new(&tmp);

        let r1 = import_mcp_config(
            &store,
            r#"{"mcpServers":{"docs":{"command":"npx","args":["-y","@docs/mcp"]}}}"#,
        )
        .unwrap();
        assert_eq!(r1["imported"][0], json!("docs"));

        let r2 = import_mcp_config(&store, "claude mcp add git uvx mcp-server-git").unwrap();
        assert_eq!(r2["imported"][0], json!("git"));

        let r3 = import_mcp_config(&store, "claude mcp add fs -- npx -y @mcp/fs").unwrap();
        assert_eq!(r3["imported"][0], json!("fs"));
        let list = store.list().unwrap();
        let fs_entry = list.iter().find(|x| x["name"] == json!("fs")).unwrap();
        assert_eq!(fs_entry["command"], json!("npx"));
        assert_eq!(fs_entry["args_list"], json!(["-y", "@mcp/fs"]));
        assert!(store.delete("fs").unwrap());

        // Tırnaklı boşluklu yol ayrıştırma
        let r4 = import_mcp_config(
            &store,
            r#"claude mcp add custom -- "C:\Program Files\node\node.exe" "C:\My Scripts\srv.js""#,
        )
        .unwrap();
        assert_eq!(r4["imported"][0], json!("custom"));
        let list2 = store.list().unwrap();
        let custom = list2.iter().find(|x| x["name"] == json!("custom")).unwrap();
        assert_eq!(custom["command"], json!(r"C:\Program Files\node\node.exe"));
        assert_eq!(custom["args_list"], json!([r"C:\My Scripts\srv.js"]));

        // Güvenlik regresyonları: path-traversal sunucu adı, '..' adı, kontrol karakterli JSON/CLI ve kapatılmamış tırnak reddedilmeli
        assert!(import_mcp_config(&store, r#"{"mcpServers":{"../evil":{"command":"npx"}}}"#).is_err());
        assert!(import_mcp_config(&store, r#"{"mcpServers":{"..":{"command":"npx"}}}"#).is_err());
        assert!(import_mcp_config(&store, r#"{"mcpServers":{"badjson":{"command":"npx","args":["\u0007evil"]}}}"#).is_err());
        assert!(import_mcp_config(&store, "claude mcp add ../bad npx -y x").is_err());
        assert!(import_mcp_config(&store, "claude mcp add badarg npx -y \x07evil").is_err());
        assert!(import_mcp_config(&store, "claude mcp add unclosed \"C:\\Program Files\\node.exe").is_err());

        // ${VAR} içe aktarmada düz metne açılmadan ham saklanmalı ve sunucu adı trim edilmeli
        let r5 = import_mcp_config(
            &store,
            r#"{"mcpServers":{"  envsrv  ":{"command":"npx","args":["--home","${HOME}"]}}}"#,
        )
        .unwrap();
        assert_eq!(r5["imported"][0], json!("envsrv"));
        let list3 = store.list().unwrap();
        let envsrv = list3.iter().find(|x| x["name"] == json!("envsrv")).unwrap();
        assert_eq!(envsrv["args_list"], json!(["--home", "${HOME}"]));
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn p12_mcp_importer_flags_size_cap_and_recreated_db() {
        let tmp = std::env::temp_dir().join(format!("minus_p12_mcp_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let store = McpRegistryStore::new(&tmp);

        // P12-5: claude mcp add --transport/-s/--env bayrakları ve 1 MiB boyut sınırı
        let r = import_mcp_config(
            &store,
            "claude mcp add --transport stdio -s user --env FOO=bar mytool -- npx -y @mcp/mytool",
        )
        .unwrap();
        assert_eq!(r["imported"][0], json!("mytool"));
        let found = store.list().unwrap().into_iter().find(|x| x["name"] == json!("mytool")).unwrap();
        assert_eq!(found["command"], json!("npx"));
        assert_eq!(found["args_list"], json!(["-y", "@mcp/mytool"]));

        let oversized = format!(
            "{{\"mcpServers\":{{\"a\":{{\"command\":\"{}\"}}}}}}",
            "x".repeat(MAX_IMPORT_CONFIG_BYTES + 64)
        );
        assert!(import_mcp_config(&store, &oversized).is_err(), "1 MiB üstü config reddedilmeli");

        // P12-2: DB silinip aynı yolda yeniden oluşturulduğunda bayat INIT_DBS hatası olmamalı
        let db_file = tmp.join("veri").join("mcp_servers.db");
        let _ = std::fs::remove_file(&db_file);
        store
            .upsert_all(&[(McpServerDef { name: "recreated".into(), command: "uvx".into(), ..Default::default() }, true)], McpPermissionMode::AskBeforeChanges)
            .unwrap();
        assert!(store.list().unwrap().iter().any(|x| x["name"] == json!("recreated")));

        // P12-1: normal SKILL.md okunabilmeli
        let skill_dir = tmp.join("demo_skill");
        std::fs::create_dir_all(&skill_dir).unwrap();
        std::fs::write(skill_dir.join("SKILL.md"), "# Demo\npython ${CLAUDE_SKILL_DIR}/is.py").unwrap();
        let text = crate::server::read_skill_md_bounded(&skill_dir).unwrap();
        let script = format!("{}/is.py", skill_dir.to_string_lossy().replace('\\', "/"));
        assert!(text.contains(&script) && !text.contains("CLAUDE_SKILL_DIR"), "{text}");

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn variables_addresses_and_headers_survive_the_import() {
        let tmp = std::env::temp_dir().join(format!("minus_mcp_fields_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let store = McpRegistryStore::new(&tmp);
        let get = |name: &str| store.list().unwrap().into_iter().find(|x| x["name"] == name).unwrap_or_else(|| panic!("{name} yok"));
        let done = import_mcp_config(&store, r#"{"mcpServers":{
            "git":{"command":"npx","args":["-y","x"],"env":{"GITHUB_TOKEN":"${GITHUB_TOKEN}","PORT":8080},"cwd":"C:/proje"},
            "uzak":{"type":"http","url":"https://ornek.test/mcp","headers":{"Authorization":"Bearer ${TOKEN}"},"disabled":true},
            "memory":{"command":"npx"}}}"#).unwrap();
        assert_eq!(done["ignored_fields"], json!(["git.cwd"]), "desteklenmeyen alan sessizce yutulmamalı");
        assert_eq!(get("git")["env"], json!({ "GITHUB_TOKEN": "${GITHUB_TOKEN}", "PORT": "8080" }));
        let remote = get("uzak");
        assert_eq!((remote["url"].clone(), remote["enable"].clone()), (json!("https://ornek.test/mcp"), json!(false)));
        assert_eq!(remote["headers"]["Authorization"], "Bearer ${TOKEN}");
        get("memory-mcp");

        import_mcp_config(&store, r#"claude mcp add -e A=1 B=2 --env=C=3 kutu -- npx -y pkg --env X=Y -- son"#).unwrap();
        let cli = get("kutu");
        assert_eq!((cli["env"].clone(), cli["args_list"].clone()), (json!({ "A": "1", "B": "2", "C": "3" }), json!(["-y", "pkg", "--env", "X=Y", "--", "son"])));
        import_mcp_config(&store, r#"claude mcp add --transport http sentry https://mcp.ornek.test/mcp --header "X-Api-Key: abc:d""#).unwrap();
        let http = get("sentry");
        assert_eq!((http["url"].clone(), http["command"].clone(), http["headers"].clone()), (json!("https://mcp.ornek.test/mcp"), json!(""), json!({ "X-Api-Key": "abc:d" })));

        let before = store.list().unwrap().len();
        assert!(import_mcp_config(&store, r#"{"mcpServers":{"iyi":{"command":"npx"},"kotu":{"args":["x"]}}}"#).is_err());
        assert!(import_mcp_config(&store, "claude mcp add --bilinmez x y").is_err());
        assert_eq!(store.list().unwrap().len(), before, "hatalı içe aktarma hiçbir şey bırakmamalı");
        let _ = std::fs::remove_dir_all(&tmp);
    }
}

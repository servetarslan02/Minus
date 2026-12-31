//! Çoklu-IDE MCP yapılandırma içe aktarıcı (JSON `mcpServers` & `claude mcp add ...`)
//! ve `stdio` JSON-RPC 2.0 MCP sunucu döngüsü (`Minus.exe mcp-stdio`).

use crate::{handle_mcp_jsonrpc_full, McpPermissionMode, McpRegistryStore};
use minus_rag::RagStore;
use serde_json::{json, Value};
use std::{
    io::{self, BufRead, Write},
    path::Path,
};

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
const MAX_STDIO_DRAIN_BYTES: usize = 16 * 1024 * 1024;

/// Tırnak duyarlı CLI token ayrıştırıcı (boşluklu dosya yollarını korur; kapatılmamış tırnağı reddeder).
fn split_cli_tokens(raw: &str) -> Result<Vec<String>, String> {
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

/// Claude Desktop, Cursor, VS Code JSON (`mcpServers`) veya `claude mcp add [bayraklar] <ad> [--] <komut> ...`
/// metnini ayrıştırıp `mcp_servers.db` içine kaydeder (`${VAR}` yer tutucularını düz metne açmadan saklar).
pub fn import_mcp_config(store: &McpRegistryStore, raw: &str) -> Result<Value, String> {
    if raw.len() > MAX_IMPORT_CONFIG_BYTES {
        return Err(format!(
            "MCP yapılandırması çok büyük (en fazla {} bayt).",
            MAX_IMPORT_CONFIG_BYTES
        ));
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Boş MCP yapılandırması.".into());
    }
    let mut imported = Vec::new();

    if trimmed.starts_with('{') {
        let val: Value = serde_json::from_str(trimmed).map_err(|e| format!("JSON hatası: {e}"))?;
        let servers = val
            .get("mcpServers")
            .or_else(|| val.get("servers"))
            .unwrap_or(&val)
            .as_object()
            .ok_or_else(|| "Geçerli mcpServers nesnesi bulunamadı.".to_string())?;
        for (raw_name, cfg) in servers {
            let name = raw_name.trim();
            if !is_valid_mcp_server_name(name) {
                return Err(format!("Geçersiz MCP sunucu adı: '{name}'"));
            }
            let cmd = cfg
                .get("command")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .trim();
            if cmd.is_empty() {
                return Err(format!("'{name}' sunucusu için 'command' eksik."));
            }
            if has_control_chars(cmd) {
                return Err(format!("'{name}' komutunda kontrol karakteri engellendi."));
            }
            let mut args = Vec::new();
            if let Some(arr) = cfg.get("args").and_then(|v| v.as_array()) {
                for item in arr {
                    let Some(s) = item.as_str() else {
                        return Err(format!("'{name}' argümanları yalnızca metin olabilir."));
                    };
                    if has_control_chars(s) {
                        return Err(format!("'{name}' argümanında kontrol karakteri engellendi."));
                    }
                    args.push(s.to_string());
                }
            }
            store.upsert(name, cmd, &args, McpPermissionMode::AskBeforeChanges)?;
            imported.push(name.to_string());
        }
    } else if let Some(rest) = trimmed.strip_prefix("claude mcp add ") {
        let raw_toks = split_cli_tokens(rest)?;
        // --transport/-t, --scope/-s, --env/-e gibi ön bayrakları atla, `--` ayırıcısından sonrasını olduğu gibi koru
        let mut positional = Vec::new();
        let mut i = 0usize;
        let mut after_sep = false;
        while i < raw_toks.len() {
            let t = &raw_toks[i];
            if !after_sep && t == "--" {
                after_sep = true;
                i += 1;
                continue;
            }
            if !after_sep && positional.is_empty() {
                if matches!(t.as_str(), "--transport" | "-t" | "--scope" | "-s" | "--env" | "-e") {
                    i += 2;
                    continue;
                }
                if t.starts_with("--transport=") || t.starts_with("--scope=") || t.starts_with("--env=") {
                    i += 1;
                    continue;
                }
            }
            positional.push(t.clone());
            i += 1;
        }
        if positional.len() < 2 {
            return Err("Kullanım: claude mcp add [bayraklar] <ad> [--] <komut> [argümanlar...]".into());
        }
        let name = positional[0].trim().to_string();
        if !is_valid_mcp_server_name(&name) {
            return Err(format!("Geçersiz MCP sunucu adı: '{name}'"));
        }
        if positional[1].trim().is_empty() || positional[1..].iter().any(|t| has_control_chars(t)) {
            return Err("Geçersiz MCP komutu veya argümanı (kontrol karakteri engellendi).".into());
        }
        store.upsert(&name, &positional[1], &positional[2..], McpPermissionMode::AskBeforeChanges)?;
        imported.push(name);
    } else {
        return Err("Desteklenen format: JSON (`mcpServers`) veya `claude mcp add ...`".into());
    }

    Ok(json!({ "ok": true, "imported": imported }))
}

/// Satır bazlı `stdio` MCP sunucu döngüsü (`Minus.exe mcp-stdio`, geriye dönük uyumlu sarmalayıcı).
pub fn run_mcp_stdio_loop(memory_db: &Path, notes_dir: &Path, rag: &RagStore) {
    let data_dir = memory_db.parent().and_then(|p| p.parent()).unwrap_or(notes_dir);
    let beceriler = data_dir.join("beceriler");
    let skills_dir = if beceriler.is_dir() {
        beceriler
    } else {
        data_dir.join("skills")
    };
    run_mcp_stdio_loop_full(data_dir, memory_db, notes_dir, &skills_dir, rag);
}

/// Test edilebilir `BufRead`/`Write` tabanlı MCP JSON-RPC 2.0 satır döngüsü:
/// 4 MB satır tavanı, 16 MB sınırlı drain, strict UTF-8 (-32700) ve BrokenPipe'ta temiz çıkış.
pub(crate) fn run_mcp_stdio_io<R: BufRead, W: Write>(
    mut reader: R,
    mut writer: W,
    data_dir: &Path,
    memory_db: &Path,
    notes_dir: &Path,
    skills_dir: &Path,
    rag: &RagStore,
) {
    use std::io::Read;
    const MAX_STDIO_LINE_BYTES: u64 = 4 * 1024 * 1024;
    let mut buf = Vec::with_capacity(4096);
    loop {
        buf.clear();
        let n = match (&mut reader).take(MAX_STDIO_LINE_BYTES + 1).read_until(b'\n', &mut buf) {
            Ok(n) => n,
            Err(_) => break,
        };
        if n == 0 {
            break;
        }
        if (buf.len() as u64) > MAX_STDIO_LINE_BYTES {
            // Satırın geri kalanını sınırlı biçimde `\n` veya EOF'a kadar boşalt
            let mut drain_exceeded = false;
            if !buf.ends_with(b"\n") {
                let mut drained = 0usize;
                let mut drain = Vec::with_capacity(4096);
                loop {
                    drain.clear();
                    match (&mut reader).take(65_536).read_until(b'\n', &mut drain) {
                        Ok(0) | Err(_) => break,
                        Ok(k) => {
                            drained = drained.saturating_add(k);
                            if drain.ends_with(b"\n") {
                                break;
                            }
                            if drained >= MAX_STDIO_DRAIN_BYTES {
                                drain_exceeded = true;
                                break;
                            }
                        }
                    }
                }
            }
            let err_resp = json!({
                "jsonrpc": "2.0",
                "id": Value::Null,
                "error": { "code": -32600, "message": "İstek satırı 4 MB sınırını aşıyor." }
            });
            if writeln!(writer, "{err_resp}").is_err() || writer.flush().is_err() {
                break;
            }
            if drain_exceeded {
                break;
            }
            continue;
        }
        let line = match std::str::from_utf8(&buf) {
            Ok(s) => s,
            Err(_) => {
                let err_resp = json!({
                    "jsonrpc": "2.0",
                    "id": Value::Null,
                    "error": { "code": -32700, "message": "Geçersiz UTF-8 JSON-RPC isteği." }
                });
                if writeln!(writer, "{err_resp}").is_err() || writer.flush().is_err() {
                    break;
                }
                continue;
            }
        };
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        match serde_json::from_str::<Value>(t) {
            Ok(req) => {
                if req.is_object() && req.get("id").is_none() {
                    continue;
                }
                let resp = handle_mcp_jsonrpc_full(&req, data_dir, memory_db, notes_dir, skills_dir, rag);
                if writeln!(writer, "{}", serde_json::to_string(&resp).unwrap_or_default()).is_err()
                    || writer.flush().is_err()
                {
                    break;
                }
            }
            Err(_) => {
                let err_resp = json!({
                    "jsonrpc": "2.0",
                    "id": Value::Null,
                    "error": { "code": -32700, "message": "JSON-RPC parse hatası." }
                });
                if writeln!(writer, "{err_resp}").is_err() || writer.flush().is_err() {
                    break;
                }
            }
        }
    }
}

/// Tam yollarla (`data_dir`, `skills_dir`) `stdio` MCP sunucu döngüsü (4 MB satır tavanı + drain + JSON-RPC 2.0).
pub fn run_mcp_stdio_loop_full(
    data_dir: &Path,
    memory_db: &Path,
    notes_dir: &Path,
    skills_dir: &Path,
    rag: &RagStore,
) {
    let stdin = io::stdin();
    let handle = stdin.lock();
    let stdout = io::stdout();
    run_mcp_stdio_io(handle, stdout, data_dir, memory_db, notes_dir, skills_dir, rag);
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
        let list = store.list();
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
        let list2 = store.list();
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
        let list3 = store.list();
        let envsrv = list3.iter().find(|x| x["name"] == json!("envsrv")).unwrap();
        assert_eq!(envsrv["args_list"], json!(["--home", "${HOME}"]));
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn p12_mcp_importer_flags_size_cap_stdio_utf8_broken_pipe_and_recreated_db() {
        use std::io::Cursor;

        struct BrokenPipeWriter;
        impl Write for BrokenPipeWriter {
            fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
                Err(io::Error::new(io::ErrorKind::BrokenPipe, "broken pipe"))
            }
            fn flush(&mut self) -> io::Result<()> {
                Err(io::Error::new(io::ErrorKind::BrokenPipe, "broken pipe"))
            }
        }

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
        let found = store.list().into_iter().find(|x| x["name"] == json!("mytool")).unwrap();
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
            .upsert("recreated", "uvx", &["pkg".to_string()], McpPermissionMode::AskBeforeChanges)
            .unwrap();
        assert!(store.list().iter().any(|x| x["name"] == json!("recreated")));

        // P12-4: geçersiz UTF-8 -> -32700 Parse Error, ardından geçerli ping çalışmalı
        let rag = RagStore::new(&tmp);
        let mdb = tmp.join("m.db");
        let mut input = Vec::new();
        input.extend_from_slice(b"\xff\xfe\xfd\n");
        input.extend_from_slice(b"{\"jsonrpc\":\"2.0\",\"id\":42,\"method\":\"ping\"}\n");
        let mut out = Vec::new();
        run_mcp_stdio_io(Cursor::new(input), &mut out, &tmp, &mdb, &tmp, &tmp, &rag);
        let out_s = String::from_utf8(out).unwrap();
        let lines: Vec<Value> = out_s.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0]["error"]["code"], json!(-32700));
        assert_eq!(lines[1]["id"], json!(42));

        // P12-4: BrokenPipe yazıcıda döngü temiz sonlanmalı
        let ping_in = b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}\n{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"ping\"}\n";
        run_mcp_stdio_io(Cursor::new(&ping_in[..]), BrokenPipeWriter, &tmp, &mdb, &tmp, &tmp, &rag);

        // P12-1: normal SKILL.md okunabilmeli
        let skill_dir = tmp.join("demo_skill");
        std::fs::create_dir_all(&skill_dir).unwrap();
        std::fs::write(skill_dir.join("SKILL.md"), "# Demo\npython ${CLAUDE_SKILL_DIR}/is.py").unwrap();
        let text = crate::read_skill_md_bounded(&skill_dir).unwrap();
        let script = format!("{}/is.py", skill_dir.to_string_lossy().replace('\\', "/"));
        assert!(text.contains(&script) && !text.contains("CLAUDE_SKILL_DIR"), "{text}");

        let _ = std::fs::remove_dir_all(&tmp);
    }
}

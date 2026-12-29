//! Çoklu-IDE MCP yapılandırma içe aktarıcı (JSON `mcpServers` & `claude mcp add ...`)
//! ve `stdio` JSON-RPC 2.0 MCP sunucu döngüsü (`Minus.exe mcp-stdio`).

use crate::{expand_env_placeholders, handle_mcp_jsonrpc_full, McpPermissionMode, McpRegistryStore};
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

/// Tırnak duyarlı CLI token ayrıştırıcı (boşluklu dosya yollarını korur).
fn split_cli_tokens(raw: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    for c in raw.chars() {
        match quote {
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
    if !cur.is_empty() {
        tokens.push(cur);
    }
    tokens
}

/// Claude Desktop, Cursor, VS Code JSON (`mcpServers`) veya `claude mcp add <ad> <komut> ...`
/// metnini ayrıştırıp `mcp_servers.db` içine kaydeder.
pub fn import_mcp_config(store: &McpRegistryStore, raw: &str) -> Result<Value, String> {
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
        for (name, cfg) in servers {
            if !is_valid_mcp_server_name(name) {
                return Err(format!("Geçersiz MCP sunucu adı: '{name}'"));
            }
            let cmd = cfg
                .get("command")
                .and_then(|v| v.as_str())
                .map(expand_env_placeholders)
                .unwrap_or_default();
            if cmd.is_empty() || has_control_chars(&cmd) {
                continue;
            }
            let args: Vec<String> = cfg
                .get("args")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|x| x.as_str().map(expand_env_placeholders))
                        .filter(|s| !has_control_chars(s))
                        .collect()
                })
                .unwrap_or_default();
            store.upsert(name, &cmd, &args, McpPermissionMode::AskBeforeChanges)?;
            imported.push(name.clone());
        }
    } else if let Some(rest) = trimmed.strip_prefix("claude mcp add ") {
        let mut toks: Vec<String> = split_cli_tokens(rest)
            .into_iter()
            .map(|t| expand_env_placeholders(&t))
            .collect();
        if toks.get(1).map(String::as_str) == Some("--") {
            toks.remove(1);
        }
        if toks.len() < 2 {
            return Err("Kullanım: claude mcp add <ad> [--] <komut> [argümanlar...]".into());
        }
        if !is_valid_mcp_server_name(&toks[0]) {
            return Err(format!("Geçersiz MCP sunucu adı: '{}'", toks[0]));
        }
        if toks[1].trim().is_empty() || toks[1..].iter().any(|t| has_control_chars(t)) {
            return Err("Geçersiz MCP komutu veya argümanı (kontrol karakteri engellendi).".into());
        }
        store.upsert(&toks[0], &toks[1], &toks[2..], McpPermissionMode::AskBeforeChanges)?;
        imported.push(toks[0].clone());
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

/// Tam yollarla (`data_dir`, `skills_dir`) `stdio` MCP sunucu döngüsü (4 MB satır tavanı + drain + JSON-RPC 2.0).
pub fn run_mcp_stdio_loop_full(
    data_dir: &Path,
    memory_db: &Path,
    notes_dir: &Path,
    skills_dir: &Path,
    rag: &RagStore,
) {
    use std::io::Read;
    const MAX_STDIO_LINE_BYTES: u64 = 4 * 1024 * 1024;
    let stdin = io::stdin();
    let mut handle = stdin.lock();
    let mut stdout = io::stdout();
    let mut buf = Vec::with_capacity(4096);
    loop {
        buf.clear();
        let n = match (&mut handle).take(MAX_STDIO_LINE_BYTES + 1).read_until(b'\n', &mut buf) {
            Ok(n) => n,
            Err(_) => break,
        };
        if n == 0 {
            break;
        }
        if (buf.len() as u64) > MAX_STDIO_LINE_BYTES {
            // Satırın geri kalanını `\n` veya EOF'a kadar boşalt; aksi halde sonraki tur bozulur.
            if !buf.ends_with(b"\n") {
                let mut drain = Vec::with_capacity(4096);
                loop {
                    drain.clear();
                    match (&mut handle).take(65_536).read_until(b'\n', &mut drain) {
                        Ok(0) | Err(_) => break,
                        Ok(_) if drain.ends_with(b"\n") => break,
                        Ok(_) => continue,
                    }
                }
            }
            let err_resp = json!({
                "jsonrpc": "2.0",
                "id": Value::Null,
                "error": { "code": -32600, "message": "İstek satırı 4 MB sınırını aşıyor." }
            });
            let _ = writeln!(stdout, "{err_resp}");
            let _ = stdout.flush();
            continue;
        }
        let line = String::from_utf8_lossy(&buf);
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        match serde_json::from_str::<Value>(t) {
            Ok(req) => {
                // Yalnızca geçerli JSON nesnesi olan ve `id` içermeyen JSON-RPC 2.0 bildirimlerine yanıt dönülmez;
                // dizi/ilkel değer gibi geçersiz istekler -32600 Invalid Request ile yanıtlanmalıdır.
                if req.is_object() && req.get("id").is_none() {
                    continue;
                }
                let resp = handle_mcp_jsonrpc_full(&req, data_dir, memory_db, notes_dir, skills_dir, rag);
                let _ = writeln!(stdout, "{}", serde_json::to_string(&resp).unwrap_or_default());
                let _ = stdout.flush();
            }
            Err(_) => {
                let err_resp = json!({
                    "jsonrpc": "2.0",
                    "id": Value::Null,
                    "error": { "code": -32700, "message": "JSON-RPC parse hatası." }
                });
                let _ = writeln!(stdout, "{err_resp}");
                let _ = stdout.flush();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imports_both_json_and_claude_cli_mcp_configs() {
        let tmp = std::env::temp_dir().join(format!("jarvis_mcp_imp_{}", std::process::id()));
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

        // Güvenlik regresyonları: path-traversal sunucu adı, '..' adı ve kontrol karakterli argüman reddedilmeli
        assert!(import_mcp_config(&store, r#"{"mcpServers":{"../evil":{"command":"npx"}}}"#).is_err());
        assert!(import_mcp_config(&store, r#"{"mcpServers":{"..":{"command":"npx"}}}"#).is_err());
        assert!(import_mcp_config(&store, "claude mcp add ../bad npx -y x").is_err());
        assert!(import_mcp_config(&store, "claude mcp add badarg npx -y \x07evil").is_err());
        let _ = std::fs::remove_dir_all(&tmp);
    }
}

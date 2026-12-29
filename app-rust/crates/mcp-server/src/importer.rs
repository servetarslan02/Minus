//! Çoklu-IDE MCP yapılandırma içe aktarıcı (JSON `mcpServers` & `claude mcp add ...`)
//! ve `stdio` JSON-RPC 2.0 MCP sunucu döngüsü (`Minus.exe mcp-stdio`).

use crate::{expand_env_placeholders, handle_mcp_jsonrpc, McpPermissionMode, McpRegistryStore};
use minus_rag::RagStore;
use serde_json::{json, Value};
use std::{
    io::{self, BufRead, Write},
    path::Path,
};

fn is_valid_mcp_server_name(name: &str) -> bool {
    let t = name.trim();
    !t.is_empty()
        && t.len() <= 128
        && t.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

fn has_control_chars(s: &str) -> bool {
    s.chars().any(|c| c.is_control())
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
        let mut toks: Vec<String> = rest.split_whitespace().map(expand_env_placeholders).collect();
        if toks.get(1).map(String::as_str) == Some("--") {
            toks.remove(1);
        }
        if toks.len() < 2 {
            return Err("Kullanım: claude mcp add <ad> [--] <komut> [argümanlar...]".into());
        }
        if !is_valid_mcp_server_name(&toks[0]) {
            return Err(format!("Geçersiz MCP sunucu adı: '{}'", toks[0]));
        }
        if has_control_chars(&toks[1]) {
            return Err("Geçersiz MCP komutu.".into());
        }
        store.upsert(&toks[0], &toks[1], &toks[2..], McpPermissionMode::AskBeforeChanges)?;
        imported.push(toks[0].clone());
    } else {
        return Err("Desteklenen format: JSON (`mcpServers`) veya `claude mcp add ...`".into());
    }

    Ok(json!({ "ok": true, "imported": imported }))
}

/// Satır bazlı `stdio` MCP sunucu döngüsü (`Minus.exe mcp-stdio`, 4 MB satır tavanı + JSON-RPC Parse Error).
pub fn run_mcp_stdio_loop(memory_db: &Path, notes_dir: &Path, rag: &RagStore) {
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
                // JSON-RPC 2.0 bildirimlerine (`id` alanı olmayan `notifications/*`) yanıt dönülmez.
                if req.get("id").is_none() {
                    continue;
                }
                let resp = handle_mcp_jsonrpc(&req, memory_db, notes_dir, rag);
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

        // Güvenlik regresyonları: path-traversal sunucu adı ve kontrol karakterli komut reddedilmeli
        assert!(import_mcp_config(&store, r#"{"mcpServers":{"../evil":{"command":"npx"}}}"#).is_err());
        assert!(import_mcp_config(&store, "claude mcp add ../bad npx -y x").is_err());
        let _ = std::fs::remove_dir_all(&tmp);
    }
}

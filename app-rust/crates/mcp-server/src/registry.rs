use crate::McpPermissionMode;
use minus_memory::with_db_write;
use rusqlite::params;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct McpRegistryStore {
    db_path: PathBuf,
}

impl McpRegistryStore {
    pub fn new(data_dir: &Path) -> Self {
        let db_path = data_dir.join("veri").join("mcp_servers.db");
        if let Err(e) = Self::ensure_schema(&db_path) {
            eprintln!("[minus-mcp] mcp_servers.db şema başlatma hatası: {e}");
        }
        Self { db_path }
    }

    fn ensure_schema_on(conn: &rusqlite::Connection) -> rusqlite::Result<()> {
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS mcp_servers (
                name TEXT PRIMARY KEY,
                command TEXT NOT NULL,
                args_json TEXT NOT NULL DEFAULT '[]',
                permission_mode TEXT NOT NULL DEFAULT 'ask_before_changes',
                enabled INTEGER NOT NULL DEFAULT 1
            );",
        )
    }

    fn ensure_schema(path: &Path) -> Result<(), String> {
        with_db_write(path, |conn| Self::ensure_schema_on(conn))
    }

    pub fn upsert(
        &self,
        name: &str,
        command: &str,
        args: &[String],
        mode: McpPermissionMode,
    ) -> Result<(), String> {
        let trimmed_name = name.trim();
        if !crate::is_valid_mcp_server_name(trimmed_name) {
            return Err(format!("Geçersiz MCP sunucu adı: '{trimmed_name}'"));
        }
        let trimmed_cmd = command.trim();
        if trimmed_cmd.is_empty()
            || crate::has_control_chars(trimmed_cmd)
            || trimmed_cmd.starts_with(r"\\")
            || trimmed_cmd.starts_with("//")
        {
            return Err("Geçersiz MCP komutu (boş, UNC veya kontrol karakteri).".into());
        }
        for arg in args {
            if crate::has_control_chars(arg) || arg.starts_with(r"\\") || arg.starts_with("//") {
                return Err("Geçersiz MCP argümanı (UNC veya kontrol karakteri).".into());
            }
        }
        let args_str = serde_json::to_string(args).unwrap_or_else(|_| "[]".into());
        let mode_str = serde_json::to_string(&mode)
            .unwrap_or_else(|_| "\"ask_before_changes\"".into())
            .trim_matches('"')
            .to_string();
        with_db_write(&self.db_path, |conn| {
            Self::ensure_schema_on(conn)?;
            conn.execute(
                "INSERT INTO mcp_servers (name, command, args_json, permission_mode, enabled)
                 VALUES (?1, ?2, ?3, ?4, 1)
                 ON CONFLICT(name) DO UPDATE SET command = excluded.command, args_json = excluded.args_json, permission_mode = excluded.permission_mode",
                params![trimmed_name, trimmed_cmd, args_str, mode_str],
            )?;
            Ok(())
        })
    }

    pub fn list(&self) -> Vec<Value> {
        if !self.db_path.exists() {
            return Vec::new();
        }
        let conn = match minus_memory::open_sqlite_ro(&self.db_path) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("[minus-mcp] mcp_servers.db açılamadı: {e}");
                return Vec::new();
            }
        };
        let mut stmt = match conn.prepare(
            "SELECT name, command, args_json, permission_mode, enabled FROM mcp_servers ORDER BY name",
        ) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("[minus-mcp] mcp_servers sorgusu hazırlanamadı: {e}");
                return Vec::new();
            }
        };
        let rows = match stmt.query_map([], |r| {
            let name: String = r.get(0)?;
            let command: String = r.get(1)?;
            let args_json: String = r.get(2)?;
            let mode: String = r.get(3)?;
            let enabled: i64 = r.get(4)?;
            let args: Vec<String> = match serde_json::from_str(&args_json) {
                Ok(v) => v,
                Err(e) => {
                    eprintln!("[minus-mcp] '{name}' args_json ayrıştırma hatası: {e}");
                    Vec::new()
                }
            };
            Ok(json!({
                "name": name,
                "command": command,
                "args": args.join(" "),
                "args_list": args,
                "url": "",
                "permission_mode": mode,
                "enable": enabled != 0,
                "source": "registry_db"
            }))
        }) {
            Ok(iter) => iter,
            Err(e) => {
                eprintln!("[minus-mcp] mcp_servers satırları okunamadı: {e}");
                return Vec::new();
            }
        };
        let mut out = Vec::new();
        for row in rows {
            match row {
                Ok(v) => out.push(v),
                Err(e) => eprintln!("[minus-mcp] mcp_servers satır hatası: {e}"),
            }
        }
        out
    }

    pub fn delete(&self, name: &str) -> Result<bool, String> {
        let mut removed = false;
        with_db_write(&self.db_path, |conn| {
            let n = conn.execute("DELETE FROM mcp_servers WHERE name = ?1", params![name])?;
            removed = n > 0;
            Ok(())
        })?;
        Ok(removed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        expand_env_placeholders, handle_mcp_jsonrpc, handle_mcp_jsonrpc_full,
        requires_user_approval,
    };
    use minus_rag::RagStore;

    #[test]
    fn destructive_prefix_overrides_readonly_hint() {
        assert!(requires_user_approval(
            McpPermissionMode::AskBeforeChanges,
            "delete_file",
            true
        ));
        assert!(requires_user_approval(
            McpPermissionMode::AskBeforeChanges,
            "send_email",
            true
        ));
        // Ön ek olmasa bile yıkıcı token içeren araç adları readOnlyHint'i ezmeli
        assert!(requires_user_approval(
            McpPermissionMode::AskBeforeChanges,
            "file_delete",
            true
        ));
        assert!(requires_user_approval(
            McpPermissionMode::AskBeforeChanges,
            "git_push",
            true
        ));
        assert!(requires_user_approval(
            McpPermissionMode::AskBeforeChanges,
            "click_element",
            true
        ));
        assert!(requires_user_approval(
            McpPermissionMode::AskBeforeChanges,
            "modify_record",
            true
        ));
        assert!(requires_user_approval(
            McpPermissionMode::AskBeforeChanges,
            "browser_navigate",
            true
        ));
        assert!(requires_user_approval(
            McpPermissionMode::AskBeforeChanges,
            "evaluate_script",
            true
        ));
        assert!(!requires_user_approval(
            McpPermissionMode::AskBeforeChanges,
            "rag_search",
            true
        ));
        // camelCase / PascalCase ve genişletilmiş mutasyon fiilleri readOnly: true'yu ezmeli
        for tool in [
            "deleteFile",
            "sendEmail",
            "runCommand",
            "browserNavigate",
            "addNote",
            "editConfig",
            "saveState",
            "moveItem",
            "copySecret",
            "renameUser",
            "shareDoc",
            "publishPkg",
            "grantAccess",
            "spawnWorker",
            "stopService",
            "dosyaSil",
        ] {
            assert!(
                requires_user_approval(McpPermissionMode::AskBeforeChanges, tool, true),
                "{tool} readOnly=true olsa bile onay gerektirmeli"
            );
        }
    }

    #[test]
    fn env_placeholder_expansion_supports_defaults_and_blocks_sensitive_keys() {
        assert_eq!(
            expand_env_placeholders("key=${__NONEXISTENT_JARVIS_VAR__:-varsayilan}"),
            "key=varsayilan"
        );
        // Hassas env değişkenleri (API_KEY, SECRET, TOKEN) ve izin listesi dışı değişkenler açılmamalı
        assert_eq!(
            expand_env_placeholders("token=${OPENAI_API_KEY}"),
            "token=${OPENAI_API_KEY}"
        );
        assert_eq!(
            expand_env_placeholders("secret=${env:MY_APP_SECRET}"),
            "secret=${env:MY_APP_SECRET}"
        );
        assert_eq!(
            expand_env_placeholders("pw=${DB_PASSWORD:-fallback}"),
            "pw=${DB_PASSWORD:-fallback}"
        );
        assert_eq!(
            expand_env_placeholders("custom=${UNLISTED_CUSTOM_ENV}"),
            "custom=${UNLISTED_CUSTOM_ENV}"
        );
    }

    #[test]
    fn mcp_jsonrpc_rejects_non_object_and_invalid_version() {
        let tmp = std::env::temp_dir().join(format!("jarvis_mcp_inv_{}", std::process::id()));
        let rag = RagStore::new(&tmp);
        let mdb = tmp.join("m.db");
        let r1 = handle_mcp_jsonrpc(&json!([1, 2, 3]), &mdb, &tmp, &rag);
        assert_eq!(r1["error"]["code"], json!(-32600));
        let r2 = handle_mcp_jsonrpc(&json!({"jsonrpc":"1.0","id":7,"method":"ping"}), &mdb, &tmp, &rag);
        assert_eq!(r2["error"]["code"], json!(-32600));
        let r3 = handle_mcp_jsonrpc(&json!({"jsonrpc":"2.0","id":8}), &mdb, &tmp, &rag);
        assert_eq!(r3["error"]["code"], json!(-32600));
        // Eksik jsonrpc alanı ve geçersiz id tipi (-32600)
        let r4 = handle_mcp_jsonrpc(&json!({"id":1,"method":"ping"}), &mdb, &tmp, &rag);
        assert_eq!(r4["error"]["code"], json!(-32600));
        let r5 = handle_mcp_jsonrpc(&json!({"jsonrpc":"2.0","id":[1,2],"method":"ping"}), &mdb, &tmp, &rag);
        assert_eq!(r5["error"]["code"], json!(-32600));
        let r6 = handle_mcp_jsonrpc(&json!({"jsonrpc":"2.0","id":true,"method":"ping"}), &mdb, &tmp, &rag);
        assert_eq!(r6["error"]["code"], json!(-32600));

        // McpRegistryStore::upsert doğrudan UNC ve kontrol karakterini reddetmeli
        let store = McpRegistryStore::new(&tmp);
        assert!(store.upsert("ok", r"\\evil\share\cmd.exe", &[], McpPermissionMode::AskBeforeChanges).is_err());
        assert!(store.upsert("ok", "npx", &["\x07bad".into()], McpPermissionMode::AskBeforeChanges).is_err());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn mcp_jsonrpc_lists_and_calls_rag_search() {
        let tmp = std::env::temp_dir().join(format!("jarvis_mcp_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let rag = RagStore::new(&tmp);
        rag.ingest_text("a.md", "file", "Jarvis Rust MCP sunucusu çalışıyor.", 0, None)
            .unwrap();

        let list_resp = handle_mcp_jsonrpc(&json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}), &tmp.join("m.db"), &tmp, &rag);
        assert!(list_resp["result"]["tools"].as_array().unwrap().len() >= 4);

        let call_resp = handle_mcp_jsonrpc(
            &json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"rag_search","arguments":{"query":"MCP sunucusu"}}}),
            &tmp.join("m.db"),
            &tmp,
            &rag,
        );
        let txt = call_resp["result"]["content"][0]["text"].as_str().unwrap();
        assert!(txt.contains("a.md"));
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn mcp_2026_resources_prompts_and_bitemporal_graph_work() {
        let tmp = std::env::temp_dir().join(format!("jarvis_mcp_full_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let notes = tmp.join("notlar");
        let skills = tmp.join("skills");
        std::fs::create_dir_all(&notes).unwrap();
        std::fs::create_dir_all(skills.join("rust-uzman")).unwrap();
        std::fs::write(notes.join("plan.md"), "# Plan\nAdım 1").unwrap();
        std::fs::write(skills.join("rust-uzman").join("SKILL.md"), "# Rust Uzmanı").unwrap();
        let mdb = tmp.join("minus-memory.db");
        let rag = RagStore::new(&tmp);

        let init = handle_mcp_jsonrpc_full(&json!({"jsonrpc":"2.0","id":1,"method":"initialize"}), &tmp, &mdb, &notes, &skills, &rag);
        assert_eq!(init["result"]["protocolVersion"], json!("2026-07-28"));
        assert!(init["result"]["capabilities"]["resources"].is_object());
        assert!(init["result"]["capabilities"]["prompts"].is_object());

        let rlist = handle_mcp_jsonrpc_full(&json!({"jsonrpc":"2.0","id":2,"method":"resources/list"}), &tmp, &mdb, &notes, &skills, &rag);
        let uris: Vec<&str> = rlist["result"]["resources"].as_array().unwrap().iter().filter_map(|x| x["uri"].as_str()).collect();
        assert!(uris.contains(&"jarvis://memory/summary"));
        assert!(uris.contains(&"jarvis://notes/plan.md"));
        assert!(uris.contains(&"jarvis://skills/rust-uzman"));

        let rread = handle_mcp_jsonrpc_full(&json!({"jsonrpc":"2.0","id":3,"method":"resources/read","params":{"uri":"jarvis://notes/plan.md"}}), &tmp, &mdb, &notes, &skills, &rag);
        assert!(rread["result"]["contents"][0]["text"].as_str().unwrap().contains("Adım 1"));

        let plist = handle_mcp_jsonrpc_full(&json!({"jsonrpc":"2.0","id":4,"method":"prompts/list"}), &tmp, &mdb, &notes, &skills, &rag);
        assert!(plist["result"]["prompts"].as_array().unwrap().iter().any(|p| p["name"] == json!("skill:rust-uzman")));

        let pget = handle_mcp_jsonrpc_full(&json!({"jsonrpc":"2.0","id":5,"method":"prompts/get","params":{"name":"skill:rust-uzman"}}), &tmp, &mdb, &notes, &skills, &rag);
        assert!(pget["result"]["messages"][0]["content"]["text"].as_str().unwrap().contains("Rust Uzmanı"));

        let gadd = handle_mcp_jsonrpc_full(
            &json!({"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"memory_graph_add","arguments":{"subject":"Jarvis","predicate":"motor","object":"llama.cpp"}}}),
            &tmp, &mdb, &notes, &skills, &rag,
        );
        assert!(gadd["result"]["content"][0]["text"].as_str().unwrap().contains("\"ok\": true"));

        let gq = handle_mcp_jsonrpc_full(
            &json!({"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"memory_graph_query","arguments":{"query":"Jarvis motor"}}}),
            &tmp, &mdb, &notes, &skills, &rag,
        );
        assert!(gq["result"]["content"][0]["text"].as_str().unwrap().contains("llama.cpp"));
        assert_eq!(gq["result"]["isError"], json!(false));

        let ping = handle_mcp_jsonrpc_full(&json!({"jsonrpc":"2.0","id":8,"method":"ping"}), &tmp, &mdb, &notes, &skills, &rag);
        assert_eq!(ping["result"], json!({}));

        let unknown = handle_mcp_jsonrpc_full(
            &json!({"jsonrpc":"2.0","id":9,"method":"tools/call","params":{"name":"olmayan_arac","arguments":{}}}),
            &tmp, &mdb, &notes, &skills, &rag,
        );
        assert_eq!(unknown["result"]["isError"], json!(true));

        let _ = std::fs::remove_dir_all(&tmp);
    }
}

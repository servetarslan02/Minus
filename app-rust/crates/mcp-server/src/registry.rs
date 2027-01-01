use crate::McpPermissionMode;
use minus_memory::with_db_write;
use rusqlite::{params, Connection, Row};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Bir dış MCP sunucusunun tanımı: ya komut ya adres.
#[derive(Clone, Debug, Default)]
pub struct McpServerDef {
    pub name: String,
    pub command: String,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
    pub url: String,
    pub headers: BTreeMap<String, String>,
}

impl McpServerDef {
    fn check(&self) -> Result<(), String> {
        let name = self.name.trim();
        let unsafe_text = |s: &str| crate::has_control_chars(s) || s.starts_with(r"\\") || s.starts_with("//");
        if !crate::is_valid_mcp_server_name(name) {
            return Err(format!("Geçersiz MCP sunucu adı: '{name}'"));
        }
        let (command, url) = (self.command.trim(), self.url.trim());
        if command.is_empty() && url.is_empty() {
            return Err(format!("'{name}' sunucusu için 'command' ya da 'url' gerekli."));
        }
        if unsafe_text(command) {
            return Err(format!("'{name}' için geçersiz MCP komutu (UNC veya kontrol karakteri)."));
        }
        if self.args.iter().any(|a| unsafe_text(a)) {
            return Err(format!("'{name}' için geçersiz MCP argümanı (UNC veya kontrol karakteri)."));
        }
        if !url.is_empty() && (crate::has_control_chars(url) || !(url.starts_with("http://") || url.starts_with("https://"))) {
            return Err(format!("'{name}' adresi http:// ya da https:// ile başlamalı."));
        }
        if self.env.iter().chain(&self.headers).any(|(k, v)| k.trim().is_empty() || k.contains('=') || crate::has_control_chars(k) || crate::has_control_chars(v)) {
            return Err(format!("'{name}' için geçersiz ortam değişkeni ya da başlık."));
        }
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub struct McpRegistryStore {
    db_path: PathBuf,
}

const LIST_SQL: &str = "SELECT name, command, args_json, permission_mode, enabled, env_json, url, headers_json FROM mcp_servers ORDER BY name";

impl McpRegistryStore {
    pub fn new(data_dir: &Path) -> Self {
        Self { db_path: data_dir.join("veri").join("mcp_servers.db") }
    }

    /// Yeni sütunlar önceki sürümün tablosuna satırlar korunarak eklenir.
    fn ensure_schema(conn: &Connection) -> rusqlite::Result<()> {
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS mcp_servers (
                name TEXT PRIMARY KEY,
                command TEXT NOT NULL,
                args_json TEXT NOT NULL DEFAULT '[]',
                permission_mode TEXT NOT NULL DEFAULT 'ask_before_changes',
                enabled INTEGER NOT NULL DEFAULT 1
            );",
        )?;
        for (column, default) in [("env_json", "{}"), ("url", ""), ("headers_json", "{}")] {
            let known: bool = conn.query_row("SELECT EXISTS(SELECT 1 FROM pragma_table_info('mcp_servers') WHERE name = ?1)", [column], |r| r.get(0))?;
            if !known {
                conn.execute_batch(&format!("ALTER TABLE mcp_servers ADD COLUMN {column} TEXT NOT NULL DEFAULT '{default}'"))?;
            }
        }
        Ok(())
    }

    /// Tanımları ve açık olup olmadıklarını tek işlemde yazar; biri geçersizse hiçbiri yazılmaz.
    pub fn upsert_all(&self, servers: &[(McpServerDef, bool)], mode: McpPermissionMode) -> Result<(), String> {
        for (server, _) in servers {
            server.check()?;
        }
        let mode = serde_json::to_value(mode).map_err(|e| e.to_string())?;
        with_db_write(&self.db_path, |conn| {
            Self::ensure_schema(conn)?;
            let tx = conn.transaction()?;
            for (s, enabled) in servers {
                tx.execute(
                    "INSERT INTO mcp_servers (name, command, args_json, permission_mode, enabled, env_json, url, headers_json)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                     ON CONFLICT(name) DO UPDATE SET command = excluded.command, args_json = excluded.args_json, permission_mode = excluded.permission_mode,
                         enabled = excluded.enabled, env_json = excluded.env_json, url = excluded.url, headers_json = excluded.headers_json",
                    params![s.name.trim(), s.command.trim(), json!(s.args).to_string(), mode.as_str(), enabled, json!(s.env).to_string(), s.url.trim(), json!(s.headers).to_string()],
                )?;
            }
            tx.commit()
        })
    }

    /// Kayıtlar `mcps.json` ile aynı biçimdedir. Değişkenler ve başlıklar sır taşıyabilir; arayüze maskelenmeden verilmemeli.
    pub fn list(&self) -> Result<Vec<Value>, String> {
        if !self.db_path.exists() {
            return Ok(Vec::new());
        }
        let read = || -> rusqlite::Result<Vec<Value>> {
            let conn = minus_memory::open_sqlite_ro(&self.db_path)?;
            let mut rows = conn.prepare(LIST_SQL)?;
            rows.query_map([], Self::row)?.collect()
        };
        read().or_else(|_| {
            // Önceki sürümün tablosu.
            with_db_write(&self.db_path, |conn| Self::ensure_schema(conn))?;
            read().map_err(|e| format!("mcp_servers.db okunamadı: {e}"))
        })
    }

    fn row(r: &Row<'_>) -> rusqlite::Result<Value> {
        let parsed = |column: usize| -> rusqlite::Result<Value> {
            let text: String = r.get(column)?;
            serde_json::from_str(&text).map_err(|e| rusqlite::Error::FromSqlConversionFailure(column, rusqlite::types::Type::Text, Box::new(e)))
        };
        let args: Vec<String> = serde_json::from_value(parsed(2)?).unwrap_or_default();
        Ok(json!({
            "name": r.get::<_, String>(0)?,
            "command": r.get::<_, String>(1)?,
            "args": args.join(" "),
            "args_list": args,
            "env": parsed(5)?,
            "url": r.get::<_, String>(6)?,
            "headers": parsed(7)?,
            "permission_mode": r.get::<_, String>(3)?,
            "enable": r.get::<_, i64>(4)? != 0,
            "source": "registry_db"
        }))
    }

    pub fn delete(&self, name: &str) -> Result<bool, String> {
        if !self.db_path.exists() {
            return Ok(false);
        }
        with_db_write(&self.db_path, |conn| {
            Self::ensure_schema(conn)?;
            Ok(conn.execute("DELETE FROM mcp_servers WHERE name = ?1 COLLATE NOCASE", [name.trim()])? > 0)
        })
    }
}

/// Araç kategorileri ve onları ele veren sözcükler; eşit puanda önce yazılan kazanır. Türkçe adlar aramada da eşleşir.
const CATEGORIES: [(&str, &[&str]); 6] = [
    ("veritabani", &["sql", "sqlite", "postgres", "mysql", "mongo", "redis", "database", "table", "schema", "veritabani", "tablo", "row", "rows"]),
    ("bulut", &["aws", "azure", "gcp", "cloud", "cloudflare", "s3", "bucket", "kubernetes", "deploy", "deployment", "lambda", "worker", "bulut"]),
    ("kod", &["code", "git", "github", "gitlab", "commit", "branch", "repo", "repository", "pull", "issue", "symbol", "library", "docs", "documentation", "component", "components", "lint", "build", "test", "tests", "script", "kod"]),
    ("dosya", &["file", "files", "directory", "folder", "path", "filesystem", "document", "pdf", "dosya", "klasor"]),
    ("web", &["web", "http", "url", "page", "browser", "html", "search", "crawl", "scrape", "navigate", "site", "screenshot", "network", "tarayici"]),
    ("otomasyon", &["schedule", "workflow", "automation", "trigger", "task", "tasks", "calendar", "email", "mail", "message", "send", "notify", "click", "type", "press", "otomasyon"]),
];

/// Aracın işine göre kategorisi: adındaki sözcük üç, sunucu adındaki iki, açıklamasındaki bir puandır. Hiçbiri tutmazsa `diger`.
pub fn tool_category(server: &str, name: &str, description: &str) -> &'static str {
    let words = |text: &str| -> std::collections::HashSet<String> {
        let mut spaced = String::with_capacity(text.len() + 8);
        let mut lower_before = false;
        for c in text.chars() {
            if c.is_uppercase() && lower_before {
                spaced.push(' ');
            }
            lower_before = c.is_lowercase();
            spaced.push(c);
        }
        minus_memory::normalize_tr_lower(&spaced).split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(String::from).collect()
    };
    let parts = [(words(name), 3), (words(server), 2), (words(description), 1)];
    let mut best = ("diger", 0);
    for (category, signs) in CATEGORIES {
        let score: i32 = parts.iter().map(|(words, weight)| weight * signs.iter().filter(|s| words.contains(**s)).count() as i32).sum();
        if score > best.1 {
            best = (category, score);
        }
    }
    best.0
}

/// Sunucunun `tools/list` yanıtını araç dizinine yazar; kaldırılan araçları siler. Dizin yoksa oluşturulur. Yazılan araç sayısını döndürür.
pub fn index_tools(db: &Path, server: &str, tools: &[Value]) -> Result<usize, String> {
    let text = |tool: &Value, key: &str| tool[key].as_str().unwrap_or("").trim().to_string();
    let named: Vec<&Value> = tools.iter().filter(|t| !text(t, "name").is_empty()).collect();
    if named.is_empty() {
        return Ok(0);
    }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs_f64();
    with_db_write(db, |conn| {
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS araclar(ns TEXT, ad TEXT, baslik TEXT, aciklama TEXT, semajson TEXT, kategori TEXT, guncelleme REAL, PRIMARY KEY(ns, ad));",
        )?;
        let tx = conn.transaction()?;
        tx.execute("DELETE FROM araclar WHERE ns = ?1 COLLATE NOCASE", [server])?;
        for tool in &named {
            let (name, description) = (text(tool, "name"), text(tool, "description"));
            let schema = tool.get("inputSchema").cloned().unwrap_or_else(|| json!({})).to_string();
            tx.execute(
                "INSERT OR REPLACE INTO araclar (ns, ad, baslik, aciklama, semajson, kategori, guncelleme) VALUES (?1, ?2, ?2, ?3, ?4, ?5, ?6)",
                params![server, name, description, schema, tool_category(server, &name, &description), now],
            )?;
        }
        tx.commit()
    })?;
    Ok(named.len())
}

/// Silinen sunucunun araçları aramada kalmaz.
pub fn unindex_tools(db: &Path, server: &str) -> Result<(), String> {
    if !db.exists() {
        return Ok(());
    }
    with_db_write(db, |conn| {
        if minus_memory::table_exists(conn, "araclar") {
            conn.execute("DELETE FROM araclar WHERE ns = ?1 COLLATE NOCASE", [server])?;
        }
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_auto_index() {
        for (server, name, description, category) in [
            ("filesystem", "read_text_file", "Read a file from disk", "dosya"),
            ("github", "create_pull_request", "Open a pull request in a repository", "kod"),
            ("postgres", "query", "Run a read-only SQL query", "veritabani"),
            ("playwright", "browser_navigate", "Navigate to a URL", "web"),
            ("cloudflare", "deploy_worker", "Deploy a Worker", "bulut"),
            ("n8n", "triggerWorkflow", "Start an automation", "otomasyon"),
            ("x", "ping", "", "diger"),
        ] {
            assert_eq!(tool_category(server, name, description), category, "{server}.{name}");
        }
        let dir = std::env::temp_dir().join(format!("minus_arac_dizini_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let db = dir.join("veri").join("arac-index.db");
        let listed = json!([
            { "name": "read_text_file", "description": "Read a file", "inputSchema": { "required": ["path"] } },
            { "name": "query", "description": "Run SQL" },
            { "name": "" }
        ]);
        assert_eq!(index_tools(&db, "karma", listed.as_array().unwrap()), Ok(2), "dizin yokken oluşturulur");
        let rows = || -> Vec<(String, String)> {
            let conn = Connection::open(&db).unwrap();
            let mut all = conn.prepare("SELECT ad, kategori FROM araclar WHERE ns = 'karma' ORDER BY ad").unwrap();
            all.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().flatten().collect()
        };
        assert_eq!(rows(), [("query".into(), "veritabani".into()), ("read_text_file".into(), "dosya".into())]);
        index_tools(&db, "karma", &listed.as_array().unwrap()[1..2]).unwrap();
        assert_eq!(rows().len(), 1, "sunucudan kaldırılan araç dizinden de kalkar");
        unindex_tools(&db, "KARMA").unwrap();
        assert!(rows().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
    use crate::{
        expand_env_placeholders, handle_mcp_jsonrpc_full,
        requires_user_approval,
    };
    use minus_rag::RagStore;

    fn handle_mcp_jsonrpc(req: &Value, memory_db: &Path, notes_dir: &Path, rag: &RagStore) -> Value {
        handle_mcp_jsonrpc_full(req, notes_dir, memory_db, notes_dir, &notes_dir.join("skills"), rag)
    }

    fn server(name: &str, command: &str, args: &[&str]) -> (McpServerDef, bool) {
        let args = args.iter().map(|a| a.to_string()).collect();
        (McpServerDef { name: name.into(), command: command.into(), args, ..Default::default() }, true)
    }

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
            expand_env_placeholders("key=${__NONEXISTENT_MINUS_VAR__:-varsayilan}"),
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
        let tmp = std::env::temp_dir().join(format!("minus_mcp_inv_{}", std::process::id()));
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
        assert!(store.upsert_all(&[server("ok", r"\\evil\share\cmd.exe", &[])], McpPermissionMode::AskBeforeChanges).is_err());
        assert!(store.upsert_all(&[server("ok", "npx", &["\x07bad"])], McpPermissionMode::AskBeforeChanges).is_err());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn mcp_jsonrpc_lists_and_calls_rag_search() {
        let tmp = std::env::temp_dir().join(format!("minus_mcp_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let rag = RagStore::new(&tmp);
        rag.ingest_text("a.md", "file", "Minus Rust MCP sunucusu çalışıyor.", 0)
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
        let tmp = std::env::temp_dir().join(format!("minus_mcp_full_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let notes = tmp.join("notlar");
        let skills = tmp.join("skills");
        std::fs::create_dir_all(&notes).unwrap();
        std::fs::create_dir_all(skills.join("rust-uzman")).unwrap();
        std::fs::write(notes.join("plan.md"), "# Plan\nAdım 1").unwrap();
        std::fs::write(skills.join("rust-uzman").join("SKILL.md"), "# Rust Uzmanı").unwrap();
        let mdb = tmp.join("minus-memory.db");
        let rag = RagStore::new(&tmp);

        let init = handle_mcp_jsonrpc_full(&json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}), &tmp, &mdb, &notes, &skills, &rag);
        assert_eq!(init["result"]["protocolVersion"], json!("2025-06-18"));
        assert!(init["result"]["capabilities"]["resources"].is_object());
        assert!(init["result"]["capabilities"]["prompts"].is_object());

        let rlist = handle_mcp_jsonrpc_full(&json!({"jsonrpc":"2.0","id":2,"method":"resources/list"}), &tmp, &mdb, &notes, &skills, &rag);
        let uris: Vec<&str> = rlist["result"]["resources"].as_array().unwrap().iter().filter_map(|x| x["uri"].as_str()).collect();
        assert!(uris.contains(&"minus://memory/summary"));
        assert!(uris.contains(&"minus://notes/plan.md"));
        assert!(uris.contains(&"minus://skills/rust-uzman"));

        let rread = handle_mcp_jsonrpc_full(&json!({"jsonrpc":"2.0","id":3,"method":"resources/read","params":{"uri":"minus://notes/plan.md"}}), &tmp, &mdb, &notes, &skills, &rag);
        assert!(rread["result"]["contents"][0]["text"].as_str().unwrap().contains("Adım 1"));

        let plist = handle_mcp_jsonrpc_full(&json!({"jsonrpc":"2.0","id":4,"method":"prompts/list"}), &tmp, &mdb, &notes, &skills, &rag);
        assert!(plist["result"]["prompts"].as_array().unwrap().iter().any(|p| p["name"] == json!("skill:rust-uzman")));

        let pget = handle_mcp_jsonrpc_full(&json!({"jsonrpc":"2.0","id":5,"method":"prompts/get","params":{"name":"skill:rust-uzman"}}), &tmp, &mdb, &notes, &skills, &rag);
        assert!(pget["result"]["messages"][0]["content"]["text"].as_str().unwrap().contains("Rust Uzmanı"));

        let gadd = handle_mcp_jsonrpc_full(
            &json!({"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"memory_graph_add","arguments":{"subject":"Minus","predicate":"motor","object":"llama.cpp"}}}),
            &tmp, &mdb, &notes, &skills, &rag,
        );
        assert!(gadd["result"]["content"][0]["text"].as_str().unwrap().contains("\"ok\": true"));

        let gq = handle_mcp_jsonrpc_full(
            &json!({"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"memory_graph_query","arguments":{"query":"Minus motor"}}}),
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

    #[test]
    fn versions_are_negotiated_and_the_stateless_protocol_is_answered() {
        let tmp = std::env::temp_dir().join(format!("minus_mcp_ver_{}", std::process::id()));
        let rag = RagStore::new(&tmp);
        let ask = |method: &str, params: Value| handle_mcp_jsonrpc(&json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params }), &tmp.join("m.db"), &tmp, &rag);
        let version = |wanted: &str| ask("initialize", json!({ "protocolVersion": wanted }))["result"]["protocolVersion"].clone();
        assert_eq!(version("2024-11-05"), "2024-11-05");
        // `initialize` bulunmayan ya da hiç bilinmeyen bir sürüm istenirse en yeni ortak sürüm önerilir.
        assert_eq!((version("2026-07-28"), version("1999-01-01")), (json!("2025-11-25"), json!("2025-11-25")));

        let found = ask("server/discover", json!({}))["result"].clone();
        assert_eq!(found["supportedVersions"][0], "2026-07-28");
        assert_eq!((found["resultType"].clone(), found["cacheScope"].clone()), (json!("complete"), json!("private")));
        let modern = ask("tools/list", json!({ "_meta": { "io.modelcontextprotocol/protocolVersion": "2026-07-28" } }));
        assert_eq!(modern["result"]["resultType"], "complete");
        assert!(ask("tools/list", json!({}))["result"].get("resultType").is_none(), "eski istemci yeni alan görmemeli");
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn missing_notes_are_errors_and_any_name_survives_the_uri() {
        let tmp = std::env::temp_dir().join(format!("minus_mcp_uri_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        std::fs::write(tmp.join("alışveriş listesi 100%.md"), "süt").unwrap();
        std::fs::write(tmp.join("bos.md"), "").unwrap();
        let rag = RagStore::new(&tmp);
        let ask = |method: &str, params: Value| handle_mcp_jsonrpc(&json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params }), &tmp.join("m.db"), &tmp, &rag);
        let uris = ask("resources/list", json!({}))["result"]["resources"].clone();
        let uri = uris.as_array().unwrap().iter().filter_map(|r| r["uri"].as_str()).find(|u| u.contains("al%C4%B1")).unwrap_or_else(|| panic!("{uris}")).to_string();
        assert!(uri.is_ascii() && !uri.contains(' '), "{uri}");
        assert_eq!(ask("resources/read", json!({ "uri": uri }))["result"]["contents"][0]["text"], "süt");
        assert_eq!(ask("resources/read", json!({ "uri": "minus://notes/bos.md" }))["result"]["contents"][0]["text"], "");
        assert_eq!(ask("resources/read", json!({ "uri": "minus://notes/yok.md" }))["error"]["code"], -32002);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn the_previous_table_opens_with_its_rows_and_gains_the_new_columns() {
        let tmp = std::env::temp_dir().join(format!("minus_mcp_old_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(tmp.join("veri")).unwrap();
        Connection::open(tmp.join("veri").join("mcp_servers.db")).unwrap().execute_batch(
            "CREATE TABLE mcp_servers (name TEXT PRIMARY KEY, command TEXT NOT NULL, args_json TEXT NOT NULL DEFAULT '[]',
                permission_mode TEXT NOT NULL DEFAULT 'ask_before_changes', enabled INTEGER NOT NULL DEFAULT 1);
             INSERT INTO mcp_servers VALUES ('Eski', 'npx', '[\"-y\",\"a b\"]', 'always_allow', 0);",
        ).unwrap();
        let store = McpRegistryStore::new(&tmp);
        let old = store.list().unwrap();
        assert_eq!((old[0]["args_list"].clone(), old[0]["permission_mode"].clone(), old[0]["enable"].clone(), old[0]["env"].clone()), (json!(["-y", "a b"]), json!("always_allow"), json!(false), json!({})));

        let bad = store.upsert_all(&[server("yeni", "npx", &[]), server("bozuk", "", &[])], McpPermissionMode::AskBeforeChanges);
        assert!(bad.is_err() && store.list().unwrap().len() == 1, "yarım içe aktarma kalmamalı");
        assert!(store.delete("eski").unwrap() && !store.delete("eski").unwrap());
        let _ = std::fs::remove_dir_all(&tmp);
    }
}

//! Minus MCP Sunucu Modu (`minus-mcp-server`) & Gelişmiş MCP İzin Matrisi:
//! - JSON-RPC 2.0 (`initialize`, `tools/list`, `tools/call`) ile hafıza, RAG ve notları dış MCP istemcilerine açar
//! - `${NAME}`, `${NAME:-default}`, `${env:NAME}` ortam değişkeni çözümleme
//! - İzin Matrisi (`AskBeforeChanges` / `AlwaysAsk` / `AlwaysAllow`): yıkıcı ön ekler (`send_`, `create_`, `delete_`, `remove_`, `write_`) `readOnly` işaretini ezer!
//! - Çoklu-IDE MCP yapılandırma içe aktarıcı (`claude mcp add ...` veya JSON)

pub mod importer;
pub use importer::{has_control_chars, import_mcp_config, is_valid_mcp_server_name, run_mcp_stdio_loop, run_mcp_stdio_loop_full};

use minus_memory::{
    build_session_start_context, list_notes, list_skills,
    query_memory_edges, read_note, search_notes, upsert_memory_edge, LibraryStore,
};
use minus_rag::RagStore;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{env, path::Path};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum McpPermissionMode {
    AskBeforeChanges,
    AlwaysAsk,
    AlwaysAllow,
}

const DESTRUCTIVE_PREFIXES: &[&str] = &[
    "send_", "create_", "delete_", "remove_", "write_", "update_", "exec_", "run_", "post_",
    "modify_", "patch_", "put_", "set_", "upload_", "install_", "uninstall_", "reset_",
    "truncate_", "execute_", "evaluate_", "deploy_", "merge_", "navigate_", "submit_",
    "fill_", "press_", "close_", "add_", "edit_", "save_", "move_", "copy_", "rename_",
    "share_", "publish_", "grant_", "spawn_", "stop_",
];

const DESTRUCTIVE_TOKENS: &[&str] = &[
    "delete", "remove", "write", "exec", "execute", "run", "eval", "evaluate", "push",
    "drop", "click", "type", "kill", "shell", "send", "post", "modify", "patch", "put",
    "set", "upload", "install", "uninstall", "format", "reset", "truncate", "rm", "mv",
    "navigate", "submit", "fill", "press", "deploy", "merge", "close",
    "add", "edit", "save", "move", "copy", "rename", "share", "publish", "grant",
    "spawn", "stop", "create", "update",
    // Türkçe karşılıklar
    "ekle", "sil", "guncelle", "güncelle", "degistir", "değiştir", "kaydet", "yaz",
    "gonder", "gönder", "calistir", "çalıştır", "kopyala", "tasi", "taşı",
    "yayinla", "yayınla", "paylas", "paylaş", "durdur", "baslat", "başlat",
    "olustur", "oluştur", "kaldir", "kaldır",
];

fn split_identifier_tokens(name: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut cur = String::new();
    let chars: Vec<char> = name.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        if !c.is_alphanumeric() {
            if !cur.is_empty() {
                tokens.push(cur.to_lowercase());
                cur.clear();
            }
            continue;
        }
        if !cur.is_empty() && c.is_uppercase() {
            let prev = chars[i - 1];
            let next_is_lower = chars.get(i + 1).is_some_and(|n| n.is_lowercase());
            if prev.is_lowercase() || (prev.is_uppercase() && next_is_lower) {
                tokens.push(cur.to_lowercase());
                cur.clear();
            }
        }
        cur.push(c);
    }
    if !cur.is_empty() {
        tokens.push(cur.to_lowercase());
    }
    tokens
}

/// Yıkıcı ön ekli veya yıkıcı fiil içeren araçlar `readOnly: true` olarak beyan edilse bile onay gerektirir.
pub fn requires_user_approval(
    mode: McpPermissionMode,
    tool_name: &str,
    declared_read_only: bool,
) -> bool {
    let low = tool_name.to_lowercase();
    let tokens = split_identifier_tokens(tool_name);
    let is_destructive = DESTRUCTIVE_PREFIXES.iter().any(|p| low.starts_with(p))
        || tokens
            .iter()
            .any(|tok| DESTRUCTIVE_TOKENS.contains(&tok.as_str()));
    match mode {
        McpPermissionMode::AlwaysAllow => false,
        McpPermissionMode::AlwaysAsk => true,
        McpPermissionMode::AskBeforeChanges => is_destructive || !declared_read_only,
    }
}

/// Hassas ortam değişkeni adlarını (API anahtarı, token, parola, sır) tespit eder.
pub fn is_sensitive_env_key(key: &str) -> bool {
    let up = key.trim().to_ascii_uppercase();
    [
        "API_KEY",
        "APIKEY",
        "SECRET",
        "TOKEN",
        "PASSWORD",
        "PASSWD",
        "PRIVATE_KEY",
        "AUTH_KEY",
        "BEARER",
        "CREDENTIAL",
    ]
    .iter()
    .any(|needle| up.contains(needle))
}

fn is_allowed_env_key(key: &str) -> bool {
    let up = key.trim().to_ascii_uppercase();
    matches!(
        up.as_str(),
        "PATH"
            | "HOME"
            | "USERPROFILE"
            | "APPDATA"
            | "LOCALAPPDATA"
            | "TEMP"
            | "TMP"
            | "PROGRAMFILES"
            | "PROGRAMFILES(X86)"
            | "SYSTEMROOT"
            | "COMSPEC"
            | "NODE_ENV"
            | "PYTHON_HOME"
            | "PYTHONPATH"
            | "VIRTUAL_ENV"
            | "CARGO_HOME"
            | "RUSTUP_HOME"
            | "XDG_DATA_HOME"
            | "XDG_CONFIG_HOME"
            | "XDG_CACHE_HOME"
    )
}

/// `${NAME}`, `${NAME:-default}` ve `${env:NAME}` kalıplarını çözümler.
/// Güvenlik: varsayılan-ret (default-deny) izin listesi uygulanır; hassas veya izin dışı ortam değişkenleri açılmaz.
pub fn expand_env_placeholders(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(start) = rest.find("${") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find('}') else {
            out.push_str(&rest[start..]);
            return out;
        };
        let expr = &after[..end];
        let raw_placeholder = &rest[start..start + 2 + end + 1];
        let val = if let Some(name) = expr.strip_prefix("env:") {
            if is_sensitive_env_key(name) || !is_allowed_env_key(name) {
                raw_placeholder.to_string()
            } else {
                env::var(name).unwrap_or_default()
            }
        } else if let Some((name, def)) = expr.split_once(":-") {
            if is_sensitive_env_key(name) {
                raw_placeholder.to_string()
            } else if is_allowed_env_key(name) {
                env::var(name).ok().filter(|v| !v.is_empty()).unwrap_or_else(|| def.to_string())
            } else {
                def.to_string()
            }
        } else if is_sensitive_env_key(expr) || !is_allowed_env_key(expr) {
            raw_placeholder.to_string()
        } else {
            env::var(expr).unwrap_or_default()
        };
        out.push_str(&val);
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

/// JSON-RPC 2.0 MCP isteğini (araçlar + geriye dönük uyumlu) işler.
pub fn handle_mcp_jsonrpc(
    req: &Value,
    memory_db: &Path,
    notes_dir: &Path,
    rag: &RagStore,
) -> Value {
    let data_dir = memory_db.parent().and_then(|p| p.parent()).unwrap_or(notes_dir);
    let beceriler = data_dir.join("beceriler");
    let skills_dir = if beceriler.is_dir() {
        beceriler
    } else {
        data_dir.join("skills")
    };
    handle_mcp_jsonrpc_full(req, data_dir, memory_db, notes_dir, &skills_dir, rag)
}

pub(crate) fn read_skill_md_bounded(dir: &Path) -> Result<String, String> {
    const MAX_SKILL_MD_BYTES: u64 = 2 * 1024 * 1024;
    let p = dir.join("SKILL.md");
    let smeta = std::fs::symlink_metadata(&p).map_err(|e| e.to_string())?;
    if smeta.file_type().is_symlink() {
        return Err("Güvenlik: SKILL.md symlink takip edilemez.".to_string());
    }
    let canon_dir = std::fs::canonicalize(dir).map_err(|e| e.to_string())?;
    let canon_file = std::fs::canonicalize(&p).map_err(|e| e.to_string())?;
    if !canon_file.starts_with(&canon_dir) {
        return Err("Güvenlik: SKILL.md beceri dizini dışına çıkıyor.".to_string());
    }
    if smeta.len() > MAX_SKILL_MD_BYTES {
        return Err("SKILL.md 2 MB sınırını aşıyor".to_string());
    }
    std::fs::read_to_string(&canon_file).map(|text| minus_memory::resolve_skill_dir(&text, dir)).map_err(|e| e.to_string())
}

/// MCP 2026-07-28 tam özellikli JSON-RPC 2.0 işleyici (`tools`, `resources`, `prompts`, bi-temporal graph).
pub fn handle_mcp_jsonrpc_full(
    req: &Value,
    data_dir: &Path,
    memory_db: &Path,
    notes_dir: &Path,
    skills_dir: &Path,
    rag: &RagStore,
) -> Value {
    if !req.is_object() {
        return json!({
            "jsonrpc": "2.0",
            "id": Value::Null,
            "error": { "code": -32600, "message": "Geçersiz JSON-RPC isteği (nesne bekleniyor)." }
        });
    }
    let raw_id = req.get("id");
    let valid_id = match raw_id {
        None | Some(Value::Null) | Some(Value::String(_)) | Some(Value::Number(_)) => true,
        Some(_) => false,
    };
    if !valid_id {
        return json!({
            "jsonrpc": "2.0",
            "id": Value::Null,
            "error": { "code": -32600, "message": "Geçersiz JSON-RPC 'id' tipi (String, Number veya Null bekleniyor)." }
        });
    }
    let id = raw_id.cloned().unwrap_or(Value::Null);
    if req.get("jsonrpc").and_then(|v| v.as_str()) != Some("2.0") {
        return json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": -32600, "message": "Geçersiz veya eksik 'jsonrpc' alanı ('2.0' zorunludur)." }
        });
    }
    let Some(method) = req.get("method").and_then(|v| v.as_str()).filter(|m| !m.is_empty()) else {
        return json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": -32600, "message": "Eksik veya geçersiz 'method' alanı." }
        });
    };

    match method {
        "initialize" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "protocolVersion": "2026-07-28",
                "serverInfo": { "name": "minus-mcp", "version": env!("CARGO_PKG_VERSION") },
                "capabilities": {
                    "tools": {},
                    "resources": {},
                    "prompts": {}
                }
            }
        }),
        "ping" | "notifications/initialized" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {}
        }),
        "resources/list" => {
            let mut resources = vec![json!({
                "uri": "minus://memory/summary",
                "name": "Minus Çekirdek Hafıza Özeti",
                "mimeType": "text/markdown"
            })];
            for n in list_notes(notes_dir) {
                if let Some(name) = n.get("name").and_then(|v| v.as_str()) {
                    resources.push(json!({
                        "uri": format!("minus://notes/{name}"),
                        "name": format!("Not: {name}"),
                        "mimeType": "text/markdown"
                    }));
                }
            }
            for s in list_skills(skills_dir) {
                if let Some(name) = s.get("name").and_then(|v| v.as_str()) {
                    resources.push(json!({
                        "uri": format!("minus://skills/{name}"),
                        "name": format!("Beceri: {name}"),
                        "mimeType": "text/markdown"
                    }));
                }
            }
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": { "resources": resources }
            })
        }
        "resources/read" => {
            let uri = req.pointer("/params/uri").and_then(|v| v.as_str()).unwrap_or("").trim();
            let text_res = if uri == "minus://memory/summary" {
                Ok(build_session_start_context(memory_db, ""))
            } else if let Some(name) = uri.strip_prefix("minus://notes/") {
                read_note(notes_dir, name).map_err(|e| e.to_string())
            } else if let Some(name) = uri.strip_prefix("minus://skills/") {
                match minus_core::safe_resolve_under(skills_dir, name) {
                    Some(dir) => read_skill_md_bounded(&dir),
                    None => Err("Geçersiz beceri URI".to_string()),
                }
            } else {
                Err(format!("Desteklenmeyen resource URI: {uri}"))
            };
            match text_res {
                Ok(text) => json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "contents": [{ "uri": uri, "mimeType": "text/markdown", "text": text }]
                    }
                }),
                Err(msg) => json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "error": { "code": -32002, "message": msg }
                }),
            }
        }
        "prompts/list" => {
            let mut prompts: Vec<Value> = Vec::new();
            let lib = LibraryStore::new(data_dir);
            for tpl in lib.list_templates() {
                let title = tpl.get("title").and_then(|v| v.as_str()).unwrap_or("template");
                let cat = tpl.get("category").and_then(|v| v.as_str()).unwrap_or("genel");
                prompts.push(json!({
                    "name": format!("template:{title}"),
                    "description": format!("Minus şablonu ({cat})")
                }));
            }
            for s in list_skills(skills_dir) {
                if let Some(name) = s.get("name").and_then(|v| v.as_str()) {
                    prompts.push(json!({
                        "name": format!("skill:{name}"),
                        "description": format!("Minus becerisi: {name}")
                    }));
                }
            }
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": { "prompts": prompts }
            })
        }
        "prompts/get" => {
            let name = req.pointer("/params/name").and_then(|v| v.as_str()).unwrap_or("").trim();
            let found = if let Some(title) = name.strip_prefix("template:") {
                let lib = LibraryStore::new(data_dir);
                lib.list_templates()
                    .into_iter()
                    .find(|t| t.get("title").and_then(|v| v.as_str()) == Some(title))
                    .and_then(|t| t.get("content").and_then(|v| v.as_str()).map(String::from))
                    .map(|c| (format!("Şablon: {title}"), c))
            } else if let Some(sname) = name.strip_prefix("skill:") {
                minus_core::safe_resolve_under(skills_dir, sname)
                    .and_then(|dir| read_skill_md_bounded(&dir).ok())
                    .map(|c| (format!("Beceri: {sname}"), c))
            } else {
                None
            };
            match found {
                Some((desc, text)) => json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "description": desc,
                        "messages": [{
                            "role": "user",
                            "content": { "type": "text", "text": text }
                        }]
                    }
                }),
                None => json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "error": { "code": -32602, "message": format!("Prompt bulunamadı: {name}") }
                }),
            }
        }
        "tools/list" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "tools": [
                    {
                        "name": "rag_search",
                        "description": "Minus hibrit vektör + BM25 RAG deposunda arama yapar.",
                        "annotations": { "readOnlyHint": true },
                        "inputSchema": {
                            "type": "object",
                            "properties": {
                                "query": { "type": "string" },
                                "limit": { "type": "integer" }
                            },
                            "required": ["query"]
                        }
                    },
                    {
                        "name": "memory_search",
                        "description": "Minus SQLite hafızasında arama yapar.",
                        "annotations": { "readOnlyHint": true },
                        "inputSchema": {
                            "type": "object",
                            "properties": { "query": { "type": "string" } }
                        }
                    },
                    {
                        "name": "memory_add",
                        "description": "Minus SQLite hafızasına tekilleştirilmiş kayıt ekler.",
                        "annotations": { "readOnlyHint": false },
                        "inputSchema": {
                            "type": "object",
                            "properties": {
                                "content": { "type": "string" },
                                "category": { "type": "string" },
                                "keywords": { "type": "string" },
                                "importance": { "type": "number" }
                            },
                            "required": ["content"]
                        }
                    },
                    {
                        "name": "memory_graph_add",
                        "description": "Çift-zamanlı bilgi grafına ilişki ekler; çelişen eski ilişkiyi superseded işaretler.",
                        "annotations": { "readOnlyHint": false },
                        "inputSchema": {
                            "type": "object",
                            "properties": {
                                "subject": { "type": "string" },
                                "predicate": { "type": "string" },
                                "object": { "type": "string" },
                                "confidence": { "type": "number" }
                            },
                            "required": ["subject", "predicate", "object"]
                        }
                    },
                    {
                        "name": "memory_graph_query",
                        "description": "Çift-zamanlı bilgi grafında aktif (veya geçmiş dahil) ilişkileri arar.",
                        "annotations": { "readOnlyHint": true },
                        "inputSchema": {
                            "type": "object",
                            "properties": {
                                "query": { "type": "string" },
                                "include_history": { "type": "boolean" },
                                "limit": { "type": "integer" }
                            }
                        }
                    },
                    {
                        "name": "notes_list",
                        "description": "Minus notlarını listeler.",
                        "annotations": { "readOnlyHint": true },
                        "inputSchema": { "type": "object", "properties": {} }
                    },
                    {
                        "name": "note_read",
                        "description": "Belirtilen Minus notunu okur.",
                        "annotations": { "readOnlyHint": true },
                        "inputSchema": {
                            "type": "object",
                            "properties": { "name": { "type": "string" } },
                            "required": ["name"]
                        }
                    },
                    {
                        "name": "note_search",
                        "description": "Minus notları içinde Türkçe duyarlı tam metin araması yapar.",
                        "annotations": { "readOnlyHint": true },
                        "inputSchema": {
                            "type": "object",
                            "properties": {
                                "query": { "type": "string" },
                                "limit": { "type": "integer" }
                            },
                            "required": ["query"]
                        }
                    }
                ]
            }
        }),
        "tools/call" => {
            let name = req.pointer("/params/name").and_then(|v| v.as_str()).unwrap_or("");
            let args = req.pointer("/params/arguments").cloned().unwrap_or(json!({}));
            let result_val = match name {
                "rag_search" => {
                    let q = args.get("query").and_then(|v| v.as_str()).unwrap_or("");
                    let raw_lim = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(5);
                    if raw_lim == 0 {
                        json!([])
                    } else {
                        json!(rag.search_hybrid(q, None, (raw_lim as usize).clamp(1, 50)))
                    }
                }
                "memory_search" => {
                    let q = args.get("query").and_then(|v| v.as_str()).unwrap_or("");
                    let cat = args.get("category").and_then(|v| v.as_str()).unwrap_or("");
                    let ws = args.get("workspace").and_then(|v| v.as_str()).unwrap_or("");
                    let raw_lim = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(20);
                    if raw_lim == 0 {
                        json!([])
                    } else {
                        let vector = minus_rag::embed_query_blocking(data_dir, q, |model| minus_memory::vectors_complete(memory_db, model))
                            .and_then(|e| Some(minus_memory::QueryVector { model: e.model, values: e.vectors.into_iter().next()? }));
                        let found = minus_memory::search_memories(
                            memory_db,
                            &minus_memory::MemoryQuery {
                                text: q,
                                vector: vector.as_ref(),
                                category: cat,
                                workspace: ws,
                                limit: (raw_lim as usize).clamp(1, 200),
                                relevance: minus_memory::Relevance::Loose,
                            },
                        );
                        minus_memory::touch_memory_access(memory_db, &found.iter().filter_map(|m| m["id"].as_i64()).collect::<Vec<_>>());
                        json!(found)
                    }
                }
                "memory_add" => {
                    const MAX_MCP_MEMORY_CHARS: usize = 32_000;
                    let content = args.get("content").and_then(|v| v.as_str()).unwrap_or("").trim();
                    if content.is_empty() {
                        json!({ "error": "content gerekli" })
                    } else if content.chars().count() > MAX_MCP_MEMORY_CHARS {
                        json!({ "error": format!("content en fazla {MAX_MCP_MEMORY_CHARS} karakter olabilir") })
                    } else {
                        let category = args.get("category").and_then(|v| v.as_str()).unwrap_or("genel");
                        let keywords = args.get("keywords").and_then(|v| v.as_str()).unwrap_or("");
                        let workspace = args.get("workspace").and_then(|v| v.as_str()).unwrap_or("");
                        let importance = args.get("importance").and_then(|v| v.as_f64()).unwrap_or(0.7);
                        match minus_memory::add_memory_scoped(memory_db, content, category, keywords, importance, workspace) {
                            Ok(id) => json!({ "ok": true, "id": id }),
                            Err(e) => json!({ "error": e }),
                        }
                    }
                }
                "memory_graph_add" => {
                    let s = args.get("subject").and_then(|v| v.as_str()).unwrap_or("");
                    let p = args
                        .get("predicate")
                        .or_else(|| args.get("relation"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    let o = args.get("object").and_then(|v| v.as_str()).unwrap_or("");
                    let conf = args.get("confidence").and_then(|v| v.as_f64()).unwrap_or(0.85);
                    match upsert_memory_edge(memory_db, s, p, o, conf) {
                        Ok((id, superseded)) => json!({ "ok": true, "id": id, "superseded": superseded }),
                        Err(e) => json!({ "error": e }),
                    }
                }
                "memory_graph_query" => {
                    let q = args.get("query").and_then(|v| v.as_str()).unwrap_or("");
                    let hist = args.get("include_history").and_then(|v| v.as_bool()).unwrap_or(false);
                    let raw_lim = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(10);
                    if raw_lim == 0 {
                        json!([])
                    } else {
                        json!(query_memory_edges(memory_db, q, hist, (raw_lim as usize).clamp(1, 50)))
                    }
                }
                "notes_list" => json!(list_notes(notes_dir)),
                "note_read" => {
                    let n = args.get("name").and_then(|v| v.as_str()).unwrap_or("");
                    match read_note(notes_dir, n) {
                        Ok(txt) => json!({ "name": n, "content": txt }),
                        Err(e) => json!({ "error": e }),
                    }
                }
                "note_search" => {
                    let q = args.get("query").and_then(|v| v.as_str()).unwrap_or("");
                    let raw_lim = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(10);
                    if raw_lim == 0 {
                        json!([])
                    } else {
                        json!(search_notes(notes_dir, q, (raw_lim as usize).clamp(1, 50)))
                    }
                }
                other => json!({ "error": format!("Bilinmeyen MCP aracı: {other}") }),
            };
            let is_err = result_val.get("error").is_some();
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "content": [{ "type": "text", "text": serde_json::to_string_pretty(&result_val).unwrap_or_default() }],
                    "isError": is_err
                }
            })
        }
        other => json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": -32601, "message": format!("Bilinmeyen metod: {other}") }
        }),
    }
}

/// `mcp_servers.db` — dış MCP sunucu profilleri ve izin politikaları deposu.
pub mod registry;
pub use registry::McpRegistryStore;

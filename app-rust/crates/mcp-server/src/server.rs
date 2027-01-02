//! Minus'un kendi MCP sunucusu: hafıza, belge araması, notlar, beceriler ve şablonlar dış istemcilere açılır.
//! Aynı işleyiciyi `Minus.exe mcp-stdio` ve HTTP `/mcp` ucu kullanır.

use minus_core::tool_names as tool;
use minus_memory::{build_session_start_context, list_notes, list_skills, find_memory_edges, read_note, search_notes, upsert_memory_edge, EdgeQuery, LibraryStore, Relevance};
use minus_rag::RagStore;
use percent_encoding::{percent_decode_str, utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
use serde_json::{json, Value};
use std::path::Path;

/// `initialize` ile konuşulan sürümler, yeniden eskiye. 2026-07-28'de `initialize` yoktur; istemci `server/discover` sorar.
const HANDSHAKE_VERSIONS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
const STATELESS_VERSION: &str = "2026-07-28";
const VERSION_KEY: &str = "io.modelcontextprotocol/protocolVersion";

const INVALID_REQUEST: i32 = -32600;
const METHOD_NOT_FOUND: i32 = -32601;
const INVALID_PARAMS: i32 = -32602;
const RESOURCE_NOT_FOUND: i32 = -32002;

type Reply = Result<Value, (i32, String)>;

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

pub(crate) fn error_reply(id: Value, code: i32, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

/// Tek bir JSON-RPC isteğini işler.
pub fn handle_mcp_jsonrpc_full(req: &Value, data_dir: &Path, memory_db: &Path, notes_dir: &Path, skills_dir: &Path, rag: &RagStore) -> Value {
    if !req.is_object() {
        return error_reply(Value::Null, INVALID_REQUEST, "Geçersiz JSON-RPC isteği (nesne bekleniyor).");
    }
    let id = match req.get("id") {
        None => Value::Null,
        Some(id @ (Value::Null | Value::String(_) | Value::Number(_))) => id.clone(),
        Some(_) => return error_reply(Value::Null, INVALID_REQUEST, "Geçersiz JSON-RPC 'id' tipi (String, Number veya Null bekleniyor)."),
    };
    if req.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return error_reply(id, INVALID_REQUEST, "Geçersiz veya eksik 'jsonrpc' alanı ('2.0' zorunludur).");
    }
    let Some(method) = req.get("method").and_then(Value::as_str).filter(|m| !m.is_empty()) else {
        return error_reply(id, INVALID_REQUEST, "Eksik veya geçersiz 'method' alanı.");
    };
    let params = req.get("params").unwrap_or(&Value::Null);
    let server = Server { data_dir, memory_db, notes_dir, skills_dir, rag };
    match server.answer(method, params) {
        Ok(mut result) => {
            // Oturumsuz sürümde her yanıt kendini tanımlar; önceki sürümlerin istemcisi bu alanları beklemez.
            let stateless = method == "server/discover" || params.pointer("/_meta").and_then(|m| m.get(VERSION_KEY)?.as_str()).is_some_and(|v| v >= STATELESS_VERSION);
            if stateless {
                result["resultType"] = json!("complete");
                if method != "tools/call" && method != "prompts/get" {
                    result["ttlMs"] = json!(0);
                    result["cacheScope"] = json!("private");
                }
            }
            json!({ "jsonrpc": "2.0", "id": id, "result": result })
        }
        Err((code, message)) => error_reply(id, code, &message),
    }
}

struct Server<'a> {
    data_dir: &'a Path,
    memory_db: &'a Path,
    notes_dir: &'a Path,
    skills_dir: &'a Path,
    rag: &'a RagStore,
}

impl Server<'_> {
    fn answer(&self, method: &str, params: &Value) -> Reply {
        let info = json!({ "name": "minus-mcp", "version": env!("CARGO_PKG_VERSION") });
        let capabilities = json!({ "tools": {}, "resources": {}, "prompts": {} });
        let text = |name: &str| params.get(name).and_then(Value::as_str).unwrap_or("").trim();
        match method {
            "initialize" => {
                // İstemcinin istediği sürüm biliniyorsa o, yoksa bizim en yenimiz; kararı istemci verir.
                let version = HANDSHAKE_VERSIONS.iter().find(|v| **v == text("protocolVersion")).unwrap_or(&HANDSHAKE_VERSIONS[0]);
                Ok(json!({ "protocolVersion": version, "serverInfo": info, "capabilities": capabilities }))
            }
            "server/discover" => {
                let versions: Vec<&str> = std::iter::once(STATELESS_VERSION).chain(HANDSHAKE_VERSIONS.iter().copied()).collect();
                Ok(json!({ "supportedVersions": versions, "capabilities": capabilities, "_meta": { "io.modelcontextprotocol/serverInfo": info } }))
            }
            "ping" | "notifications/initialized" => Ok(json!({})),
            "resources/list" => Ok(json!({ "resources": self.resources() })),
            "resources/templates/list" => Ok(json!({ "resourceTemplates": [] })),
            "resources/read" => {
                let uri = text("uri");
                let text = self.read_resource(uri).map_err(|e| (RESOURCE_NOT_FOUND, e))?;
                Ok(json!({ "contents": [{ "uri": uri, "mimeType": "text/markdown", "text": text }] }))
            }
            "prompts/list" => Ok(json!({ "prompts": self.prompts() })),
            "prompts/get" => {
                let name = text("name");
                let (description, text) = self.prompt(name).ok_or_else(|| (INVALID_PARAMS, format!("Prompt bulunamadı: {name}")))?;
                Ok(json!({ "description": description, "messages": [{ "role": "user", "content": { "type": "text", "text": text } }] }))
            }
            "tools/list" => Ok(json!({ "tools": tool_definitions() })),
            "tools/call" => {
                let result = self.call(text("name"), params.get("arguments").unwrap_or(&Value::Null));
                let failed = result.get("error").is_some();
                Ok(json!({ "content": [{ "type": "text", "text": serde_json::to_string_pretty(&result).unwrap_or_default() }], "isError": failed }))
            }
            other => Err((METHOD_NOT_FOUND, format!("Bilinmeyen metod: {other}"))),
        }
    }

    fn resources(&self) -> Vec<Value> {
        let entry = |uri: String, name: String| json!({ "uri": uri, "name": name, "mimeType": "text/markdown" });
        let mut found = vec![entry("minus://memory/summary".into(), "Minus Çekirdek Hafıza Özeti".into())];
        let names = |items: Vec<Value>| items.into_iter().filter_map(|i| i.get("name")?.as_str().map(String::from)).collect::<Vec<_>>();
        found.extend(names(list_notes(self.notes_dir)).into_iter().map(|n| entry(format!("minus://notes/{}", uri_name(&n)), format!("Not: {n}"))));
        found.extend(names(list_skills(self.skills_dir)).into_iter().map(|n| entry(format!("minus://skills/{}", uri_name(&n)), format!("Beceri: {n}"))));
        found
    }

    fn read_resource(&self, uri: &str) -> Result<String, String> {
        if uri == "minus://memory/summary" {
            Ok(build_session_start_context(self.memory_db, ""))
        } else if let Some(name) = uri.strip_prefix("minus://notes/") {
            self.note(&decode_uri_name(name))
        } else if let Some(name) = uri.strip_prefix("minus://skills/") {
            read_skill_md_bounded(&minus_core::safe_resolve_under(self.skills_dir, &decode_uri_name(name)).ok_or("Geçersiz beceri URI")?)
        } else {
            Err(format!("Desteklenmeyen resource URI: {uri}"))
        }
    }

    /// Not deposu olmayan nota boş metin döndürür; dış istemci bunu boş not sanmamalı.
    fn note(&self, name: &str) -> Result<String, String> {
        let text = read_note(self.notes_dir, name)?;
        let same = |n: &str| n.eq_ignore_ascii_case(name) || n.rsplit_once('.').is_some_and(|(stem, _)| stem.eq_ignore_ascii_case(name));
        if text.is_empty() && !list_notes(self.notes_dir).iter().any(|n| n["name"].as_str().is_some_and(same)) {
            return Err(format!("Not bulunamadı: {name}"));
        }
        Ok(text)
    }

    fn prompts(&self) -> Vec<Value> {
        let templates = LibraryStore::new(self.data_dir).list_templates();
        let mut found: Vec<Value> = templates.iter().map(|t| {
            let field = |name: &str, other: &'static str| t.get(name).and_then(Value::as_str).unwrap_or(other).to_string();
            json!({ "name": format!("template:{}", field("title", "template")), "description": format!("Minus şablonu ({})", field("category", "genel")) })
        }).collect();
        let skills = list_skills(self.skills_dir);
        found.extend(skills.iter().filter_map(|s| s.get("name")?.as_str()).map(|n| json!({ "name": format!("skill:{n}"), "description": format!("Minus becerisi: {n}") })));
        found
    }

    fn prompt(&self, name: &str) -> Option<(String, String)> {
        if let Some(title) = name.strip_prefix("template:") {
            let found = LibraryStore::new(self.data_dir).list_templates().into_iter().find(|t| t.get("title").and_then(Value::as_str) == Some(title))?;
            return Some((format!("Şablon: {title}"), found.get("content")?.as_str()?.to_string()));
        }
        let skill = name.strip_prefix("skill:")?;
        let text = read_skill_md_bounded(&minus_core::safe_resolve_under(self.skills_dir, skill)?).ok()?;
        Some((format!("Beceri: {skill}"), text))
    }

    fn memory_add(&self, args: &Value) -> Value {
        let memory_db = self.memory_db;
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

    /// Hata, sonuçta `error` alanı olarak döner.
    fn call(&self, name: &str, args: &Value) -> Value {
        let Self { data_dir, memory_db, notes_dir, rag, .. } = *self;
        match name {
            tool::RAG_SEARCH => {
                let q = args.get("query").and_then(|v| v.as_str()).unwrap_or("");
                let raw_lim = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(5);
                if raw_lim == 0 {
                    json!([])
                } else {
                    json!(rag.search_hybrid(q, None, (raw_lim as usize).clamp(1, 50)))
                }
            }
            tool::MEMORY_SEARCH => {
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
            tool::MEMORY_ADD => self.memory_add(args),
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
                    let as_of = args.get("as_of").and_then(|v| v.as_str());
                    let query = EdgeQuery { text: q, workspace: "", history: hist, as_of, known_at: None, limit: raw_lim.min(50) as usize, relevance: Relevance::Loose };
                    find_memory_edges(memory_db, &query).map_or_else(|e| json!({ "error": e }), |rows| json!(rows))
                }
            }
            "notes_list" => json!(list_notes(notes_dir)),
            "note_read" => {
                let n = args.get("name").and_then(|v| v.as_str()).unwrap_or("");
                match self.note(n) {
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
        }
    }
}

/// Boşluk ve Türkçe harf içeren adlar URI'de kaçışlı yazılır.
fn uri_name(name: &str) -> String {
    const KEEP: &AsciiSet = &NON_ALPHANUMERIC.remove(b'-').remove(b'_').remove(b'.').remove(b'~');
    utf8_percent_encode(name, KEEP).to_string()
}

fn decode_uri_name(name: &str) -> String {
    percent_decode_str(name).decode_utf8_lossy().into_owned()
}

fn tool_definitions() -> Value {
    json!([
        {
            "name": tool::RAG_SEARCH,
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
            "name": tool::MEMORY_SEARCH,
            "description": "Minus SQLite hafızasında arama yapar.",
            "annotations": { "readOnlyHint": true },
            "inputSchema": {
                "type": "object",
                "properties": { "query": { "type": "string" } }
            }
        },
        {
            "name": tool::MEMORY_ADD,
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
                    "as_of": { "type": "string", "description": "O gün geçerli olan bilgiyi döndürür; örneğin 2024-05-01." },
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
    ])
}

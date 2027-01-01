//! Modelin uzman/MCP araçlarını ilk denemede doğru çağırması için araç kataloğu:
//! her sonuç, kopyalanıp doldurulacak çağrı biçimini ve parametrelerini içerir (`*` = zorunlu).

use super::*;

/// `call_expert_tool` araçları: ad, parametreler, açıklama (arama için Türkçe anahtar sözcüklerle).
const EXPERTS: &[(&str, &str, &str)] = &[
    ("analyze_project", "path", "Detect tech stack, manifests, file distribution. proje analiz teknoloji"),
    ("ast_search", "pattern*, lang*, path, limit", "Structural code search via ast-grep, e.g. pattern='fn $NAME($$$) { $$$ }', lang='rust'. kod yapı arama"),
    ("directory_tree", "path*, max_depth", "Recursive folder tree. klasör ağacı"),
    ("create_skill", "name*, description*, content*", "Create or update a skill. beceri oluştur"),
    ("search_skills", "query*, limit", "Search skills by keyword. beceri ara"),
    ("call_sculta", "tool* (eval|inspect|tx|export), args*", "3D modeling/CAD. 3b model; read_skill sculta first"),
    ("list_mcp", "server", "List MCP servers, or one server's tools with parameters. mcp sunucu listele"),
    ("memory_delete", "id*", "Delete a memory record permanently; only when the user asks to forget it. hafıza sil unut"),
    ("memory_update", "id*, content*, category, importance", "Replace a memory record. hafıza güncelle"),
    ("memory_status", "", "Memory store statistics. hafıza durum"),
    ("memory_graph_add", "subject*, relation*, object*, confidence", "Add a knowledge-graph edge. hafıza graf ekle"),
    ("memory_graph_query", "query*, include_history, limit", "Query the knowledge graph. hafıza graf ara"),
    ("notes_list", "", "List notes. not listele"),
    ("note_read", "name*", "Read a note. not oku"),
    ("note_write", "name*, content*", "Write a note. not yaz kaydet"),
    ("note_search", "query*, limit", "Search notes. not ara"),
    ("list_sessions", "limit", "List past chat sessions. sohbet oturum listele"),
    ("read_session", "id*", "Read a past session. sohbet oturum oku"),
    ("session_search", "query*, limit", "Search past chats. geçmiş sohbet ara"),
    ("rag_ingest", "path*, text*", "Add text to the RAG store. belge ekle"),
    ("spawn_subagent", "task*", "Run an isolated analysis without tools; task must contain all needed text. alt ajan"),
    ("open_browser", "url*", "Open a URL or local media file in the side browser. tarayıcı aç göster"),
];

#[cfg(test)]
pub(super) fn expert_names() -> impl Iterator<Item = &'static str> {
    EXPERTS.iter().map(|(name, ..)| *name)
}

/// `call_expert_tool` açıklaması: her uzman aracın imzası. Sabit tablodan üretildiği için turlar arasında aynı kalır.
pub(super) fn gateway_description() -> String {
    let sigs: Vec<String> = EXPERTS.iter().map(|(n, s, _)| format!("{n}({s})")).collect();
    format!(
        "Calls an MCP tool: server + tool + args (server \"unity\" for the Unity Editor; get exact names and parameters from find_tool or list_mcp first). Without server, calls one of these expert tools (* = required): {}.",
        sigs.join(", ")
    )
}

/// JSON Schema'yı `a*: string, b: 'x'|'y'` biçimine indirger.
pub(super) fn schema_signature(schema: &Value) -> String {
    let required: Vec<&str> = schema
        .get("required")
        .and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_str()).collect())
        .unwrap_or_default();
    let Some(props) = schema.get("properties").and_then(|v| v.as_object()) else {
        return String::new();
    };
    let ty = |p: &Value| -> String {
        if let Some(vals) = p.get("enum").and_then(|v| v.as_array()) {
            return vals.iter().take(8).map(|v| v.to_string()).collect::<Vec<_>>().join("|");
        }
        match p.get("type") {
            Some(Value::String(t)) if t == "array" => {
                format!("{}[]", p.pointer("/items/type").and_then(|v| v.as_str()).unwrap_or("any"))
            }
            Some(Value::String(t)) => t.clone(),
            _ => "any".to_string(),
        }
    };
    let mut parts: Vec<(bool, String)> = props
        .iter()
        .map(|(k, p)| {
            let req = required.contains(&k.as_str());
            (!req, format!("{k}{}: {}", if req { "*" } else { "" }, ty(p)))
        })
        .collect();
    parts.sort_by_key(|(optional, _)| *optional);
    let extra = parts.len().saturating_sub(10);
    let mut out = parts.into_iter().take(10).map(|(_, s)| s).collect::<Vec<_>>().join(", ");
    if extra > 0 {
        out.push_str(&format!(", +{extra} opsiyonel"));
    }
    out
}

fn first_sentence(s: &str, max: usize) -> String {
    let flat = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let cut = flat.find(". ").map(|i| &flat[..=i]).unwrap_or(&flat);
    truncate_utf8_chars(cut, max)
}

fn mcp_call_line(server: &str, tool: &str, schema: &Value) -> String {
    format!("call_expert_tool(server=\"{server}\", tool=\"{tool}\", args={{{}}})", schema_signature(schema))
}

/// `list_mcp` sonucu: araç başına tek satır imza.
pub(super) fn format_mcp_tool_list(server: &str, tools: &[Value]) -> String {
    let mut out = format!(
        "{server}: {} araç. Çağrı: call_expert_tool(server=\"{server}\", tool=\"<ad>\", args={{...}})  (* = zorunlu)\n",
        tools.len()
    );
    for t in tools {
        let name = t.get("name").and_then(|v| v.as_str()).unwrap_or("");
        let desc = first_sentence(t.get("description").and_then(|v| v.as_str()).unwrap_or(""), 140);
        out.push_str(&format!("- {name}({}) — {desc}\n", schema_signature(t.get("inputSchema").unwrap_or(&Value::Null))));
    }
    out
}

/// Sunucunun canlı araç listesini arama indeksine yazar; kaldırılan araçları siler.
pub(super) fn index_mcp_tools(db: &Path, server: &str, tools: &[Value]) {
    if tools.is_empty() || !db.exists() {
        return;
    }
    let res = with_db_write(db, |c| {
        let tx = c.transaction()?;
        tx.execute("DELETE FROM araclar WHERE ns = ?1", params![server])?;
        for t in tools {
            let name = t.get("name").and_then(|v| v.as_str()).unwrap_or("");
            if name.is_empty() {
                continue;
            }
            tx.execute(
                "INSERT OR REPLACE INTO araclar (ns, ad, baslik, aciklama, semajson, kategori, guncelleme) VALUES (?1, ?2, ?2, ?3, ?4, 'mcp', ?5)",
                params![
                    server,
                    name,
                    t.get("description").and_then(|v| v.as_str()).unwrap_or(""),
                    t.get("inputSchema").cloned().unwrap_or_else(|| json!({})).to_string(),
                    now_ms() as f64 / 1000.0
                ],
            )?;
        }
        tx.commit()
    });
    if let Err(e) = res {
        eprintln!("[tool_catalog] {server} indekslenemedi: {e}");
    }
}

struct IndexedTool {
    server: String,
    name: String,
    desc: String,
    schema: Value,
}

fn indexed_tools(db: &Path) -> Vec<IndexedTool> {
    let Ok(conn) = open_sqlite_ro(db) else { return Vec::new() };
    let Ok(mut st) = conn.prepare("SELECT ns, ad, aciklama, semajson FROM araclar") else { return Vec::new() };
    let rows = st.query_map([], |r| {
        Ok(IndexedTool {
            server: r.get(0)?,
            name: r.get(1)?,
            desc: r.get::<_, Option<String>>(2)?.unwrap_or_default(),
            schema: r
                .get::<_, Option<String>>(3)?
                .and_then(|s| serde_json::from_str(&s).ok())
                .unwrap_or(Value::Null),
        })
    });
    rows.map(|it| it.flatten().collect()).unwrap_or_default()
}

/// Hatalı MCP çağrısının sonuna eklenecek düzeltme bilgisi: aracın imzası ya da sunucudaki araç adları.
pub(super) fn mcp_usage_hint(db: &Path, server: &str, tool: &str) -> String {
    let tools: Vec<IndexedTool> = indexed_tools(db).into_iter().filter(|t| t.server.eq_ignore_ascii_case(server)).collect();
    if let Some(t) = tools.iter().find(|t| t.name == tool) {
        return format!("\n[DOĞRU ÇAĞRI: {}]", mcp_call_line(&t.server, &t.name, &t.schema));
    }
    if tools.is_empty() {
        return format!("\n[Araç adlarını görmek için: call_expert_tool(tool=\"list_mcp\", args={{server: \"{server}\"}})]");
    }
    let names: Vec<&str> = tools.iter().map(|t| t.name.as_str()).take(60).collect();
    format!("\n[{server} araçları: {}]", names.join(", "))
}

/// `find_tool`: uzman ve MCP araçlarını puanlayıp en iyi 8 sonucu çağrı biçimiyle verir.
pub(super) fn find_tool(db: &Path, synonym_root: &Path, mcps: &[Value], query: &str) -> String {
    let enabled: Vec<String> = mcps
        .iter()
        .filter(|m| super::config_api::mcp_is_enabled(m))
        .filter_map(|m| m.get("name").and_then(|v| v.as_str()).map(String::from))
        .collect();
    let words: Vec<String> = minus_memory::normalize_tr_lower(query)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 2)
        .map(String::from)
        .collect();
    let synonyms: Vec<String> = minus_tools::expand_query_terms(synonym_root, query).into_iter().skip(1).collect();
    let score = |name: &str, server: &str, desc: &str| -> i32 {
        let (n, s, d) = (
            minus_memory::normalize_tr_lower(name),
            minus_memory::normalize_tr_lower(server),
            minus_memory::normalize_tr_lower(desc),
        );
        let mut p = 0;
        for w in &words {
            // Türkçe eklere dayanıklılık: uzun sözcükte ilk 5 harf kökü yeterli.
            let stem: String = if w.chars().count() > 6 { w.chars().take(5).collect() } else { w.clone() };
            p += if n == *w { 8 } else if n.contains(stem.as_str()) { 4 } else { 0 };
            p += if s == *w { 5 } else { 0 };
            p += if d.contains(stem.as_str()) { 2 } else { 0 };
        }
        p + synonyms.iter().filter(|t| t.chars().count() >= 3 && (n.contains(t.as_str()) || d.contains(t.as_str()))).count().min(2) as i32
    };

    let mut hits: Vec<(i32, String)> = Vec::new();
    for (name, sig, desc) in EXPERTS {
        let p = score(name, "", desc);
        if p > 0 {
            hits.push((p + 1, format!("- call_expert_tool(tool=\"{name}\", args={{{sig}}}) — {desc}")));
        }
    }
    let all = indexed_tools(db);
    for t in &all {
        let is_unity = t.server == "unity";
        if !is_unity && !enabled.iter().any(|e| e.eq_ignore_ascii_case(&t.server)) {
            continue;
        }
        let p = score(&t.name, &t.server, &t.desc);
        if p > 0 {
            let call = mcp_call_line(&t.server, &t.name, &t.schema);
            hits.push((p, format!("- {call} — {}", first_sentence(&t.desc, 140))));
        }
    }
    hits.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));

    let mut out = if hits.is_empty() {
        format!("'{query}' için araç bulunamadı.\n")
    } else {
        "En uygun araçlar (* = zorunlu parametre):\n".to_string()
    };
    for (_, line) in hits.iter().take(8) {
        out.push_str(line);
        out.push('\n');
    }
    let servers: Vec<String> = enabled
        .iter()
        .map(|e| match all.iter().filter(|t| t.server.eq_ignore_ascii_case(e)).count() {
            0 => format!("{e} (list_mcp ile listele)"),
            n => format!("{e} ({n})"),
        })
        .collect();
    out.push_str(&format!("MCP sunucuları: {}", servers.join(", ")));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_returns_ready_to_use_calls_and_repairs_wrong_mcp_calls() {
        let dir = env::temp_dir().join(format!("minus_catalog_{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let db = dir.join("idx.db");
        with_db_write(&db, |c| {
            c.execute_batch("CREATE TABLE IF NOT EXISTS araclar(ns TEXT, ad TEXT, baslik TEXT, aciklama TEXT, semajson TEXT, kategori TEXT, guncelleme REAL, PRIMARY KEY(ns, ad))")
        })
        .unwrap();
        let tools = vec![
            json!({"name": "query-docs", "description": "Fetch library documentation. More.", "inputSchema": {
                "properties": {"tokens": {"type": "integer"}, "libraryId": {"type": "string"}, "query": {"type": "string"}},
                "required": ["libraryId", "query"]}}),
            json!({"name": "resolve-library-id", "description": "Resolve a library name", "inputSchema": {}}),
        ];
        index_mcp_tools(&db, "context7", &tools);
        let mcps = [json!({"name": "context7", "enable": true}), json!({"name": "github", "enable": true})];
        let out = find_tool(&db, &dir, &mcps, "library documentation");
        assert!(out.contains("server=\"context7\", tool=\"query-docs\", args={libraryId*: string, query*: string, tokens: integer}"), "{out}");
        assert!(out.contains("github (list_mcp ile listele)") && out.contains("context7 (2)"), "{out}");
        assert!(find_tool(&db, &dir, &mcps, "notlarda ara").contains("note_search"));
        assert!(mcp_usage_hint(&db, "context7", "query-docs").contains("libraryId*"));
        assert!(mcp_usage_hint(&db, "context7", "docs").contains("resolve-library-id"));
        index_mcp_tools(&db, "context7", &tools[..1]);
        assert!(!mcp_usage_hint(&db, "context7", "x").contains("resolve-library-id"), "kaldırılan araç indekste kalmamalı");
        assert!(format_mcp_tool_list("context7", &tools).contains("- query-docs(libraryId*: string"));
        let _ = fs::remove_dir_all(&dir);
    }
}

//! Modelin uzman/MCP araçlarını ilk denemede doğru çağırması için araç kataloğu:
//! her sonuç, kopyalanıp doldurulacak çağrı biçimini ve parametrelerini içerir (`*` = zorunlu).

use minus_core::tool_names as tool;
use super::*;

/// `call_expert_tool` araçları: ad, parametreler, açıklama (arama için Türkçe anahtar sözcüklerle).
const EXPERTS: &[(&str, &str, &str)] = &[
    ("analyze_project", "path", "Detect tech stack, languages, manifests, file distribution. proje analiz teknoloji dil"),
    ("ast_search", "pattern*, lang*, path, limit", "Structural code search via ast-grep, e.g. pattern='fn $NAME($$$) { $$$ }', lang='rust'. kod yapı arama"),
    ("file_outline", "path*, skip", "List the functions, classes and types in one code file with line ranges, to read only the part you need. kod dosyası özet içindekiler fonksiyon listesi"),
    ("find_symbol", "name*, path", "Find where a function, class or type is defined, by name. kod sembol tanım fonksiyon sınıf nerede tanımlı"),
    ("find_references", "name*, path", "Find every place a function, class or variable is used in code, comments and strings excluded. kod referans kullanım nerede kullanılıyor çağrılıyor"),
    ("directory_tree", "path*, max_depth", "Recursive folder tree. klasör dizin ağacı yapısı göster"),
    ("create_skill", "name*, description*, content*", "Create or update a skill. beceri oluştur"),
    ("search_skills", "query*, limit", "Search skills by keyword. beceri ara"),
    ("call_sculta", "tool* (eval|inspect|tx|export), args*", "3D modeling/CAD. 3b model tasarım parça üret; read_skill sculta first"),
    ("schedule_task", "action* (create|list|delete|pause|resume|run), name, prompt, in_minutes, at ('YYYY-MM-DD HH:MM'), cron, id", "Reminders and scheduled or recurring jobs that Minus runs itself; prompt is what the model does at that time. Use this, not Windows Task Scheduler. zamanlanmış görev zamanla hatırlat hatırlatma alarm her gün saat kur tekrarla"),
    ("list_mcp", "server", "List MCP servers, or one server's tools with parameters. mcp sunucu listele"),
    ("memory_delete", "id*", "Delete a memory record permanently; only when the user asks to forget it. hafıza bilgi kayıt sil unut"),
    ("memory_update", "id*, content*, category, importance", "Replace a memory record. hafıza güncelle"),
    ("memory_status", "", "Memory store statistics: number of records. hafıza kayıt sayısı kaç durum"),
    ("memory_graph_add", "subject*, relation*, object*, confidence", "Add a relation (edge) to the knowledge graph. bilgi graf ilişki ekle"),
    ("memory_graph_query", "query*, include_history, as_of, limit", "Query the knowledge graph; as_of (a date such as 2024-05-01) returns what was true then. bilgi graf ilişki ara sorgula"),
    ("notes_list", "", "List notes. not listele"),
    ("note_read", "name*", "Read a note. not oku aç göster"),
    ("note_write", "name*, content*", "Write a note. not yaz kaydet"),
    ("note_delete", "name*", "Delete a note (its last text stays recoverable). not sil kaldır"),
    ("note_search", "query*, limit", "Search notes. not ara bul"),
    ("list_sessions", "limit", "List past chats (sessions). geçmiş sohbet oturum konuşma listele"),
    ("read_session", "id*, skip", "Read a past chat session. geçmiş eski sohbet konuşma oturum oku aç göster"),
    ("session_search", "query*, limit", "Search past chats (sessions). geçmiş eski sohbet konuşma ara bul"),
    ("rag_ingest", "path*, text*", "Add text to the RAG store. belge ekle"),
    ("spawn_subagent", "task* - read-only research in a separate context, returns only the conclusion", "Research a question in a separate context with read-only file, document and web tools; returns only the conclusion. task must be self-contained. alt ajan araştır incele"),
    ("open_browser", "url*", "Open a URL or a local file (HTML, image, PDF, 3D...) in the side browser. tarayıcı aç göster"),
];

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

/// Sunucunun canlı araç listesini arama dizinine yazar.
pub(super) fn index_mcp_tools(db: &Path, server: &str, tools: &[Value]) {
    if let Err(e) = minus_mcp_server::index_tools(db, server, tools) {
        eprintln!("[tool_catalog] {server} indekslenemedi: {e}");
    }
}

/// Sunucuların dizindeki araç sayısı; anahtar küçük harfli sunucu adıdır.
pub(super) fn indexed_counts(db: &Path) -> HashMap<String, usize> {
    indexed_tools(db).into_iter().fold(HashMap::new(), |mut counts, t| {
        *counts.entry(t.server.to_lowercase()).or_default() += 1;
        counts
    })
}

struct IndexedTool {
    server: String,
    name: String,
    desc: String,
    schema: Value,
    category: String,
}

fn indexed_tools(db: &Path) -> Vec<IndexedTool> {
    let Ok(conn) = open_sqlite_ro(db) else { return Vec::new() };
    let Ok(mut st) = conn.prepare("SELECT ns, ad, aciklama, semajson, kategori FROM araclar") else { return Vec::new() };
    let rows = st.query_map([], |r| {
        Ok(IndexedTool {
            server: r.get(0)?,
            name: r.get(1)?,
            desc: r.get::<_, Option<String>>(2)?.unwrap_or_default(),
            schema: r
                .get::<_, Option<String>>(3)?
                .and_then(|s| serde_json::from_str(&s).ok())
                .unwrap_or(Value::Null),
            category: r.get::<_, Option<String>>(4)?.unwrap_or_default(),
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

/// Her turda modele zaten verilen araçlar: ad ve arama sözcükleri. `find_tool` bunları da bulur; yoksa
/// model "belgelerimde ara" diye sorup elindeki `rag_search` yerine ilgisiz bir araca yönelirdi.
const CORE: &[(&str, &str)] = &[
    (tool::POWERSHELL, "run command terminal shell build test git install. komut çalıştır terminal derle kur"),
    (tool::RUN_BACKGROUND_JOB, "start long running command server in background. arka plan iş başlat sunucu"),
    (tool::VIEW_BACKGROUND_JOB, "background job output status. arka plan iş çıktı durum"),
    (tool::LIST_BACKGROUND_JOBS, "list background jobs. arka plan işleri listele"),
    (tool::STOP_BACKGROUND_JOB, "stop kill background job. arka plan iş durdur kapat"),
    (tool::READ_FILE, "read open file text pdf. dosya oku aç"),
    (tool::EDIT_FILE, "edit change replace text in file. dosya düzenle değiştir"),
    (tool::WRITE_FILE, "create write file. dosya yaz oluştur"),
    (tool::SEARCH_FILES, "search grep text in files code content. dosya içinde metin kod ara"),
    (tool::FIND_FILES, "find files by name glob. dosya adı bul"),
    (tool::LIST_DIRECTORY, "list folder directory. klasör listele"),
    (tool::WEB_SEARCH, "search web internet news. internet web ara haber güncel"),
    (tool::WEB_FETCH_CONTENT, "fetch read web page url article. web sayfa içerik getir site oku"),
    (tool::BROWSER_CONTROL, "browser page click type form fill login. tarayıcı sayfa tıkla düğme buton form doldur"),
    (tool::DESKTOP_CONTROL, "desktop window app screenshot mouse keyboard. masaüstü pencere uygulama ekran görüntü fare klavye"),
    (tool::RAG_SEARCH, "search documents knowledge base uploaded pdf. belge doküman yüklenen pdf içinde ara bul"),
    (tool::MEMORY_SEARCH, "search remember user memory fact. hafıza ara hatırla"),
    (tool::MEMORY_ADD, "save remember fact memory. hafıza kaydet ekle hatırla"),
    (tool::READ_SKILL, "read open skill guide. beceri oku aç"),
    (tool::MANAGE_TODOS, "todo checklist plan steps. görev listesi plan adım yapılacak"),
];

const STOP_WORDS: &[&str] = &[
    "ve", "veya", "ile", "icin", "için", "bir", "bu", "su", "şu", "o", "da", "de", "mi", "mı", "the", "a", "an", "to", "in", "of", "for", "my", "me", "and", "or", "with", "all", "any",
    "tool", "araç", "arac", "using", "use", "only", "when",
];

/// Arama sözcükleri: `snake_case` ve `camelCase` ayrılır, ek farkı ilk beş harfle giderilir
/// (Türkçede ek çözümleyicisine yakın sonuç veren yöntem: Can ve ark., 2008).
fn terms(text: &str) -> Vec<String> {
    let mut spaced = String::with_capacity(text.len() + 8);
    let mut before = ' ';
    for c in text.chars() {
        if c.is_uppercase() && before.is_lowercase() {
            spaced.push(' ');
        }
        spaced.push(c);
        before = c;
    }
    minus_memory::normalize_tr_lower(&spaced)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 2 && !STOP_WORDS.contains(w))
        .map(|w| w.chars().take(5).collect())
        .collect()
}

struct Candidate {
    line: String,
    name: String,
    /// Başarı kaydındaki adı: MCP aracında `sunucu.araç`.
    health: String,
    terms: HashMap<String, f64>,
    length: f64,
}

impl Candidate {
    fn new(server: &str, name: &str, desc: &str, line: String) -> Self {
        let mut weights: HashMap<String, f64> = HashMap::new();
        for (text, weight) in [(name, 2.0), (server, 1.0), (desc, 1.0)] {
            for term in terms(text) {
                *weights.entry(term).or_default() += weight;
            }
        }
        let health = if server.is_empty() { name.to_lowercase() } else { format!("{server}.{name}").to_lowercase() };
        Self { line, name: name.to_lowercase(), health, length: weights.values().sum(), terms: weights }
    }
}

/// BM25: sık geçen "listele", "ara" gibi sözcükler az, ayırt edici sözcükler çok puan getirir.
fn rank(candidates: &[Candidate], query: &str, synonyms: &[String]) -> Vec<(f64, usize)> {
    const K: f64 = 1.2;
    const B: f64 = 0.6;
    let count = candidates.len() as f64;
    let average = candidates.iter().map(|c| c.length).sum::<f64>() / count.max(1.0);
    let mut wanted: HashMap<String, f64> = HashMap::new();
    for synonym in synonyms {
        for term in terms(synonym) {
            wanted.insert(term, 0.3);
        }
    }
    for term in terms(query) {
        wanted.insert(term, 1.0);
    }
    let rarity: HashMap<&str, f64> = wanted
        .keys()
        .map(|t| {
            let found = candidates.iter().filter(|c| c.terms.contains_key(t)).count() as f64;
            (t.as_str(), (1.0 + (count - found + 0.5) / (found + 0.5)).ln())
        })
        .collect();
    let exact = query.trim().to_lowercase();
    let mut scored: Vec<(f64, usize)> = candidates
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let score: f64 = wanted
                .iter()
                .filter_map(|(t, weight)| {
                    let tf = c.terms.get(t)?;
                    Some(weight * rarity[t.as_str()] * tf * (K + 1.0) / (tf + K * (1.0 - B + B * c.length / average)))
                })
                .sum();
            (if c.name == exact { score + 1000.0 } else { score }, i)
        })
        .filter(|(score, _)| *score > 0.0)
        .collect();
    scored.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    scored
}

/// `find_tool`: çekirdek, uzman ve MCP araçlarından işe en uygun olanları çağrı biçimiyle verir.
pub(super) fn find_tool(db: &Path, success: &HashMap<String, f64>, synonym_root: &Path, mcps: &[Value], query: &str) -> String {
    const MAX_HITS: usize = 6;
    let enabled: Vec<String> = mcps
        .iter()
        .filter(|m| super::config_api::mcp_is_enabled(m))
        .filter_map(|m| m.get("name").and_then(|v| v.as_str()).map(String::from))
        .collect();
    let mut candidates: Vec<Candidate> = CORE
        .iter()
        .map(|(name, desc)| Candidate::new("", name, desc, format!("- {name}: already in your tool list, call it directly")))
        .collect();
    candidates.extend(EXPERTS.iter().map(|(name, sig, desc)| Candidate::new("", name, desc, format!("- call_expert_tool(tool=\"{name}\", args={{{sig}}}) — {desc}"))));
    let all = indexed_tools(db);
    for t in all.iter().filter(|t| t.server == "unity" || enabled.iter().any(|e| e.eq_ignore_ascii_case(&t.server))) {
        let line = format!("- {} — {}", mcp_call_line(&t.server, &t.name, &t.schema), first_sentence(&t.desc, 140));
        candidates.push(Candidate::new(&t.server, &t.name, &format!("{} {}", t.desc, t.category), line));
    }
    let synonyms: Vec<String> = minus_tools::expand_query_terms(synonym_root, query).into_iter().skip(1).collect();
    let mut hits = rank(&candidates, query, &synonyms);
    // Benzer iki araçtan sık hata veren geriye düşer; hiçbir araç engellenmez.
    for (score, i) in &mut hits {
        *score *= 0.7 + 0.3 * success.get(&candidates[*i].health).copied().unwrap_or(1.0);
    }
    hits.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));

    let mut out = if hits.is_empty() {
        format!("'{query}' için araç bulunamadı.\n")
    } else {
        "En uygun araçlar (* = zorunlu parametre):\n".to_string()
    };
    // En iyi sonucun çok altında kalanlar yalnızca yer kaplar.
    let floor = hits.first().map_or(0.0, |(best, _)| best * 0.35);
    for (_, i) in hits.iter().take(MAX_HITS).filter(|(score, _)| *score >= floor) {
        out.push_str(&candidates[*i].line);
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

/// `name*, lang* (a|b), limit` biçimindeki uzman imzasının form için şeması.
fn expert_schema(signature: &str) -> Value {
    let (mut props, mut required, mut depth, mut part) = (serde_json::Map::new(), Vec::new(), 0, String::new());
    for c in signature.chars().chain([',']) {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        if c != ',' || depth > 0 {
            part.push(c);
            continue;
        }
        let text = std::mem::take(&mut part);
        let name: String = text.trim().chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
        if name.is_empty() {
            continue;
        }
        let rest = &text.trim()[name.len()..];
        if rest.starts_with('*') {
            required.push(json!(name));
        }
        let kind = match name.as_str() {
            "limit" | "max_depth" | "skip" | "in_minutes" => "integer",
            "confidence" | "importance" => "number",
            "include_history" => "boolean",
            "args" => "object",
            _ => "string",
        };
        let mut prop = json!({ "type": kind });
        if let Some((_, inner)) = rest.split_once('(') {
            let inner = inner.trim_end_matches(')');
            if inner.contains('|') {
                prop["enum"] = inner.split('|').map(Value::from).collect();
            } else {
                prop["description"] = json!(inner);
            }
        }
        props.insert(name, prop);
    }
    json!({ "type": "object", "properties": props, "required": required })
}

/// Araçlar sayfası: modele her turda verilen araçlar, uzman araçlar ve açık MCP sunucularının araçları.
/// Çekirdek ve uzman kısmı modelin kullandığı tablolardan gelir; ayrı bir kopya tutulmaz.
pub(super) fn list_for_ui(db: &Path, synonym_root: &Path, mcps: &[Value], ns_filter: &str, search: &str) -> Value {
    let group = |name: &str| if name.starts_with("memory_") { "memory" } else if name.starts_with("note") { "notes" } else { "core" };
    let own = |name: &str, desc: &str, schema: Value| {
        json!({ "ns": group(name), "name": name, "description": desc, "inputSchema": schema, "runnable": tools_dispatch::HTTP_TOOLS.contains(&name) })
    };
    // (araç, aramada bakılan metin)
    let mut all: Vec<(Value, String)> = Vec::new();
    for tool in builtin_agent_tools_schema().as_array().into_iter().flatten() {
        let f = &tool["function"];
        let (name, desc) = (f["name"].as_str().unwrap_or(""), f["description"].as_str().unwrap_or(""));
        if name != tool::CALL_EXPERT_TOOL {
            let words = CORE.iter().find(|(n, _)| *n == name).map_or("", |(_, words)| words);
            all.push((own(name, desc, f["parameters"].clone()), format!("{name} {desc} {words}")));
        }
    }
    for (name, signature, desc) in EXPERTS {
        // Açıklamanın son cümlesi yalnızca aramaya yarayan Türkçe sözcüklerdir.
        let shown = desc.rsplit_once(". ").map_or(*desc, |(text, _)| text);
        all.push((own(name, shown, expert_schema(signature)), format!("{name} {desc}")));
    }
    for t in indexed_tools(db) {
        let open = t.server == "unity"
            || mcps.iter().any(|m| super::config_api::mcp_is_enabled(m) && m["name"].as_str().is_some_and(|n| n.eq_ignore_ascii_case(&t.server)));
        if open && !matches!(t.server.as_str(), "core" | "memory" | "notes") {
            let text = format!("{} {} {}", t.server, t.name, t.desc);
            all.push((json!({ "ns": t.server, "name": t.name, "description": t.desc, "inputSchema": t.schema, "runnable": true }), text));
        }
    }
    let mut counts = std::collections::BTreeMap::<String, usize>::new();
    for (tool, _) in &all {
        *counts.entry(tool["ns"].as_str().unwrap_or("").to_string()).or_default() += 1;
    }
    let wanted = minus_tools::expand_query_terms(synonym_root, search);
    let tools: Vec<Value> = all
        .into_iter()
        .filter(|(tool, text)| {
            let text = minus_memory::normalize_tr_lower(text);
            (ns_filter.is_empty() || tool["ns"] == ns_filter) && (wanted.is_empty() || wanted.iter().any(|w| text.contains(w.as_str())))
        })
        .map(|(tool, _)| tool)
        .collect();
    json!({ "tools": tools, "namespaces": counts.into_iter().map(|(ns, count)| json!({ "ns": ns, "count": count })).collect::<Vec<_>>() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tools_page_lists_what_the_model_has_with_real_parameters() {
        let dir = std::env::temp_dir().join(format!("minus_tools_page_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let db = dir.join("arac-index.db");
        rusqlite::Connection::open(&db).unwrap().execute_batch(
            "CREATE TABLE araclar(ns TEXT, ad TEXT, baslik TEXT, aciklama TEXT, semajson TEXT, kategori TEXT, guncelleme REAL, PRIMARY KEY(ns, ad));
             INSERT INTO araclar(ns, ad, aciklama, semajson) VALUES ('core','read_file','eski kayıt','{}'), ('acik','ping','Ping','{\"type\":\"object\"}'), ('kapali','pong','Pong','{}');",
        ).unwrap();
        let mcps = [json!({ "name": "acik", "enable": true }), json!({ "name": "kapali", "enable": false })];
        let list = |ns: &str, q: &str| list_for_ui(&db, &dir, &mcps, ns, q)["tools"].as_array().unwrap().clone();
        let named = |tools: &[Value], n: &str| tools.iter().filter(|t| t["name"] == n).cloned().collect::<Vec<_>>();

        let all = list("", "");
        let read = named(&all, "read_file");
        assert_eq!(read.len(), 1, "eski kayıt ikinci kez listelenmemeli");
        assert!(read[0]["inputSchema"]["properties"].get("path").is_some());
        assert_eq!(read[0]["runnable"], false);
        assert_eq!(named(&all, "ping").len(), 1);
        assert!(named(&all, "pong").is_empty(), "kapalı sunucunun aracı listelenmez");

        assert!(list("acik", "").iter().all(|t| t["ns"] == "acik"));
        assert_eq!(list("", "zamanlanmış görev")[0]["name"], "schedule_task");

        let task = &named(&all, "schedule_task")[0]["inputSchema"];
        assert_eq!(task["required"], json!(["action"]));
        assert_eq!(task["properties"]["action"]["enum"][0], "create");
        assert_eq!(task["properties"]["in_minutes"]["type"], "integer");
        assert_eq!(task["properties"].as_object().unwrap().len(), 7);
        assert_eq!(named(&all, "spawn_subagent")[0]["inputSchema"]["required"], json!(["task"]));
        let _ = fs::remove_dir_all(&dir);
    }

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
        let out = find_tool(&db, &HashMap::new(), &dir, &mcps, "library documentation");
        assert!(out.contains("server=\"context7\", tool=\"query-docs\", args={libraryId*: string, query*: string, tokens: integer}"), "{out}");
        assert!(out.contains("github (list_mcp ile listele)") && out.contains("context7 (2)"), "{out}");
        assert!(find_tool(&db, &HashMap::new(), &dir, &mcps, "notlarda ara").contains("note_search"));
        // Eş değer iki araçtan sürekli hata veren ikinci sıraya düşer, listeden çıkmaz.
        let twins: Vec<Value> = ["paint_a", "paint_b"].iter().map(|n| json!({"name": n, "description": "Paint a wall", "inputSchema": {}})).collect();
        index_mcp_tools(&db, "github", &twins);
        let order = |success: &HashMap<String, f64>| {
            let out = find_tool(&db, success, &dir, &mcps, "paint wall");
            (out.find("paint_a").unwrap(), out.find("paint_b").unwrap())
        };
        let (a, b) = order(&HashMap::from([("github.paint_a".to_string(), 0.0)]));
        assert!(b < a);
        let (a, b) = order(&HashMap::from([("github.paint_b".to_string(), 0.0)]));
        assert!(a < b);
        assert!(mcp_usage_hint(&db, "context7", "query-docs").contains("libraryId*"));
        assert!(mcp_usage_hint(&db, "context7", "docs").contains("resolve-library-id"));
        index_mcp_tools(&db, "context7", &tools[..1]);
        assert!(!mcp_usage_hint(&db, "context7", "x").contains("resolve-library-id"), "kaldırılan araç indekste kalmamalı");
        assert!(format_mcp_tool_list("context7", &tools).contains("- query-docs(libraryId*: string"));
        let _ = fs::remove_dir_all(&dir);
    }

    /// Soru, beklenen araç. Türkçe ekli, İngilizce ve çekirdek araçları kapsayan sorular.
    const QUESTIONS: &[(&str, &str)] = &[
        ("belgelerimde ara", "rag_search"),
        ("yüklediğim pdf içinde bilgi bul", "rag_search"),
        ("search my documents", "rag_search"),
        ("belge deposuna metin ekle", "rag_ingest"),
        ("notlarımda toplantıyı ara", "note_search"),
        ("yeni not kaydet", "note_write"),
        ("yarın sabah bana hatırlat", "schedule_task"),
        ("zamanlanmış görev kur", "schedule_task"),
        ("notu aç ve oku", "note_read"),
        ("bütün notları listele", "notes_list"),
        ("şu notu sil", "note_delete"),
        ("geçmiş sohbetlerde ara", "session_search"),
        ("eski konuşmayı oku", "read_session"),
        ("list past chats", "list_sessions"),
        ("bunu unut, hafızadan sil", "memory_delete"),
        ("hafıza kaydını düzelt", "memory_update"),
        ("kaç hafıza kaydı var", "memory_status"),
        ("bilgi grafında ilişki sorgula", "memory_graph_query"),
        ("grafa ilişki ekle", "memory_graph_add"),
        ("klasör ağacını göster", "directory_tree"),
        ("projenin teknolojilerini analiz et", "analyze_project"),
        ("detect tech stack", "analyze_project"),
        ("kodda yapısal arama", "ast_search"),
        ("bu fonksiyon nerede tanımlı", "find_symbol"),
        ("bu sınıf nerede kullanılıyor", "find_references"),
        ("dosyadaki fonksiyonları listele", "file_outline"),
        ("beceri oluştur", "create_skill"),
        ("hangi beceriler var, ara", "search_skills"),
        ("3b model tasarla", "call_sculta"),
        ("make a 3d cad part", "call_sculta"),
        ("mcp sunucularını listele", "list_mcp"),
        ("alt ajana araştırma yaptır", "spawn_subagent"),
        ("delegate analysis to a subagent", "spawn_subagent"),
        ("tarayıcıda siteyi aç göster", "open_browser"),
        ("internette ara", "web_search"),
        ("web sayfasının içeriğini getir", "web_fetch_content"),
        ("dosya içinde metin ara", "search_files"),
        ("ekran görüntüsü al", "desktop_control"),
        ("sayfadaki düğmeye tıkla", "browser_control"),
        ("arka planda sunucu başlat", "run_background_job"),
        ("github issue oluştur", "create_issue"),
        ("pull request listesi", "list_pull_requests"),
        ("kütüphane belgelerini getir", "query-docs"),
        ("unity sahnesine nesne ekle", "create_gameobject"),
        ("run a unity test", "run_tests"),
        ("find_files", "find_files"),
    ];

    /// Puanlama ve arama sözcükleri bu sorulara bakılarak ayarlanmadı; başarı burada ölçülür.
    const HELD_OUT: &[(&str, &str)] = &[
        ("sözleşme belgesindeki maddeyi bul", "rag_search"),
        ("dün ne konuşmuştuk", "session_search"),
        ("önceki sohbetin içeriğini göster", "read_session"),
        ("kullanıcının adını hatırla", "memory_add"),
        ("yanlış hatırladığın bilgiyi sil", "memory_delete"),
        ("alışveriş notuma bak", "note_read"),
        ("not defterinde kelime ara", "note_search"),
        ("klasör yapısını ağaç olarak çıkar", "directory_tree"),
        ("depoda hangi diller kullanılmış", "analyze_project"),
        ("find all functions matching a pattern structurally", "ast_search"),
        ("go to definition of a class", "find_symbol"),
        ("who calls this function", "find_references"),
        ("yeni bir beceri yaz", "create_skill"),
        ("bağlı mcp araçlarını göster", "list_mcp"),
        ("bir youtube videosunu tarayıcıda aç", "open_browser"),
        ("son dakika haberlerini ara", "web_search"),
        ("giriş formunu doldur", "browser_control"),
        ("hesap makinesi uygulamasını aç", "desktop_control"),
        ("çalışan işi durdur", "stop_background_job"),
        ("close an issue list on github", "list_issues"),
        ("unity konsol hatalarını oku", "read_console"),
        ("küp modeli üret", "call_sculta"),
        ("remember this preference", "memory_add"),
        ("rename a variable in a file", "edit_file"),
        ("adı config olan dosyaları bul", "find_files"),
        ("yapılacaklar listesi oluştur", "manage_todos"),
    ];

    fn sample_index(dir: &Path) -> PathBuf {
        fs::create_dir_all(dir).unwrap();
        let db = dir.join("idx.db");
        with_db_write(&db, |c| {
            c.execute_batch("CREATE TABLE IF NOT EXISTS araclar(ns TEXT, ad TEXT, baslik TEXT, aciklama TEXT, semajson TEXT, kategori TEXT, guncelleme REAL, PRIMARY KEY(ns, ad))")
        })
        .unwrap();
        let tools = |list: &[(&str, &str)]| -> Vec<Value> { list.iter().map(|(n, d)| json!({ "name": n, "description": d, "inputSchema": {} })).collect() };
        index_mcp_tools(&db, "github", &tools(&[
            ("create_issue", "Create a new issue in a GitHub repository"),
            ("list_issues", "List issues in a GitHub repository"),
            ("search_issues", "Search for issues and pull requests"),
            ("list_pull_requests", "List pull requests in a repository"),
            ("get_file_contents", "Get the contents of a file or directory from a GitHub repository"),
            ("search_code", "Search code across GitHub repositories"),
            ("create_pull_request", "Create a new pull request in a GitHub repository"),
        ]));
        index_mcp_tools(&db, "context7", &tools(&[
            ("query-docs", "Retrieves up-to-date documentation and code examples for any library (kütüphane belgeleri)"),
            ("resolve-library-id", "Resolves a package name to a library ID"),
        ]));
        index_mcp_tools(&db, "unity", &tools(&[
            ("create_gameobject", "Create a GameObject in the active Unity scene. sahne nesne ekle"),
            ("list_scene", "List objects in the open Unity scene"),
            ("run_tests", "Run Unity Test Runner tests"),
            ("read_console", "Read messages from the Unity console"),
            ("save_scene", "Save the open scene"),
        ]));
        db
    }

    #[test]
    fn the_right_tool_comes_first() {
        let dir = env::temp_dir().join(format!("minus_bulma_{}", std::process::id()));
        let db = sample_index(&dir);
        let mcps = [json!({"name": "github", "enable": true}), json!({"name": "context7", "enable": true}), json!({"name": "unity", "enable": true})];
        for (set, questions, need_first, need_top3) in [("ayar", QUESTIONS, 85, 95), ("ayrılmış", HELD_OUT, 60, 75)] {
        let (mut first, mut top3, mut size, mut wrong) = (0, 0, 0, Vec::new());
        let started = std::time::Instant::now();
        for (query, wanted) in questions {
            let out = find_tool(&db, &HashMap::new(), &dir, &mcps, query);
            size += out.chars().count();
            let rank = out.lines().filter(|l| l.starts_with("- ")).position(|l| {
                let named = l.split("tool=\"").nth(1).and_then(|r| r.split('"').next()).unwrap_or_else(|| l[2..].split(':').next().unwrap_or(""));
                named == *wanted
            });
            first += usize::from(rank == Some(0));
            top3 += usize::from(rank.is_some_and(|r| r < 3));
            if rank != Some(0) {
                wrong.push(format!("{query} → {wanted}: {rank:?}"));
            }
        }
        let n = questions.len();
        println!("{set} — ilk: {first}/{n}, ilk üç: {top3}/{n}, ortalama {} harf, {:?}\n{}", size / n, started.elapsed() / n as u32, wrong.join("\n"));
        assert!(first * 100 >= n * need_first && top3 * 100 >= n * need_top3, "{set}: {wrong:#?}");
        }
        let _ = fs::remove_dir_all(&dir);
    }
}

//! Bir sohbet turunun modele gidecek mesajlarını hazırlar.
//!
//! Sistem istemi her sohbette bayt bayt aynıdır (bkz. `prefix_pin`). Sohbete özel bilgi (klasör, oturum başı hafızası)
//! ilk kullanıcı mesajına yazılır ve onunla birlikte saklanır; sonradan değişen hafıza geçmişi bozmaz.

use super::*;
use minus_agent::context::{system_prompt, wrap_user_message};
use std::sync::OnceLock;

const MAX_CACHED_SESSIONS: usize = 16;
const MAX_SESSION_PREFIX_BYTES: usize = 4 * 1024 * 1024;
const RULES_MAX_CHARS: usize = 8000;
const SKILL_CATALOG_MAX_CHARS: usize = 6000;

const TOOL_GUIDE: &str = "Tool use: put independent calls in one turn so they run in parallel. Do not repeat a call whose result you already have. A write or edit that reports success is saved; do not read it back. When the user gives a link and asks about it, read it with web_fetch_content before answering, even if you think you know the page or video. Open a page directly with the browser tool, without testing the address first. When the context fills up, older messages are replaced by a summary: when studying large files, write your findings (file:line) as short text between reads. For 3+ step tasks create a checklist with manage_todos(action='batch_create', tasks=[...]) and mark each step done when it is finished; the next one starts by itself. Scheduled tasks, reminders and recurring jobs: call_expert_tool(tool='schedule_task', ...), which needs no script; use Windows Task Scheduler only when the user names it. Do not wait for a task to come due. SESSION FOLDER: every chat works in its own folder; its path is given in <session_info>. Relative paths and shell commands without cwd already run there, and everything you create goes there (a bare file name is sorted into `belgeler\\`, `kodlar\\`, `medya\\` or `veriler\\`; the tool result shows the final path). You have access to the whole PC, but read, search or change anything outside this folder only when the user names or points to it (a path, a folder, a program, a project); then use absolute paths. The other folders next to it belong to other chats; do not look into them on your own. SHOWING THINGS: show results in the chat instead of describing them. A file: ![Title](path), with the path relative to the session folder or absolute; this draws images, audio, video, 3D models (glb, gltf, fbx, obj, stl, ply, 3mf), pdf, csv, json, docx, xlsx and pptx. Several images in one paragraph form a gallery. Chart: a ```chart block whose first line is `bar: Title` (or hbar, line, area, pie, scatter), then CSV with a header row, or `file: data.csv`. Before and after: a ```compare block with the lines `Before: a.png` and `After: b.png`. ```mermaid, ```svg, ```html, ```csv and ```diff blocks and $$math$$ are drawn too. A file anywhere on this PC can be shown by its absolute path; do not copy it first. call_expert_tool(tool='open_browser', args={url: path}) opens a file in the side browser. Skill `gosterim` has the details.";
const WEB_DISABLED_NOTE: &str = "WEB_DISABLED: web/network tools (web_search, web_fetch_content, browser_control, open_browser) are turned off by the user for this message.";

/// Son turun mesajları. Veritabanındaki geçmişten farkı, görselleri ve sıkıştırılmış hâli olduğu gibi tutmasıdır;
/// sonraki tur motordaki önbellekle birebir aynı metni gönderir.
struct LiveSession {
    model: String,
    effort: String,
    messages: Vec<Value>,
    last_used_ms: i64,
}

static LIVE_SESSIONS: OnceLock<Mutex<HashMap<String, LiveSession>>> = OnceLock::new();

fn live_sessions() -> std::sync::MutexGuard<'static, HashMap<String, LiveSession>> {
    LIVE_SESSIONS.get_or_init(Default::default).locked()
}

fn approx_value_bytes(v: &Value) -> usize {
    match v {
        Value::Null => 4,
        Value::Bool(b) => if *b { 4 } else { 5 },
        Value::Number(_) => 12,
        Value::String(s) => s.len() + 2,
        Value::Array(arr) => 2 + arr.iter().map(|x| approx_value_bytes(x) + 1).sum::<usize>(),
        Value::Object(map) => {
            2 + map
                .iter()
                .map(|(k, val)| k.len() + 4 + approx_value_bytes(val))
                .sum::<usize>()
        }
    }
}

fn approx_messages_bytes(messages: &[Value]) -> usize {
    messages.iter().map(approx_value_bytes).sum()
}

pub(super) fn snapshot_session_live_messages(sid: &str, model: &str, effort: &str, messages: &[Value]) {
    if sid.is_empty() || messages.is_empty() {
        return;
    }
    let mut map = live_sessions();
    map.remove(sid);
    if approx_messages_bytes(messages) > MAX_SESSION_PREFIX_BYTES {
        return;
    }
    if map.len() >= MAX_CACHED_SESSIONS
        && let Some(oldest) = map.iter().min_by_key(|(_, v)| v.last_used_ms).map(|(k, _)| k.clone())
    {
        map.remove(&oldest);
    }
    map.insert(
        sid.to_string(),
        LiveSession { model: model.to_string(), effort: effort.to_string(), messages: messages.to_vec(), last_used_ms: now_ms() },
    );
}

pub(crate) fn invalidate_session_prefix_cache(sid: &str) {
    live_sessions().remove(sid);
}

pub(crate) fn clear_all_session_prefix_caches() {
    live_sessions().clear();
}

/// Sohbetin canlı mesajları (sistem istemi hariç). Model değiştiyse kullanılmaz.
fn live_history(sid: &str, model: &str) -> Option<Vec<Value>> {
    let mut map = live_sessions();
    let entry = map.get_mut(sid).filter(|e| e.model == model)?;
    entry.last_used_ms = now_ms();
    Some(entry.messages.iter().filter(|m| m["role"] != "system").cloned().collect())
}

/// Sohbetin son turundaki düşünme düzeyi; aynı düzey motorun önbelleğindeki metni korur.
pub(super) fn live_effort(sid: &str) -> Option<String> {
    live_sessions().get(sid).map(|s| s.effort.clone())
}

/// Sohbetin modele gidecek geçmişi (sistem istemi hariç).
pub(in crate::server) async fn load_history(state: &Arc<AppState>, sid: &str, model: &str) -> Vec<Value> {
    if let Some(messages) = live_history(sid, model) {
        return messages;
    }
    let (session_db, sid) = (state.paths.session_db.clone(), sid.to_string());
    tokio::task::spawn_blocking(move || super::compaction::load_compacted_history(&session_db, &sid)).await.unwrap_or_default()
}

/// Her sohbette aynı olan sistem istemi: kurallar, genel AGENTS.md, beceri kataloğu ve araç kullanım bilgisi.
pub(super) async fn load_system_prompt(state: &Arc<AppState>) -> String {
    let paths = state.paths.clone();
    tokio::task::spawn_blocking(move || {
        let rules = fs::read_to_string(&paths.kurallar_md)
            .map(|r| truncate_utf8_chars(r.trim(), RULES_MAX_CHARS))
            .unwrap_or_default();
        let agents = read_instruction_file(&paths.data_dir.join("AGENTS.md"), 4000).unwrap_or_default();
        let skills = build_skill_catalog(&paths.skills_dir, SKILL_CATALOG_MAX_CHARS);
        let place = format!("Minus itself, the app you run in, lives in `{}`.", paths.root.display());
        system_prompt(&[&rules, &agents, &skills, TOOL_GUIDE, &place])
    })
    .await
    .unwrap_or_else(|e| {
        eprintln!("[minus-chat] sistem istemi kurulamadı: {e}");
        TOOL_GUIDE.to_string()
    })
}

fn history_mentions(messages: &[Value], needle: &str) -> bool {
    messages.iter().any(|m| match &m["content"] {
        Value::String(text) => text.contains(needle),
        Value::Array(parts) => parts.iter().any(|p| p["text"].as_str().is_some_and(|t| t.contains(needle))),
        _ => false,
    })
}

/// Modele verilmiş hafıza satırları ve bölüm başlıkları; aynısı sohbette dururken yeniden eklenmez.
pub(super) fn headings_in(messages: &[Value]) -> std::collections::HashSet<String> {
    let mut found = std::collections::HashSet::new();
    let mut read = |text: &str| {
        for line in text.lines() {
            if line.starts_with("- ") {
                found.insert(line.to_string());
            } else if line.starts_with("[PROJECT ") && let Some(end) = line.find(']') {
                found.insert(line[..=end].to_string());
            }
        }
    };
    for m in messages.iter().filter(|m| m["role"] != "assistant") {
        match &m["content"] {
            Value::String(text) => read(text),
            Value::Array(parts) => parts.iter().filter_map(|p| p["text"].as_str()).for_each(&mut read),
            _ => {}
        }
    }
    found
}

fn rag_context(rag: &RagStore, query: &str, vectors: &[minus_memory::QueryVector]) -> String {
    let hits = rag.search(query, vectors, 2, minus_memory::Relevance::Strict).unwrap_or_else(|e| {
        eprintln!("[minus-chat] belge araması başarısız: {e}");
        Vec::new()
    });
    let lines: String = hits.iter().map(|hit| format!("\n- [{}] {}", hit.doc_path, truncate_utf8_chars(hit.content.trim(), 400))).collect();
    if lines.is_empty() { lines } else { format!("[MINUS RAG — İLGİLİ BELGELER]{lines}") }
}

/// Belge aramasının vektör için bekleyeceği en uzun süre. Hafıza aynı soruyu az önce sorduysa yanıt zaten bellektedir.
const RAG_VECTOR_PATIENCE: std::time::Duration = std::time::Duration::from_millis(500);
const MEMORY_VECTOR_PATIENCE: std::time::Duration = std::time::Duration::from_secs(3);

/// Mesaja göre değişen bağlam. `direct`: uyulacak bilgi (çağrılan beceri, proje kuralları, yarım iş, açık plan);
/// `background`: yalnız bilgi olarak kullanılacak hafıza, belge ve benzer iş kayıtları.
#[derive(Default)]
struct TurnContext {
    direct: String,
    background: String,
}

/// Kullanıcının kararı ya da tercihi olan hafıza satırı.
fn is_wish(line: &str) -> bool {
    line.starts_with("- [karar,") || line.starts_with("- [tercih,")
}

/// Mesajla ilgili hafızayı, uyulması gereken karar ve tercihlerle öteki bilgilere ayırır.
fn split_wishes(memories: &str) -> (String, String) {
    let (wishes, rest): (Vec<&str>, Vec<&str>) = memories.lines().partition(|l| is_wish(l));
    let wishes = match wishes.is_empty() {
        true => String::new(),
        false => format!("[THE USER DECIDED THIS EARLIER, and it bears on this message. Keep to it; if the request goes against it, say so first and do not offer a way around it.]\n{}", wishes.join("\n")),
    };
    let facts = if rest.iter().any(|l| l.starts_with("- ")) { rest.join("\n") } else { String::new() };
    (wishes, facts)
}

/// `said`: sohbette zaten duran hafıza satırları ve başlıklar.
async fn turn_context(state: &Arc<AppState>, sid: &str, content: &str, recall: bool, said: std::collections::HashSet<String>) -> TurnContext {
    let safe_query = minus_browser::redact_sensitive_text(content);
    let rag = RagStore::new(&state.paths.data_dir);
    // İki vektör de buluttan gelir; art arda istenirse her tur iki gidiş dönüş bekler.
    let (vector, rag_vectors) = tokio::join!(
        async {
            if !recall {
                return None;
            }
            let memory = crate::memory::Memory::new(&state.paths);
            // Ağ yanıt vermiyorsa tur beklemez; hafıza kelime aramasıyla bulunur.
            tokio::time::timeout(MEMORY_VECTOR_PATIENCE, crate::memory::query_vector(&memory, &safe_query)).await.unwrap_or_default()
        },
        async { if recall { tokio::time::timeout(RAG_VECTOR_PATIENCE, rag.query_vectors(&safe_query)).await.unwrap_or_default() } else { Vec::new() } },
    );
    let todos_path = session_todos_path(state, Some(sid));
    let (paths, st) = (state.paths.clone(), state.clone());
    let (content, chat) = (content.to_string(), sid.to_string());
    tokio::task::spawn_blocking(move || {
        let workspace = paths.root.to_string_lossy();
        let known = |line: &str| said.contains(line);
        let mut parts: Vec<String> = Vec::new();
        let mut background: Vec<String> = Vec::new();
        let mut wish = String::new();
        if recall {
            // Sohbetin seçili bir projesi yoktur; başka projenin kaydı, projesi satırda yazılı olarak gelir.
            // Mesajla ilgili karar ve tercih, listede dursa da yinelenir; uzun listede model onu gözden kaçırıyor.
            let (memories, hit_ids) = build_prompt_context(&paths.memory_db, &safe_query, "", vector.as_ref(), &|line| !is_wish(line) && known(line));
            let (wishes, facts) = split_wishes(&memories);
            wish = wishes;
            background.push(facts);
            touch_memory_access(&paths.memory_db, &hit_ids);
        }
        parts.push(super::project_rules::for_message(&st, &content, &known));
        let mentions = resolve_skill_mentions(&content, &paths.skills_dir);
        if recall && mentions.is_empty() && let Some(skill) = suggest_matching_skill(&paths.skills_dir, &content) {
            parts.push(format!("[ÖNERİLEN BECERİ: {skill} — read_skill ile aç]"));
        }
        parts.extend(mentions.into_iter().map(|(name, text)| format!("[YÜKLENEN @SKILL: {name}]\n{text}")));
        if recall {
            background.push(rag_context(&rag, &content, &rag_vectors));
            background.push(minus_memory::recall_similar_episodic_run(&paths.memory_db, &workspace, &content).unwrap_or_default());
        }
        let previous = GenerationRunStore::new(&paths.data_dir).load_latest_checkpoint(&chat);
        parts.push(previous.as_ref().and_then(minus_agent::context::unfinished_run_note).unwrap_or_default());
        parts.push(todos::format_plan_context(&todos::load_todos(&todos_path)));
        parts.push(wish);
        let joined = |mut list: Vec<String>| {
            list.retain(|p| !p.is_empty());
            list.join("\n\n")
        };
        TurnContext { direct: joined(parts), background: joined(background) }
    })
    .await
    .unwrap_or_else(|e| {
        eprintln!("[minus-chat] tur bağlamı hazırlanamadı: {e}");
        TurnContext::default()
    })
}

/// Sohbetin klasörü ve oturum başı hafızası. Geçmişte zaten varsa yeniden yazılmaz; sıkıştırma onu özetlediyse geri gelir.
async fn session_info(state: &Arc<AppState>, sid: &str, history: &[Value]) -> String {
    let root = &state.paths.root;
    let folder = session_workspace(state, Some(sid));
    let line = format!("Session folder: `{}`", folder.display());
    let known = history_mentions(history, &line);
    let (session_db, chat) = (state.paths.session_db.clone(), sid.to_string());
    let (memory_db, workspace) = (state.paths.memory_db.clone(), root.to_string_lossy().to_string());
    tokio::task::spawn_blocking(move || {
        // Klasör ilk mesajda hazır olur; yoksa model boş klasör yerine başka sohbetlerinkine bakıyor.
        if let Err(e) = fs::create_dir_all(&folder) {
            eprintln!("[minus-chat] sohbet klasörü açılamadı ({}): {e}", folder.display());
        }
        if known {
            return String::new();
        }
        let character = characters::character_prompt(&session_db, &chat);
        [line, build_session_start_context(&memory_db, &workspace), character].into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join("\n")
    })
    .await
    .unwrap_or_default()
}

/// Sohbetin gideceği motor ya da bulut hizmeti.
pub(super) struct Backend {
    pub(super) cloud_provider: Option<minus_agent::cloud::CloudProviderConfig>,
    pub(super) use_strata: bool,
    pub(super) base: String,
    pub(super) request_model: String,
}

pub(super) async fn resolve_backend(state: &Arc<AppState>, active_model: &str) -> Backend {
    let paths = state.paths.clone();
    let model = active_model.to_string();
    let local = Backend { cloud_provider: None, use_strata: false, base: paths.llama_base(), request_model: model.clone() };
    tokio::task::spawn_blocking(move || {
        if let Some(cloud) = minus_agent::cloud::get_active_cloud_provider(&paths.data_dir) {
            return Backend { base: cloud.resolved_base_url(), request_model: cloud.resolved_model(), use_strata: false, cloud_provider: Some(cloud) };
        }
        let prefer_strata = model.starts_with("strata-") || model.eq_ignore_ascii_case("strata") || !port_open(paths.llama_port);
        if prefer_strata && port_open(paths.strata_port) {
            return Backend { cloud_provider: None, use_strata: true, base: minus_core::local_url(paths.strata_port), request_model: model };
        }
        let sections = parse_ini_sections(&fs::read_to_string(&paths.modeller_ini).unwrap_or_default());
        let request_model = if model != "strata" && sections.contains_key(&model) {
            model
        } else {
            sections.keys().find(|k| *k != "*" && *k != "strata").cloned().unwrap_or(model)
        };
        Backend { cloud_provider: None, use_strata: false, base: minus_core::local_url(paths.llama_port), request_model }
    })
    .await
    .unwrap_or(local)
}

/// Bağlam boyutu; Strata'da ayar dosyasındaki değil, motorun gerçekten açtığı boyut.
pub(super) async fn resolve_ctx_size(state: &Arc<AppState>, backend: &Backend, configured: u64) -> u64 {
    if let Some(cloud) = &backend.cloud_provider {
        return cloud.context_size.max(8192);
    }
    if !backend.use_strata {
        return llama_chat_ctx(state, &backend.request_model, configured).await;
    }
    let port = state.paths.strata_port;
    let loaded = fetch_strata_loaded_ctx(&state.http, port).await;
    let monitored = fetch_strata_monitor_json_fresh(&state.http, port, false).await.and_then(|m| m.pointer("/context/maxTokens")?.as_u64());
    [loaded, monitored].into_iter().flatten().filter(|&v| v > 0).min().unwrap_or(configured)
}

/// Etkin modelin adı ve çalışan motorun gerçek bağlamı; dış ajanlara bu bildirilir.
pub(crate) async fn active_model_and_context(state: &Arc<AppState>) -> (String, u64) {
    let yaml = state.paths.qwen_yaml.clone();
    let (model, _, configured) = tokio::task::spawn_blocking(move || read_active_model_from_yaml(&yaml)).await.unwrap_or_default();
    let backend = resolve_backend(state, &model).await;
    let context = resolve_ctx_size(state, &backend, configured).await;
    (model, context)
}

/// llama-server bağlamı aynı anda yanıtlanan isteklere böler; bir sohbete düşen payı kendisi bildirir.
async fn llama_chat_ctx(state: &Arc<AppState>, model: &str, configured: u64) -> u64 {
    let reported = async {
        let url = format!("{}/v1/models", state.paths.llama_base());
        let list: Value = state.http.get(url).timeout(Duration::from_secs(2)).send().await.ok()?.json().await.ok()?;
        let entry = list["data"].as_array()?.iter().find(|m| m["id"] == model)?.clone();
        entry["context_length"].as_u64().or_else(|| entry.pointer("/meta/n_ctx")?.as_u64()).filter(|&n| n > 0)
    };
    if let Some(ctx) = reported.await {
        return ctx.min(configured);
    }
    let ini = parse_ini_sections(&fs::read_to_string(&state.paths.modeller_ini).unwrap_or_default());
    let setting = |key: &str| [model, "*"].iter().find_map(|section| ini.get(*section)?.get(key).cloned());
    let slots = setting("parallel").and_then(|n| n.parse::<u64>().ok()).filter(|&n| n > 0).unwrap_or(1);
    if setting("kv-unified").is_some_and(|v| matches!(v.as_str(), "true" | "on" | "1")) { configured } else { configured / slots }
}

/// Sohbetin son bağlam uzunluğu ve ölçülen gerçek/tahmini belirteç oranı.
pub(super) async fn load_calibration(state: &Arc<AppState>, sid: &str) -> (u64, f64) {
    let (state, sid) = (state.clone(), sid.to_string());
    tokio::task::spawn_blocking(move || {
        let _guard = state.metrics_lock.locked();
        let metrics = load_web_metrics(&state.paths.web_metrics_json);
        let entry = metrics.get(&sid);
        let context_len = entry.and_then(|v| v["context_len"].as_u64()).unwrap_or(0);
        let ratio = entry.and_then(|v| v["token_ratio"].as_f64()).filter(|r| r.is_finite() && *r > 0.2);
        (context_len, ratio.map_or(1.0, |r| r.clamp(0.75, 2.20)))
    })
    .await
    .unwrap_or((0, 1.0))
}

pub(super) struct PreparedChat {
    pub(super) messages: Vec<Value>,
    pub(super) llm_user_text: String,
    pub(super) est_tokens: u64,
    pub(super) backend: Backend,
}

pub(super) async fn prepare_chat_context(
    state: &Arc<AppState>,
    sid: &str,
    content: &str,
    image_data_url: &str,
    active_model: &str,
    web_enabled: bool,
) -> PreparedChat {
    let system = load_system_prompt(state).await;
    let history = load_history(state, sid, active_model).await;
    let recall = worth_recalling(content);
    let mut info = session_info(state, sid, &history).await;
    if !web_enabled {
        info = format!("{info}\n{WEB_DISABLED_NOTE}");
    }
    if let Some(note) = super::self_review::start_note(&state.paths.data_dir, content) {
        info = format!("{info}\n{note}");
    }
    let mut said = headings_in(&history);
    said.extend(info.lines().filter(|l| l.starts_with("- ")).map(str::to_string));
    let turn = turn_context(state, sid, content, recall, said).await;
    if !turn.direct.is_empty() {
        info = format!("{info}\n\n{}", turn.direct);
    }
    let llm_user_text = wrap_user_message(content, &info, &turn.background);

    let mut messages = vec![json!({ "role": "system", "content": system })];
    messages.extend(history);
    if image_data_url.is_empty() {
        append_user_message_merged(&mut messages, &llm_user_text);
    } else {
        append_user_multimodal_merged(&mut messages, &llm_user_text, image_data_url);
    }
    let est_tokens = estimate_messages_tokens(&messages) as u64;

    let backend = resolve_backend(state, active_model).await;
    PreparedChat { messages, llm_user_text, est_tokens, backend }
}

/// Mesaj geçmişte aranacak kadar söz taşıyor mu? Neyin ilgili olduğuna burada değil, her kaynağın kendi aramasında karar verilir.
fn worth_recalling(prompt: &str) -> bool {
    let prompt = prompt.trim();
    !prompt.starts_with('/') && prompt.chars().count() >= 12
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_character_is_written_once_and_the_shared_prompt_stays_the_same() {
        let (state, dir) = crate::server::tests::make_test_state("karakter_istem");
        let db = state.paths.session_db.clone();
        with_db_write(&db, |c| c.execute_batch("INSERT INTO sessions (id) VALUES ('kart'), ('duz');")).unwrap();
        let card = minus_memory::CharacterCard { id: 1, name: "Çağrı".into(), system_prompt: "Korsan gibi konuş.".into(), first_message: "Hoş geldin!".into(), tags: String::new(), face: String::new() };
        characters::assign(&db, "kart", &card).unwrap();
        let first = prepare_chat_context(&state, "kart", "selam", "", "m", true).await;
        let plain = prepare_chat_context(&state, "duz", "selam", "", "m", true).await;
        assert_eq!(first.messages[0], plain.messages[0], "ortak sistem istemi karakterden etkilenmez");
        assert!(first.llm_user_text.contains("Korsan gibi konuş.") && !plain.llm_user_text.contains("character_card"), "{}", first.llm_user_text);
        assert_eq!(minus_agent::own_user_text(&first.llm_user_text), "selam", "kart kullanıcının sözü sayılmaz");

        let said = json!({ "role": "user", "content": first.llm_user_text }).to_string();
        with_db_write(&db, |c| c.execute("INSERT INTO session_items (session_id, position, item_type, message_json) VALUES ('kart', 0, 'message', ?1)", [&said])).unwrap();
        let second = prepare_chat_context(&state, "kart", "devam et", "", "m", true).await;
        assert!(!second.llm_user_text.contains("character_card"), "{}", second.llm_user_text);
        assert!(second.messages[1]["content"].as_str().unwrap().contains("Korsan gibi konuş."));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_decision_about_the_message_is_set_apart_from_plain_facts() {
        let (wishes, facts) = split_wishes("[RELATED MEMORIES: x]\n- [karar, 2027-01-01] Model klasörü silinmez.\n- [sistem, 2027-01-01] Ekran kartı RTX 4080.");
        assert!(wishes.ends_with("Model klasörü silinmez.") && !wishes.contains("RTX"));
        assert!(facts.contains("RTX") && !facts.contains("silinmez"));
        assert_eq!(split_wishes("[RELATED MEMORIES: x]\n- [karar, 2027-01-01] Yalnız bu.").1, "");
    }

    #[test]
    fn live_history_survives_until_the_model_changes() {
        let sid = "test-live-history";
        let messages = [json!({ "role": "system", "content": "eski" }), json!({ "role": "user", "content": "Session folder: `C:\\x`" })];
        snapshot_session_live_messages(sid, "m1", "high", &messages);
        assert_eq!(live_effort(sid).as_deref(), Some("high"));
        let history = live_history(sid, "m1").unwrap();
        assert_eq!(history, messages[1..], "sistem istemi her turda yeniden kurulur");
        assert!(history_mentions(&history, "Session folder: `C:\\x`"));
        assert!(!history_mentions(&history, "Session folder: `C:\\y`"));
        assert!(live_history(sid, "m2").is_none());
        invalidate_session_prefix_cache(sid);
        assert!(live_history(sid, "m1").is_none());
    }

    const FOLLOW_UPS: [&str; 8] = [
        "bu tasarımına kaç puan verirsin",
        "neyi aradın anlamadım",
        "onu puanla dedim senin kafan nereye gitti",
        "hayır yine kafan gitti f1 aracını diyorum puanla diye",
        "bunları tekrardan kontrol edebilir misin",
        "onları yeniden özetle baksana",
        "tamam devam et lütfen",
        "bu paragrafı biraz daha kısalt",
    ];

    fn library(name: &str) -> (RagStore, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("minus_ctx_{name}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let rag = RagStore::new(&dir);
        for (path, text) in [
            ("kombi.md", "# Kombi bakımı\n\nKombi basıncı 1,5 bar olmalı. Basınç düşerse doldurma vanası açılır ve kazan suyu tamamlanır."),
            ("arayuz.md", "# Arayüz raporu\n\nMinus web arayüzünün tasarım raporu: kenar çubuğu daraltıldı, renkler yeniden seçildi, kontrol edildi."),
            ("rust.md", "# Rust notları\n\nDerleme hatalarını çözmek için önce cargo check çalıştırılır. Sonra testler koşulur."),
            ("gezi.md", "# Gezi planı\n\nKapadokya gezisi için balon turu sabah erken saatte yapılıyor, otel merkezde."),
            ("butce.md", "# Bütçe\n\nAylık market harcaması hedefi aşıldı, tekrar gözden geçirilecek."),
        ] {
            rag.ingest_text(path, "api", text, 0).unwrap();
        }
        (rag, dir)
    }

    #[test]
    fn follow_ups_bring_no_unrelated_document() {
        let (rag, dir) = library("takip");
        for text in FOLLOW_UPS {
            assert_eq!(rag_context(&rag, text, &[]), "", "{text}");
        }
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_question_about_a_document_brings_it_in_any_chat() {
        let (rag, dir) = library("soru");
        for (text, path) in [("kombinin basıncı kaç olmalı", "kombi.md"), ("Minus web arayüzü tasarım raporunu incele", "arayuz.md"), ("KAPADOKYA GEZİSİ ne zaman", "gezi.md")] {
            let found = rag_context(&rag, text, &[]);
            assert!(found.contains(path), "{text}: {found}");
        }
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn commands_and_very_short_messages_are_not_looked_up() {
        assert!(!worth_recalling("/yardim komutları") && !worth_recalling("  kısa söz  "));
        assert!(worth_recalling("notlarımı aç") && worth_recalling("API key nerede"));
    }

    #[test]
    fn follow_ups_suggest_no_skill() {
        let skills = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../data/beceriler");
        for text in FOLLOW_UPS {
            assert_eq!(suggest_matching_skill(&skills, text), None, "{text}");
        }
    }
}

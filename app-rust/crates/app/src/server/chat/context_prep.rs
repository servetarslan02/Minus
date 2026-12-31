//! Bir sohbet turunun modele gidecek mesajlarını hazırlar.
//!
//! Sistem istemi her sohbette bayt bayt aynıdır (bkz. `prefix_pin`). Sohbete özel bilgi (klasör, oturum başı hafızası)
//! ilk kullanıcı mesajına yazılır ve onunla birlikte saklanır; sonradan değişen hafıza geçmişi bozmaz.

use super::*;
use minus_agent::context::{system_prompt, wrap_user_message};
use std::sync::{
    atomic::{AtomicI64, AtomicU32, Ordering},
    OnceLock,
};

const MAX_CACHED_SESSIONS: usize = 16;
const MAX_SESSION_PREFIX_BYTES: usize = 4 * 1024 * 1024;
const RULES_MAX_CHARS: usize = 8000;
const SKILL_CATALOG_MAX_CHARS: usize = 6000;

const TOOL_GUIDE: &str = "Tool use: put independent calls in one turn so they run in parallel. Do not repeat a call whose result you already have. When the context fills up, older messages are replaced by a summary: when studying large files, write your findings (file:line) as short text between reads. For 3+ step tasks create a checklist with manage_todos(action='batch_create', tasks=[...]) and update each step's status. SESSION FOLDER: every chat works in its own folder; its path is given in <session_info>. Relative paths and shell commands without cwd already run there, and everything you create goes there (a bare file name is sorted into `belgeler\\`, `kodlar\\`, `medya\\` or `veriler\\`; the tool result shows the final path). You have access to the whole PC, but read, search or change anything outside this folder only when the user names or points to it (a path, a folder, a program, a project); then use absolute paths. The other folders next to it belong to other chats; do not look into them on your own. Rich UI capabilities: (1) Display local images (.png/.jpg/.webp), interactive 3D models (.glb/.gltf/.fbx/.obj/.stl), audio (.wav/.mp3/.ogg), video (.mp4/.webm), PDF (.pdf), and searchable tables (.csv/.json) inline via Markdown ![Title](C:\\path\\file.ext) or open them in the side browser via call_expert_tool(tool='open_browser', args={url: 'C:\\path\\file.ext'}). (2) Fenced ```mermaid, ```html, ```svg, and ```csv blocks render live inline.";
const WEB_DISABLED_NOTE: &str = "WEB_DISABLED: web/network tools (web_search, web_fetch_content, browser_control, open_browser, parallel_fetch) are turned off by the user for this message.";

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
    LIVE_SESSIONS.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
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

/// Her sohbette aynı olan sistem istemi: kurallar, AGENTS.md, beceri kataloğu ve araç kullanım bilgisi.
pub(super) async fn load_system_prompt(state: &Arc<AppState>) -> String {
    let paths = state.paths.clone();
    tokio::task::spawn_blocking(move || {
        let rules = fs::read_to_string(&paths.kurallar_md)
            .map(|r| truncate_utf8_chars(r.trim(), RULES_MAX_CHARS))
            .unwrap_or_default();
        let agents = load_instruction_files(&paths.data_dir, Some(&paths.root));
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

/// Embedding sunucusu üst üste yanıt vermezse bir süre denenmez; sohbet onu beklemez.
struct EmbedBreaker {
    failures: AtomicU32,
    closed_until_ms: AtomicI64,
}

static EMBED_BREAKER: EmbedBreaker = EmbedBreaker { failures: AtomicU32::new(0), closed_until_ms: AtomicI64::new(0) };

impl EmbedBreaker {
    const MAX_FAILURES: u32 = 3;
    const COOLDOWN_MS: i64 = 60_000;

    fn allows(&self) -> bool {
        now_ms() >= self.closed_until_ms.load(Ordering::Relaxed)
    }

    fn record(&self, ok: bool) {
        if ok {
            self.failures.store(0, Ordering::Relaxed);
        } else if self.failures.fetch_add(1, Ordering::Relaxed) + 1 >= Self::MAX_FAILURES {
            self.failures.store(0, Ordering::Relaxed);
            self.closed_until_ms.store(now_ms().saturating_add(Self::COOLDOWN_MS), Ordering::Relaxed);
        }
    }
}

fn memory_db_has_embeddings(memory_db: &Path) -> bool {
    let Ok(conn) = minus_memory::open_sqlite_ro(memory_db) else {
        return false;
    };
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM memory_items WHERE status = 'active' AND embedding IS NOT NULL LIMIT 1)",
        [],
        |r| r.get::<_, bool>(0),
    )
    .unwrap_or(false)
}

async fn embed_query(state: &Arc<AppState>, query: &str) -> Option<Vec<f32>> {
    const TIMEOUT: Duration = Duration::from_millis(1200);
    if !EMBED_BREAKER.allows() || query.trim().is_empty() {
        return None;
    }
    let memory_db = state.paths.memory_db.clone();
    if !tokio::task::spawn_blocking(move || memory_db_has_embeddings(&memory_db)).await.unwrap_or(false) {
        return None;
    }
    let request = [truncate_utf8_chars(query, 2000)];
    let vector = tokio::time::timeout(TIMEOUT, fetch_embeddings_smart(&state.http, &state.paths.data_dir, &request))
        .await
        .ok()
        .and_then(|(vectors, _)| vectors?.pop());
    EMBED_BREAKER.record(vector.is_some());
    vector
}

fn rag_context(data_dir: &Path, query: &str) -> String {
    let mut block = String::new();
    for hit in RagStore::new(data_dir).search_fast_fts(query, 2).into_iter().filter(|h| h.score >= 1.5) {
        let snippet = truncate_utf8_chars(hit.content.trim(), 400);
        block.push_str(&format!("\n- [{}] {snippet}", hit.doc_path));
    }
    if block.is_empty() { block } else { format!("[MINUS RAG — İLGİLİ BELGELER]{block}") }
}

/// Mesaja göre değişen bağlam: çağrılan beceriler, açık görev listesi ve (`recall` ise) hafıza, belge ve benzer iş kayıtları.
async fn turn_context(state: &Arc<AppState>, sid: &str, content: &str, recall: bool) -> String {
    let safe_query = minus_browser::redact_sensitive_text(content);
    let vector = if recall { embed_query(state, &safe_query).await } else { None };
    let todos_path = session_todos_path(state, Some(sid));
    let paths = state.paths.clone();
    let content = content.to_string();
    tokio::task::spawn_blocking(move || {
        let workspace = paths.root.to_string_lossy();
        let mut parts: Vec<String> = Vec::new();
        if recall {
            let (memories, hit_ids) =
                build_prompt_context_hybrid_with_hits(&paths.memory_db, &safe_query, &workspace, vector.as_deref(), false);
            parts.push(memories);
            if !hit_ids.is_empty() {
                touch_memory_access(&paths.memory_db, &hit_ids);
            }
        }
        let mentions = resolve_skill_mentions(&content, &paths.skills_dir);
        if recall && mentions.is_empty() && let Some(skill) = suggest_matching_skill(&paths.skills_dir, &content) {
            parts.push(format!("[ÖNERİLEN BECERİ: {skill} — read_skill ile aç]"));
        }
        parts.extend(mentions.into_iter().map(|(name, text)| format!("[YÜKLENEN @SKILL: {name}]\n{text}")));
        if recall {
            parts.push(rag_context(&paths.data_dir, &content));
            parts.push(minus_memory::recall_similar_episodic_run(&paths.memory_db, &workspace, &content).unwrap_or_default());
        }
        parts.push(todos::format_plan_context(&todos::load_todos(&todos_path)));
        parts.retain(|p| !p.is_empty());
        parts.join("\n\n")
    })
    .await
    .unwrap_or_else(|e| {
        eprintln!("[minus-chat] tur bağlamı hazırlanamadı: {e}");
        String::new()
    })
}

/// Sohbetin klasörü ve oturum başı hafızası. Geçmişte zaten varsa yeniden yazılmaz; sıkıştırma onu özetlediyse geri gelir.
async fn session_info(state: &Arc<AppState>, sid: &str, history: &[Value]) -> String {
    let root = &state.paths.root;
    let folder = session_sandbox_dir(root, sid).unwrap_or_else(|| root.join("calismalar").join("genel"));
    let line = format!("Session folder: `{}`", folder.display());
    let known = history_mentions(history, &line);
    let (memory_db, workspace) = (state.paths.memory_db.clone(), root.to_string_lossy().to_string());
    tokio::task::spawn_blocking(move || {
        // Klasör ilk mesajda hazır olur; yoksa model boş klasör yerine başka sohbetlerinkine bakıyor.
        if let Err(e) = fs::create_dir_all(&folder) {
            eprintln!("[minus-chat] sohbet klasörü açılamadı ({}): {e}", folder.display());
        }
        if known {
            return String::new();
        }
        format!("{line}\n{}", build_session_start_context_scoped(&memory_db, &workspace))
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
            return Backend { cloud_provider: None, use_strata: true, base: format!("http://127.0.0.1:{}", paths.strata_port), request_model: model };
        }
        let sections = parse_ini_sections(&fs::read_to_string(&paths.modeller_ini).unwrap_or_default());
        let request_model = if model != "strata" && sections.contains_key(&model) {
            model
        } else {
            sections.keys().find(|k| *k != "*" && *k != "strata").cloned().unwrap_or(model)
        };
        Backend { cloud_provider: None, use_strata: false, base: format!("http://127.0.0.1:{}", paths.llama_port), request_model }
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
        return configured;
    }
    let port = state.paths.strata_port;
    let loaded = fetch_strata_loaded_ctx(&state.http, port).await;
    let monitored = fetch_strata_monitor_json_fresh(&state.http, port, false).await.and_then(|m| m.pointer("/context/maxTokens")?.as_u64());
    [loaded, monitored].into_iter().flatten().filter(|&v| v > 0).min().unwrap_or(configured)
}

/// Sohbetin son bağlam uzunluğu ve ölçülen gerçek/tahmini belirteç oranı.
pub(super) async fn load_calibration(state: &Arc<AppState>, sid: &str) -> (u64, f64) {
    let (state, sid) = (state.clone(), sid.to_string());
    tokio::task::spawn_blocking(move || {
        let _guard = state.metrics_lock.lock().unwrap_or_else(|e| e.into_inner());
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
    let recall = should_inject_auto_context(content, !history.is_empty());
    let mut info = session_info(state, sid, &history).await;
    if !web_enabled {
        info = format!("{info}\n{WEB_DISABLED_NOTE}");
    }
    let llm_user_text = wrap_user_message(content, &info, &turn_context(state, sid, content, recall).await);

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

/// Aktif bir sohbetteki kısa/zamirli takip mesajlarında (`bu tasarımına kaç puan verirsin`,
/// `neyi aradın anlamadım`, `onu puanla dedim`) ilgisiz eski RAG belgelerinin ve hafıza
/// kayıtlarının enjekte edilmesini engeller.
pub(super) fn should_inject_auto_context(prompt: &str, has_history: bool) -> bool {
    let trimmed = prompt.trim();
    if trimmed.is_empty() || trimmed.starts_with('/') {
        return false;
    }
    let lower = trimmed.to_lowercase().replace('\u{0307}', "").replace('ı', "i");
    // Kullanıcı açıkça geçmiş hafıza/not/belge arıyorsa kısa mesajlarda bile (≥6 krk) izin ver
    const EXPLICIT_RECALL: &[&str] = &[
        "hafiza", "notlar", "notum", "belge", "eski sohbet",
        "daha önce", "daha once", "hatirliyor", "kaydettiğim",
        "kaydettigim", "rag", "api key", "anahtar",
    ];
    if trimmed.chars().count() >= 6 && EXPLICIT_RECALL.iter().any(|k| lower.contains(k)) {
        return true;
    }
    if trimmed.chars().count() < 15 {
        return false;
    }
    if !has_history {
        return true;
    }

    const GENERIC_FOLLOWUP_WORDS: &[&str] = &[
        "bir", "ve", "veya", "bu", "bunu", "buna", "bunun", "şu", "su", "şunu", "sunu",
        "onu", "ona", "onun", "için", "icin", "ile", "olan", "oldu", "olur", "olsun",
        "var", "yok", "nasıl", "nasil", "nedir", "neden", "niye", "neyi", "nereye",
        "nerede", "kim", "kimi", "kaç", "kac", "daha", "çok", "cok", "gibi", "kadar",
        "ama", "fakat", "lakin", "her", "hiç", "hic", "evet", "hayır", "hayir", "tamam",
        "sen", "ben", "biz", "siz", "senin", "benim", "bizim", "sizin", "seninle",
        "dedim", "dedin", "diyorum", "yine", "tekrar", "şimdi", "simdi", "önce", "once",
        "sonra", "değil", "degil", "biliyorsun", "dimi", "anlamadım", "anlamadim",
        "aradın", "aradin", "kafan", "gitti", "puan", "puanla", "verirsin", "ver",
        "hakkında", "hakkinda", "ilgili", "bak", "bakalım", "bakalim", "yap", "düzelt",
        "duzelt", "değiştir", "degistir", "göster", "goster", "getir", "aç", "ac",
        "kapat", "sil", "kaldır", "kaldir", "devam", "burada", "buradaki", "önceki",
        "onceki", "yukarıdaki", "yukaridaki", "diye", "sana", "bana", "zaten", "sadece",
        "lütfen", "lutfen", "işte", "iste", "hani", "falan", "filan", "edebilir",
        "misin", "musun", "ekle", "yazsana", "baksana", "the", "and",
        "for", "with", "that", "this", "from", "what", "how", "why", "who", "can",
        "not", "score", "rate",
    ];
    const GENERIC_FOLLOWUP_STEMS: &[&str] = &[
        "bunlar", "sunlar", "şunlar", "onlar", "tekrar", "yeniden", "duzelt", "düzelt",
        "degistir", "değiştir", "goster", "göster", "ozetle", "özetle", "acikla", "açıkla",
        "kontrol", "burada", "orada",
    ];

    let specific_tokens: Vec<&str> = lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| {
            w.chars().count() >= 4
                && !GENERIC_FOLLOWUP_WORDS.contains(w)
                && !GENERIC_FOLLOWUP_STEMS.iter().any(|stem| w.starts_with(stem))
        })
        .collect();

    // Kısa/orta takip mesajında en az 2 özgül içerik kelimesi yoksa aktif sohbet akışını bozma
    !(trimmed.chars().count() <= 100 && specific_tokens.len() < 2)
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn embedding_is_skipped_for_a_while_after_repeated_failures() {
        let breaker = EmbedBreaker { failures: AtomicU32::new(0), closed_until_ms: AtomicI64::new(0) };
        breaker.record(false);
        breaker.record(false);
        breaker.record(true);
        breaker.record(false);
        breaker.record(false);
        assert!(breaker.allows());
        breaker.record(false);
        assert!(!breaker.allows());
    }

    #[test]
    fn skips_auto_context_on_short_deictic_followups_in_active_chat() {
        assert!(!should_inject_auto_context("bu tasarımına kaç puan verirsin", true));
        assert!(!should_inject_auto_context("neyi aradın anlamadım", true));
        assert!(!should_inject_auto_context("onu puanla dedim senin kafan nereye gitti", true));
        assert!(!should_inject_auto_context("hayır yine kafan gitti f1 aracını diyorum puanla diye", true));
        // Türkçe çekimli takip zamirleri/fiilleri bağlam kirliliği yaratmamalı
        assert!(!should_inject_auto_context("bunları tekrardan kontrol edebilir misin", true));
        assert!(!should_inject_auto_context("onları yeniden özetle baksana", true));
    }

    #[test]
    fn allows_auto_context_on_fresh_chat_or_explicit_recall_or_domain_query() {
        assert!(should_inject_auto_context("bu tasarımına kaç puan verirsin", false));
        assert!(should_inject_auto_context("eski notlarımdaki arayüz raporunu bul", true));
        assert!(should_inject_auto_context("ESKİ SOHBET içinde ne demiştik?", true));
        assert!(should_inject_auto_context("KAYDETTİĞİM ayarları göster", true));
        assert!(should_inject_auto_context("Minus Web Arayüzü tasarım raporunu incele", true));
        // Kısa açık hatırlatma sorguları (<15 krk) artık engellenmemeli
        assert!(should_inject_auto_context("notlarımı aç", true));
        assert!(should_inject_auto_context("API key nerede", true));
        assert!(!should_inject_auto_context("/yardim", false));
        assert!(!should_inject_auto_context("kısa mesaj", false));
    }
}

use super::*;
use std::sync::{
    atomic::{AtomicI64, Ordering},
    OnceLock,
};

const MAX_CACHED_SESSIONS: usize = 16;
const MAX_SESSION_PREFIX_BYTES: usize = 4 * 1024 * 1024;
const SESSION_PREFIX_TTL_MS: i64 = 30 * 60 * 1000;
const EMBED_CIRCUIT_COOLDOWN_MS: i64 = 60 * 1000;

#[derive(Clone, PartialEq, Eq)]
pub(super) struct LivePrefixKey {
    pub(super) active_model: String,
    pub(super) workspace: String,
    pub(super) rules_hash: u64,
    pub(super) agents_hash: u64,
    pub(super) skills_hash: u64,
}

struct LivePrefixEntry {
    key: LivePrefixKey,
    messages: Vec<Value>,
    last_used_ms: i64,
}

fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

fn hash_skills_dir_meta(skills_dir: &Path) -> u64 {
    let Ok(entries) = fs::read_dir(skills_dir) else {
        return 0;
    };
    let mut items: Vec<String> = Vec::new();
    for entry in entries.flatten().take(256) {
        let name = entry.file_name().to_string_lossy().to_string();
        let mtime = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_millis())
            .unwrap_or(0);
        items.push(format!("{name}:{mtime}"));
    }
    items.sort();
    fnv1a64(items.join("|").as_bytes())
}

static SESSION_LIVE_PREFIX: OnceLock<Mutex<HashMap<String, LivePrefixEntry>>> = OnceLock::new();
static EMBED_COOLDOWN_UNTIL_MS: AtomicI64 = AtomicI64::new(0);
static EMBED_CONSECUTIVE_FAILS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
const EMBED_FAIL_THRESHOLD: u32 = 3;

fn live_prefix_map() -> &'static Mutex<HashMap<String, LivePrefixEntry>> {
    SESSION_LIVE_PREFIX.get_or_init(|| Mutex::new(HashMap::new()))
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

pub(super) fn snapshot_session_live_messages(sid: &str, key: LivePrefixKey, messages: &[Value]) {
    if sid.is_empty() || messages.is_empty() {
        return;
    }
    let now = now_ms();
    if approx_messages_bytes(messages) > MAX_SESSION_PREFIX_BYTES {
        let mut map = live_prefix_map().lock().unwrap_or_else(|e| e.into_inner());
        map.remove(sid);
        return;
    }
    let mut map = live_prefix_map().lock().unwrap_or_else(|e| e.into_inner());
    map.retain(|_, v| now.saturating_sub(v.last_used_ms) <= SESSION_PREFIX_TTL_MS);
    if map.len() >= MAX_CACHED_SESSIONS && !map.contains_key(sid)
        && let Some(lru_k) = map
            .iter()
            .min_by_key(|(_, v)| v.last_used_ms)
            .map(|(k, _)| k.clone())
        {
            map.remove(&lru_k);
        }
    map.insert(
        sid.to_string(),
        LivePrefixEntry {
            key,
            messages: messages.to_vec(),
            last_used_ms: now,
        },
    );
}

pub(crate) fn invalidate_session_prefix_cache(sid: &str) {
    if sid.is_empty() {
        return;
    }
    let mut map = live_prefix_map().lock().unwrap_or_else(|e| e.into_inner());
    map.remove(sid);
}

pub(crate) fn clear_all_session_prefix_caches() {
    let mut map = live_prefix_map().lock().unwrap_or_else(|e| e.into_inner());
    map.clear();
}

fn get_session_live_messages(sid: &str, expected_key: &LivePrefixKey) -> Option<Vec<Value>> {
    if sid.is_empty() {
        return None;
    }
    let now = now_ms();
    let mut map = live_prefix_map().lock().unwrap_or_else(|e| e.into_inner());
    let entry = map.get_mut(sid)?;
    if now.saturating_sub(entry.last_used_ms) > SESSION_PREFIX_TTL_MS || &entry.key != expected_key {
        map.remove(sid);
        return None;
    }
    entry.last_used_ms = now;
    if entry.messages.is_empty() {
        None
    } else {
        Some(entry.messages.clone())
    }
}

fn memory_db_has_embeddings(memory_db: &Path) -> bool {
    let Ok(conn) = minus_memory::open_sqlite_ro(memory_db) else {
        return false;
    };
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM memory_items WHERE status = 'active' AND embedding IS NOT NULL LIMIT 1)",
        [],
        |r| r.get::<_, i64>(0),
    )
    .unwrap_or(0)
        != 0
}

pub(super) struct PreparedChat {
    pub(super) messages: Vec<Value>,
    pub(super) llm_user_text: String,
    pub(super) est_tokens: u64,
    pub(super) use_strata: bool,
    pub(super) backend_base: String,
    pub(super) request_model: String,
    pub(super) cloud_provider: Option<minus_agent::cloud::CloudProviderConfig>,
    pub(super) prefix_key: LivePrefixKey,
}

pub(super) async fn prepare_chat_context(
    state_bg: &Arc<AppState>,
    sid_bg: &str,
    content_bg: &str,
    image_data_url_bg: &str,
    active_model: &str,
    web_enabled: bool,
) -> PreparedChat {
            let active_workspace = state_bg.paths.root.to_string_lossy().to_string();
            let (rules_txt_raw, agents_md_raw, skills_hash) = {
                let kurallar_path = state_bg.paths.kurallar_md.clone();
                let data_dir = state_bg.paths.data_dir.clone();
                let root_dir = state_bg.paths.root.clone();
                let skills_dir = state_bg.paths.skills_dir.clone();
                tokio::task::spawn_blocking(move || {
                    let rules_txt = fs::read_to_string(&kurallar_path)
                        .map(|r| truncate_utf8_chars(r.trim(), 8000))
                        .unwrap_or_default();
                    let agents_md = load_instruction_files(&data_dir, Some(&root_dir));
                    let skills_hash = hash_skills_dir_meta(&skills_dir);
                    (rules_txt, agents_md, skills_hash)
                })
                .await
                .unwrap_or_default()
            };
            let prefix_key = LivePrefixKey {
                active_model: active_model.to_string(),
                workspace: active_workspace.clone(),
                rules_hash: fnv1a64(rules_txt_raw.as_bytes()),
                agents_hash: fnv1a64(agents_md_raw.as_bytes()),
                skills_hash,
            };
            let live_cached = get_session_live_messages(sid_bg, &prefix_key);
            let has_live_cache = live_cached.is_some();
            let mut messages: Vec<Value> = live_cached.unwrap_or_default();
            let (rules_txt, agents_md, stable_start_ctx, history) = if has_live_cache {
                (String::new(), String::new(), String::new(), Vec::new())
            } else {
                let mem_db = state_bg.paths.memory_db.clone();
                let skills_dir = state_bg.paths.skills_dir.clone();
                let sess_db = state_bg.paths.session_db.clone();
                let sid_owned = sid_bg.to_string();
                let ws_owned = active_workspace.clone();
                let (start_ctx, skill_catalog, history) = tokio::task::spawn_blocking(move || {
                    let start_ctx = build_session_start_context_scoped(&mem_db, &ws_owned);
                    let skill_catalog = build_skill_catalog(&skills_dir, 6000);
                    let history = load_recent_session_messages(&sess_db, &sid_owned, 400);
                    (start_ctx, skill_catalog, history)
                })
                .await
                .unwrap_or_default();
                let stable_start_ctx = match (start_ctx.is_empty(), skill_catalog.is_empty()) {
                    (true, true) => String::new(),
                    (false, true) => start_ctx,
                    (true, false) => skill_catalog,
                    (false, false) => format!("{start_ctx}\n\n{skill_catalog}"),
                };
                (rules_txt_raw, agents_md_raw, stable_start_ctx, history)
            };
            let auto_ctx_allowed = should_inject_auto_context(content_bg, has_live_cache || !history.is_empty());
            let has_mem_emb = if auto_ctx_allowed
                && now_ms() >= EMBED_COOLDOWN_UNTIL_MS.load(Ordering::Relaxed)
            {
                let mem_db_check = state_bg.paths.memory_db.clone();
                tokio::task::spawn_blocking(move || memory_db_has_embeddings(&mem_db_check))
                    .await
                    .unwrap_or(false)
            } else {
                false
            };
            // TTFT-güvenli (1200 ms zaman aşımı + <1ms EXISTS hızlı yolu + 60 sn hata devre kesicisi)
            let q_mem_emb: Option<Vec<f32>> = if has_mem_emb {
                let safe_query = truncate_utf8_chars(&minus_browser::redact_sensitive_text(content_bg), 2000);
                if safe_query.trim().is_empty() {
                    None
                } else {
                    match tokio::time::timeout(
                        Duration::from_millis(1200),
                        fetch_embeddings_smart(&state_bg.http, &state_bg.paths.data_dir, &[safe_query]),
                    )
                    .await
                    {
                        Ok((mut vecs, _)) => {
                            let v = vecs.as_mut().and_then(|v| v.pop());
                            if v.is_none() {
                                let fails = EMBED_CONSECUTIVE_FAILS.fetch_add(1, Ordering::Relaxed) + 1;
                                if fails >= EMBED_FAIL_THRESHOLD {
                                    EMBED_COOLDOWN_UNTIL_MS.store(
                                        now_ms().saturating_add(EMBED_CIRCUIT_COOLDOWN_MS),
                                        Ordering::Relaxed,
                                    );
                                    EMBED_CONSECUTIVE_FAILS.store(0, Ordering::Relaxed);
                                }
                            } else {
                                EMBED_CONSECUTIVE_FAILS.store(0, Ordering::Relaxed);
                            }
                            v
                        }
                        Err(_) => {
                            let fails = EMBED_CONSECUTIVE_FAILS.fetch_add(1, Ordering::Relaxed) + 1;
                            if fails >= EMBED_FAIL_THRESHOLD {
                                EMBED_COOLDOWN_UNTIL_MS.store(
                                    now_ms().saturating_add(EMBED_CIRCUIT_COOLDOWN_MS),
                                    Ordering::Relaxed,
                                );
                                EMBED_CONSECUTIVE_FAILS.store(0, Ordering::Relaxed);
                            }
                            None
                        }
                    }
                }
            } else {
                None
            };
            let prompt_ctx = if auto_ctx_allowed {
                let mem_db = state_bg.paths.memory_db.clone();
                let prompt_owned = minus_browser::redact_sensitive_text(content_bg);
                let ws_owned = active_workspace.clone();
                let (ctx, hit_ids) = tokio::task::spawn_blocking(move || {
                    build_prompt_context_hybrid_with_hits(
                        &mem_db,
                        &prompt_owned,
                        &ws_owned,
                        q_mem_emb.as_deref(),
                        false,
                    )
                })
                .await
                .unwrap_or_default();
                if !hit_ids.is_empty() {
                    let mem_db_touch = state_bg.paths.memory_db.clone();
                    tokio::task::spawn_blocking(move || {
                        touch_memory_access(&mem_db_touch, &hit_ids);
                    });
                }
                ctx
            } else {
                String::new()
            };
            let (skill_mentions, skill_hint_opt, rag_ctx, active_todos_ctx, episodic_ctx) = {
                let sdir = state_bg.paths.skills_dir.clone();
                let data_dir = state_bg.paths.data_dir.clone();
                let mem_db_ep = state_bg.paths.memory_db.clone();
                let ws_ep = active_workspace.clone();
                let todos_path = session_todos_path(state_bg, Some(sid_bg));
                let c_owned = content_bg.to_string();
                tokio::task::spawn_blocking(move || {
                    let mentions = resolve_skill_mentions(&c_owned, &sdir);
                    let hint = if auto_ctx_allowed && mentions.is_empty() {
                        suggest_matching_skill(&sdir, &c_owned)
                    } else {
                        None
                    };
                    let rag_ctx = if auto_ctx_allowed {
                        let rag = RagStore::new(&data_dir);
                        let hits: Vec<_> = rag
                            .search_fast_fts(&c_owned, 2)
                            .into_iter()
                            .filter(|h| h.score >= 1.5)
                            .collect();
                        if hits.is_empty() {
                            String::new()
                        } else {
                            let mut block = String::from("[MINUS RAG — İLGİLİ BELGELER]");
                            for h in hits {
                                let snippet = truncate_utf8_chars(h.content.trim(), 400);
                                let line = format!("\n- [{}] {snippet}", h.doc_path);
                                if block.chars().count() + line.chars().count() > 900 {
                                    break;
                                }
                                block.push_str(&line);
                            }
                            block
                        }
                    } else {
                        String::new()
                    };
                    let episodic_ctx = if auto_ctx_allowed {
                        minus_memory::recall_similar_episodic_run(&mem_db_ep, &ws_ep, &c_owned)
                            .unwrap_or_default()
                    } else {
                        String::new()
                    };
                    let items = todos::load_todos(&todos_path);
                    let active_todos_ctx = todos::format_plan_context(&items);
                    (mentions, hint, rag_ctx, active_todos_ctx, episodic_ctx)
                })
                .await
                .unwrap_or_default()
            };
            let skill_ctx = if skill_mentions.is_empty() {
                String::new()
            } else {
                skill_mentions
                    .iter()
                    .map(|(n, c)| format!("[YÜKLENEN @SKILL: {n}]\n{c}"))
                    .collect::<Vec<_>>()
                    .join("\n\n")
            };
            let skill_hint = skill_hint_opt
                .map(|s| format!("[ÖNERİLEN BECERİ: {s} — read_skill ile aç]"))
                .unwrap_or_default();
            let dynamic_snippets = [skill_ctx, skill_hint, rag_ctx, episodic_ctx, active_todos_ctx]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join("\n\n");
            // Çalışmalar klasör ağacını süreç başına 1 kez otomatik hazırla
            static WORKSPACE_DIRS_READY: std::sync::OnceLock<()> = std::sync::OnceLock::new();
            let calismalar_root = state_bg.paths.root.join("calismalar");
            WORKSPACE_DIRS_READY.get_or_init(|| {
                let _ = fs::create_dir_all(calismalar_root.join("sohbetler"));
            });
            let session_sandbox = session_sandbox_dir(&state_bg.paths.root, sid_bg)
                .unwrap_or_else(|| calismalar_root.join("genel"));
            // Sohbetin klasörü ilk mesajda hazır olur; yoksa model boş klasör yerine başka sohbetlerinkine bakıyor.
            let _ = fs::create_dir_all(&session_sandbox);
            let session_sandbox_str = session_sandbox.display().to_string();
            let tool_inst = if has_live_cache {
                String::new()
            } else {
                let web_note = if web_enabled {
                    ""
                } else {
                    " WEB_DISABLED: Web/network tools (web_search, web_fetch_content, browser_control, open_browser, parallel_fetch) are disabled by the user for this turn."
                };
                let minus_root = state_bg.paths.root.display();
                let place_rule = format!("SESSION FOLDER: this chat works in its own folder `{session_sandbox_str}`. Relative paths and shell commands without cwd already run there, and everything you create goes there (a bare file name is sorted into `belgeler\\`, `kodlar\\`, `medya\\` or `veriler\\`; the tool result shows the final path). You have access to the whole PC, but read, search or change anything outside this folder only when the user names or points to it (a path, a folder, a program, a project); then use absolute paths. The other folders next to it belong to other chats; do not look into them on your own. Minus itself, the app you run in, lives in `{minus_root}`.");
                format!("Tool use: put independent calls in one turn so they run in parallel. Do not repeat a call whose result you already have. Old tool results are dropped from context as it fills: when studying large files, write your findings (file:line) as short text between reads. For 3+ step tasks create a checklist with manage_todos(action='batch_create', tasks=[...]) and update each step's status. {place_rule} Rich UI capabilities: (1) Display local images (.png/.jpg/.webp), interactive 3D models (.glb/.gltf/.fbx/.obj/.stl), audio (.wav/.mp3/.ogg), video (.mp4/.webm), PDF (.pdf), and searchable tables (.csv/.json) inline via Markdown ![Title](C:\\path\\file.ext) or open them in the side browser via call_expert_tool(tool='open_browser', args={{url: 'C:\\path\\file.ext'}}). (2) Fenced ```mermaid, ```html, ```svg, and ```csv blocks render live inline.{web_note}")
            };
            // Prefix-Stable Prompt Caching: canlı oturumda önceki byte-identical prefix korunur; aksi halde sabit önek + DB geçmişi yüklenir.
            let prompt_bundle = PrefixStablePrompt::build(
                &rules_txt,
                &agents_md,
                &stable_start_ctx,
                &tool_inst,
                &prompt_ctx,
                &dynamic_snippets,
            );
            if !has_live_cache {
                if !prompt_bundle.system_prefix.is_empty() {
                    messages.push(json!({ "role": "system", "content": prompt_bundle.system_prefix }));
                }
                for hm in history {
                    messages.push(hm);
                }
            }
            let wrapped_user = prompt_bundle.wrap_user_message(content_bg);
            if !image_data_url_bg.is_empty() {
                super::append_user_multimodal_merged(&mut messages, &wrapped_user, image_data_url_bg);
            } else {
                super::append_user_message_merged(&mut messages, &wrapped_user);
            }

            let est_tokens = estimate_messages_tokens(&messages) as u64;
            let data_dir_b = state_bg.paths.data_dir.clone();
            let modeller_ini_b = state_bg.paths.modeller_ini.clone();
            let lp = state_bg.paths.llama_port;
            let sp = state_bg.paths.strata_port;
            let active_model_b = active_model.to_string();
            let (cloud_provider, use_strata, backend_base, request_model) = tokio::task::spawn_blocking(move || {
                let cloud_provider = minus_agent::cloud::get_active_cloud_provider(&data_dir_b);
                let prefer_strata = active_model_b.starts_with("strata-")
                    || active_model_b.eq_ignore_ascii_case("strata")
                    || !port_open(lp);
                let use_strata = cloud_provider.is_none() && prefer_strata && port_open(sp);
                let backend_base = if let Some(ref cp) = cloud_provider {
                    cp.resolved_base_url()
                } else if use_strata {
                    format!("http://127.0.0.1:{sp}")
                } else {
                    format!("http://127.0.0.1:{lp}")
                };
                let request_model = if let Some(ref cp) = cloud_provider {
                    cp.resolved_model()
                } else if use_strata {
                    active_model_b
                } else {
                    let ini_raw = fs::read_to_string(&modeller_ini_b).unwrap_or_default();
                    let sections = parse_ini_sections(&ini_raw);
                    if sections.contains_key(&active_model_b) && active_model_b != "strata" {
                        active_model_b
                    } else {
                        sections
                            .keys()
                            .find(|k| *k != "*" && *k != "strata")
                            .cloned()
                            .unwrap_or(active_model_b)
                    }
                };
                (cloud_provider, use_strata, backend_base, request_model)
            })
            .await
            .unwrap_or_else(|_| {
                (
                    None,
                    false,
                    state_bg.paths.llama_base(),
                    active_model.to_string(),
                )
            });
    PreparedChat {
        messages,
        llm_user_text: wrapped_user,
        est_tokens,
        use_strata,
        backend_base,
        request_model,
        cloud_provider,
        prefix_key,
    }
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
    use super::should_inject_auto_context;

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
        assert!(should_inject_auto_context("Jarvis Web Arayüzü tasarım raporunu incele", true));
        // Kısa açık hatırlatma sorguları (<15 krk) artık engellenmemeli
        assert!(should_inject_auto_context("notlarımı aç", true));
        assert!(should_inject_auto_context("API key nerede", true));
        assert!(!should_inject_auto_context("/yardim", false));
        assert!(!should_inject_auto_context("kısa mesaj", false));
    }
}

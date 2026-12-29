use super::*;
use std::sync::OnceLock;

const MAX_CACHED_SESSIONS: usize = 16;

static SESSION_LIVE_PREFIX: OnceLock<Mutex<HashMap<String, Vec<Value>>>> = OnceLock::new();

fn live_prefix_map() -> &'static Mutex<HashMap<String, Vec<Value>>> {
    SESSION_LIVE_PREFIX.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(super) fn snapshot_session_live_messages(sid: &str, messages: &[Value]) {
    if sid.is_empty() || messages.is_empty() {
        return;
    }
    let mut map = live_prefix_map().lock().unwrap_or_else(|e| e.into_inner());
    if map.len() >= MAX_CACHED_SESSIONS && !map.contains_key(sid) {
        if let Some(first_k) = map.keys().next().cloned() {
            map.remove(&first_k);
        }
    }
    map.insert(sid.to_string(), messages.to_vec());
}

pub(crate) fn invalidate_session_prefix_cache(sid: &str) {
    if sid.is_empty() {
        return;
    }
    let mut map = live_prefix_map().lock().unwrap_or_else(|e| e.into_inner());
    map.remove(sid);
}

fn get_session_live_messages(sid: &str) -> Option<Vec<Value>> {
    if sid.is_empty() {
        return None;
    }
    let map = live_prefix_map().lock().unwrap_or_else(|e| e.into_inner());
    map.get(sid).cloned().filter(|v| !v.is_empty())
}

pub(super) struct PreparedChat {
    pub(super) messages: Vec<Value>,
    pub(super) llm_user_text: String,
    pub(super) est_tokens: u64,
    pub(super) use_strata: bool,
    pub(super) backend_base: String,
    pub(super) request_model: String,
    pub(super) cloud_provider: Option<minus_agent::cloud::CloudProviderConfig>,
}

pub(super) async fn prepare_chat_context(
    state_bg: &Arc<AppState>,
    sid_bg: &str,
    content_bg: &str,
    image_data_url_bg: &str,
    active_model: &str,
) -> PreparedChat {
            let live_cached = get_session_live_messages(sid_bg);
            let has_live_cache = live_cached.is_some();
            let mut messages: Vec<Value> = live_cached.unwrap_or_default();
            let (rules_txt, agents_md, stable_start_ctx, history) = if has_live_cache {
                (String::new(), String::new(), String::new(), Vec::new())
            } else {
                let rules_txt = fs::read_to_string(&state_bg.paths.kurallar_md)
                    .map(|r| truncate_utf8_chars(r.trim(), 8000))
                    .unwrap_or_default();
                let agents_md = load_instruction_files(&state_bg.paths.data_dir, Some(&state_bg.paths.root));
                let start_ctx = build_session_start_context(&state_bg.paths.memory_db);
                let skill_catalog = build_skill_catalog(&state_bg.paths.skills_dir, 1200);
                let stable_start_ctx = match (start_ctx.is_empty(), skill_catalog.is_empty()) {
                    (true, true) => String::new(),
                    (false, true) => start_ctx,
                    (true, false) => skill_catalog,
                    (false, false) => format!("{start_ctx}\n\n{skill_catalog}"),
                };
                let history = load_recent_session_messages(&state_bg.paths.session_db, &sid_bg, 400);
                (rules_txt, agents_md, stable_start_ctx, history)
            };
            let auto_ctx_allowed = should_inject_auto_context(&content_bg, has_live_cache || !history.is_empty());
            // TTFT-güvenli (1200 ms zaman aşımı — Gemini/Cloudflare bulut embedding API için yeterli), PII-redaksiyonlu ve 2000 karakter tavanlı hibrit vektör hafıza + 2-hop graf bağlamı
            let q_mem_emb: Option<Vec<f32>> = if auto_ctx_allowed {
                let safe_query = truncate_utf8_chars(&minus_browser::redact_sensitive_text(content_bg), 2000);
                if safe_query.trim().is_empty() {
                    None
                } else {
                    tokio::time::timeout(
                        Duration::from_millis(1200),
                        fetch_embeddings_smart(&state_bg.http, &state_bg.paths.data_dir, &[safe_query]),
                    )
                    .await
                    .ok()
                    .and_then(|(mut vecs, _)| vecs.as_mut().and_then(|v| v.pop()))
                }
            } else {
                None
            };
            let prompt_ctx = if auto_ctx_allowed {
                build_prompt_context_hybrid(
                    &state_bg.paths.memory_db,
                    &content_bg,
                    q_mem_emb.as_deref(),
                )
            } else {
                String::new()
            };
            let skill_mentions = resolve_skill_mentions(&content_bg, &state_bg.paths.skills_dir);
            let skill_ctx = if skill_mentions.is_empty() {
                String::new()
            } else {
                skill_mentions
                    .iter()
                    .map(|(n, c)| format!("[YÜKLENEN @SKILL: {n}]\n{c}"))
                    .collect::<Vec<_>>()
                    .join("\n\n")
            };
            let skill_hint = if skill_mentions.is_empty() {
                suggest_matching_skill(&state_bg.paths.skills_dir, &content_bg)
                    .map(|s| format!("[ÖNERİLEN BECERİ: {s} — beceri_oku ile aç]"))
                    .unwrap_or_default()
            } else {
                String::new()
            };
            let rag_ctx = if auto_ctx_allowed {
                let rag = RagStore::new(&state_bg.paths.data_dir);
                let hits: Vec<_> = rag
                    .search_fast_fts(&content_bg, 2)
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
            let active_todos_ctx = {
                let todos_path = session_todos_path(state_bg, Some(sid_bg));
                let items = todos::load_todos(&todos_path);
                let has_open = items
                    .iter()
                    .any(|it| it.get("durum").and_then(|v| v.as_str()).unwrap_or("") != "bitti");
                if !items.is_empty() && has_open {
                    let lines: Vec<String> = items
                        .iter()
                        .take(20)
                        .map(|it| {
                            format!(
                                "- [{}] ({}) {}",
                                it.get("id").and_then(|v| v.as_str()).unwrap_or("?"),
                                it.get("durum").and_then(|v| v.as_str()).unwrap_or("bekliyor"),
                                it.get("aciklama").and_then(|v| v.as_str()).unwrap_or("")
                            )
                        })
                        .collect();
                    format!(
                        "[AKTİF AJAN PLANI]\n{}\nKURAL: Bir adımı tamamladığında hemen `manage_todos(action='update', id='...', status='done')` ile işaretle ve sıradaki adımı `in_progress` yap. Plan tamamen bittiyse veya geçersizse `manage_todos(action='clear')` çağır.",
                        lines.join("\n")
                    )
                } else {
                    String::new()
                }
            };
            let dynamic_snippets = [skill_ctx, skill_hint, rag_ctx, active_todos_ctx]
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
            let session_sandbox_str = session_sandbox.display().to_string();
            let tool_inst = if has_live_cache {
                String::new()
            } else {
                format!("Core tools: powershell, run_background_job, view_background_job, list_background_jobs, stop_background_job, read_file, edit_file, write_file, search_files, list_directory, web_search, web_fetch_content, browser_control, desktop_control, rag_search, memory_search, memory_add, find_tool, read_skill, manage_todos. Expert tools (invoke via call_expert_tool to keep schema fixed and preserve KV-cache): analyze_project, ast_search, create_skill, call_sculta, unity_tools, call_unity, list_mcp, call_mcp, memory_update, memory_graph_add, memory_graph_query, memory_status, notes_list, note_read, note_write, note_search, list_sessions, read_session, session_search, directory_tree, rag_ingest, spawn_subagent, open_browser, load_tool, search_skills. For 3+ step tasks, first create a checklist with manage_todos(action='batch_create', tasks=[...]) and update progress with manage_todos(action='update', id, status='in_progress'|'done'). Use run_background_job / view_background_job / list_background_jobs / stop_background_job for long-running commands and servers. PowerShell commands exceeding 60s are auto-promoted to a background job (job_id) with automatic recall; do not poll view_background_job in a loop. Always use desktop_control (Terminator MCP) for Windows desktop/app automation. Use edit_file when modifying existing files (UI shows inline diff cards) and search_files or ast_search for code search. SESSION SANDBOX RULE: Your session workspace is `{session_sandbox_str}`. Unless the user specifies another path, save all newly created files organized under `{session_sandbox_str}` (`belgeler\\`, `kodlar\\`, `medya\\`, `veriler\\` — `write_file` creates parent folders automatically). Rich UI capabilities: (1) Display local images (.png/.jpg/.webp), interactive 3D models (.glb/.gltf/.fbx/.obj/.stl), audio (.wav/.mp3/.ogg), video (.mp4/.webm), PDF (.pdf), and searchable tables (.csv/.json) inline via Markdown ![Title](C:\\path\\file.ext) or open them in the side browser via call_expert_tool(tool='open_browser', args={{url: 'C:\\path\\file.ext'}}). (2) Fenced ```mermaid, ```html, ```svg, and ```csv blocks render live inline.")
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
            let wrapped_user = prompt_bundle.wrap_user_message(&content_bg);
            if !image_data_url_bg.is_empty() {
                let mut parts: Vec<Value> = Vec::new();
                if !wrapped_user.is_empty() {
                    parts.push(json!({ "type": "text", "text": wrapped_user }));
                }
                parts.push(json!({ "type": "image_url", "image_url": { "url": image_data_url_bg } }));
                messages.push(json!({ "role": "user", "content": parts }));
            } else {
                messages.push(json!({ "role": "user", "content": wrapped_user }));
            }

            let est_tokens = estimate_messages_tokens(&messages) as u64;
            let cloud_provider = minus_agent::cloud::get_active_cloud_provider(&state_bg.paths.data_dir);
            let prefer_strata = active_model.starts_with("strata-")
                || active_model.eq_ignore_ascii_case("strata")
                || !port_open(state_bg.paths.llama_port);
            let use_strata = cloud_provider.is_none() && prefer_strata && port_open(state_bg.paths.strata_port);
            let backend_base = if let Some(ref cp) = cloud_provider {
                cp.resolved_base_url()
            } else if use_strata {
                state_bg.paths.strata_base()
            } else {
                state_bg.paths.llama_base()
            };
            let request_model = if let Some(ref cp) = cloud_provider {
                cp.resolved_model()
            } else if use_strata {
                active_model.to_string()
            } else {
                let ini_raw = fs::read_to_string(&state_bg.paths.modeller_ini).unwrap_or_default();
                let sections = parse_ini_sections(&ini_raw);
                if sections.contains_key(active_model) && active_model != "strata" {
                    active_model.to_string()
                } else {
                    sections
                        .keys()
                        .find(|k| *k != "*" && *k != "strata")
                        .cloned()
                        .unwrap_or_else(|| active_model.to_string())
                }
            };
    PreparedChat {
        messages,
        llm_user_text: wrapped_user,
        est_tokens,
        use_strata,
        backend_base,
        request_model,
        cloud_provider,
    }
}

/// Aktif bir sohbetteki kısa/zamirli takip mesajlarında (`bu tasarımına kaç puan verirsin`,
/// `neyi aradın anlamadım`, `onu puanla dedim`) ilgisiz eski RAG belgelerinin ve hafıza
/// kayıtlarının enjekte edilmesini engeller.
pub(super) fn should_inject_auto_context(prompt: &str, has_history: bool) -> bool {
    let trimmed = prompt.trim();
    if trimmed.is_empty() || trimmed.starts_with('/') || trimmed.chars().count() < 15 {
        return false;
    }
    if !has_history {
        return true;
    }
    let lower = trimmed.to_lowercase().replace('\u{0307}', "").replace('ı', "i");
    // Kullanıcı açıkça geçmiş hafıza/not/belge arıyorsa izin ver (Türkçe İ/ı duyarsız)
    const EXPLICIT_RECALL: &[&str] = &[
        "hafiza", "notlar", "notum", "belge", "eski sohbet",
        "daha önce", "daha once", "hatirliyor", "kaydettiğim",
        "kaydettigim", "rag",
    ];
    if EXPLICIT_RECALL.iter().any(|k| lower.contains(k)) {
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
        "lütfen", "lutfen", "işte", "iste", "hani", "falan", "filan", "the", "and",
        "for", "with", "that", "this", "from", "what", "how", "why", "who", "can",
        "not", "score", "rate",
    ];

    let specific_tokens: Vec<&str> = lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 4 && !GENERIC_FOLLOWUP_WORDS.contains(w))
        .collect();

    // Kısa/orta takip mesajında en az 2 özgül içerik kelimesi yoksa aktif sohbet akışını bozma
    if trimmed.chars().count() <= 100 && specific_tokens.len() < 2 {
        return false;
    }
    true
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
    }

    #[test]
    fn allows_auto_context_on_fresh_chat_or_explicit_recall_or_domain_query() {
        assert!(should_inject_auto_context("bu tasarımına kaç puan verirsin", false));
        assert!(should_inject_auto_context("eski notlarımdaki arayüz raporunu bul", true));
        assert!(should_inject_auto_context("ESKİ SOHBET içinde ne demiştik?", true));
        assert!(should_inject_auto_context("KAYDETTİĞİM ayarları göster", true));
        assert!(should_inject_auto_context("Jarvis Web Arayüzü tasarım raporunu incele", true));
        assert!(!should_inject_auto_context("/yardim", false));
        assert!(!should_inject_auto_context("kısa mesaj", false));
    }
}

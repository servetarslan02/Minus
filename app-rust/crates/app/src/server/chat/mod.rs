use super::*;

pub(super) mod compaction;
pub(super) mod context_prep;
mod display_check;
mod open_files;
mod project_rules;
pub(super) mod prefix_pin;
mod code_read;
mod command_read;
mod review_guard;
mod review_level;
pub(super) mod self_review;
mod stream_round;
mod subagent;
pub(super) mod tool_runner;

pub(crate) use context_prep::active_model_and_context;
pub(super) use context_prep::{clear_all_session_prefix_caches, invalidate_session_prefix_cache};
use compaction::CompactionInput;
use context_prep::{load_calibration, prepare_chat_context, resolve_ctx_size, snapshot_session_live_messages};
use stream_round::{RoundRequest, TurnProgress, run_stream_round};
use tool_runner::run_round_tools;

const MAX_STREAM_JOB_EVENT_BYTES: usize = 16 * 1024 * 1024;
const MAX_USER_IMAGE_BYTES: usize = 8 * 1024 * 1024;

static STREAM_EVENT_BYTES: std::sync::OnceLock<Mutex<HashMap<usize, usize>>> =
    std::sync::OnceLock::new();
static SESSION_TURN_EPOCH: std::sync::OnceLock<Mutex<HashMap<String, u64>>> =
    std::sync::OnceLock::new();
static LOCAL_BACKEND_TURN_LOCKS:
    std::sync::OnceLock<Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>> =
    std::sync::OnceLock::new();

fn stream_event_bytes_map() -> &'static Mutex<HashMap<usize, usize>> {
    STREAM_EVENT_BYTES.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(super) fn local_backend_turn_lock(backend_base: &str) -> Arc<tokio::sync::Mutex<()>> {
    let key = backend_base.trim().trim_end_matches('/').to_string();
    let mut g = LOCAL_BACKEND_TURN_LOCKS
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    g.entry(key)
        .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
        .clone()
}

/// Düzey göndermeyen turların (ön okuma, sıkıştırma, zamanlanmış görev) düzeyi: ekranda modelin yanında görünen değer.
fn default_reasoning_effort(state: &AppState, model: &str) -> String {
    let ini = parse_ini_sections(&fs::read_to_string(&state.paths.modeller_ini).unwrap_or_default());
    let shown = match ini.get(model) {
        Some(section) => section.get("reasoning-effort").cloned(),
        None => minus_agent::find_strata_config_for_model(model).and_then(|c| c["effort"].as_str().map(str::to_string)),
    };
    let common = || ini.get("*")?.get("reasoning-effort").cloned();
    [shown, read_reasoning_effort_from_yaml(&state.paths.qwen_yaml, model), common()]
        .into_iter()
        .flatten()
        .map(|level| level.trim().to_ascii_lowercase())
        .map(|level| if level == "none" { "off".into() } else { level })
        .find(|level| matches!(level.as_str(), "off" | "low" | "medium" | "high" | "xhigh"))
        .unwrap_or_else(|| "high".to_string())
}

fn next_session_turn_epoch(sid: &str) -> u64 {
    let mut g = SESSION_TURN_EPOCH
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let next = g.get(sid).copied().unwrap_or(0).wrapping_add(1).max(1);
    g.insert(sid.to_string(), next);
    next
}

fn is_current_session_turn_epoch(sid: &str, epoch: u64) -> bool {
    SESSION_TURN_EPOCH
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(sid)
        .copied()
        == Some(epoch)
}

fn validate_image_data_url(raw: &str) -> Result<(), String> {
    use base64::{engine::general_purpose::STANDARD as B64_STD, Engine as _};
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    let rest = ["data:image/png;base64,", "data:image/jpeg;base64,", "data:image/webp;base64,", "data:image/gif;base64,"]
        .iter()
        .find_map(|p| trimmed.strip_prefix(p))
        .ok_or_else(|| "Geçersiz image_data_url: yalnızca data:image/(png|jpeg|webp|gif);base64, desteklenir.".to_string())?;
    let max_b64_len = (MAX_USER_IMAGE_BYTES / 3 + 1) * 4 + 4;
    if rest.len() > max_b64_len {
        return Err("Görsel boyutu 8 MB sınırını aşıyor.".to_string());
    }
    let decoded = B64_STD
        .decode(rest)
        .map_err(|_| "Geçersiz base64 görsel verisi.".to_string())?;
    if decoded.is_empty() || decoded.len() > MAX_USER_IMAGE_BYTES {
        return Err("Görsel boyutu 1..8 MB aralığında olmalıdır.".to_string());
    }
    Ok(())
}

/// Gönderilen görseli sohbetin klasörüne yazar. Veritabanına yalnızca yolu girer: görsel uygulama yeniden açılınca da
/// bulunur, sohbet kaydı şişmez ve görsel göremeyen bir modele geçince eski mesajlar hata vermez.
fn save_user_image(state: &AppState, sid: &str, data_url: &str) -> Option<PathBuf> {
    use base64::Engine as _;
    let (kind, data) = data_url.trim().strip_prefix("data:image/")?.split_once(";base64,")?;
    let bytes = base64::engine::general_purpose::STANDARD.decode(data).ok()?;
    let path = session_sandbox_dir(&state.paths.root, sid)?.join("gorseller").join(format!("{}.{}", now_ms(), if kind == "jpeg" { "jpg" } else { kind }));
    minus_core::write_atomic(&path, &bytes).map_err(|e| eprintln!("[minus-chat] görsel saklanamadı ({}): {e}", path.display())).ok()?;
    Some(path)
}

/// `pipe_job_response` indeks tabanlı okuduğu için `events` uzunluğunu değiştirmeden
/// toplam tampon boyutunu `MAX_STREAM_JOB_EVENT_BYTES` altında tutar (eski olayları boşaltır).
pub(super) fn cap_stream_events_memory_with_total(
    events: &mut [Bytes],
    total: &mut usize,
    max_bytes: usize,
) {
    if *total <= max_bytes {
        return;
    }
    let keep_tail = events.len().saturating_sub(16);
    for ev in events.iter_mut().take(keep_tail) {
        if !ev.is_empty() {
            *total = total.saturating_sub(ev.len());
            *ev = Bytes::new();
            if *total <= max_bytes {
                break;
            }
        }
    }
}

#[cfg(test)]
pub(super) fn cap_stream_events_memory(events: &mut [Bytes], max_bytes: usize) {
    let mut total: usize = events.iter().map(|e| e.len()).sum();
    cap_stream_events_memory_with_total(events, &mut total, max_bytes);
}

pub(super) fn push_sse_event(job: &Arc<StreamJob>, b: Bytes) {
    let key = Arc::as_ptr(job) as usize;
    let added = b.len();
    let mut g = job.inner.lock().unwrap_or_else(|e| e.into_inner());
    g.events.push(b);
    let mut bmap = stream_event_bytes_map().lock().unwrap_or_else(|e| e.into_inner());
    let total = bmap.entry(key).or_insert(0);
    *total = total.saturating_add(added);
    cap_stream_events_memory_with_total(&mut g.events, total, MAX_STREAM_JOB_EVENT_BYTES);
    drop(bmap);
    drop(g);
    job.notify.notify_waiters();
}
pub(super) fn is_local_model_booting(state: &Arc<AppState>) -> bool {
    if is_strata_managed_by_minus(state) {
        return true;
    }
    state
        .supervisor
        .snapshot()
        .iter()
        .any(|m| m.name == "llama-server" && m.alive)
}

pub(super) async fn api_send_message(
    State(state): State<Arc<AppState>>,
    AxumPath(sid): AxumPath<String>,
    Json(body): Json<Value>,
) -> Response {
    start_turn(&state, &sid, &body, TurnStart::ReplaceActive).await.map_or_else(|refused| refused, pipe_job_response)
}

/// Sohbette süren bir tur varken yeni turun ne yapacağı.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum TurnStart {
    /// Kullanıcının mesajı süren turu keser.
    ReplaceActive,
    /// Kendiliğinden başlayan tur (biten arka plan işi, zamanlanmış görev) kimseyi kesmez; 409 alır.
    OnlyIfIdle,
}

/// Sohbette yeni bir tur başlatır; başlatılamazsa nedeni yanıt olarak döner.
pub(super) async fn start_turn(state: &Arc<AppState>, sid: &str, body: &Value, start: TurnStart) -> Result<Arc<StreamJob>, Response> {
    let (state, sid) = (state.clone(), sid.to_string());
    let sid_t = sid.trim();
    if sid_t.is_empty()
        || sid_t.len() > 128
        || sid_t.contains("..")
        || sid_t.contains('/')
        || sid_t.contains('\\')
        || sid_t.chars().any(|c| c.is_control())
    {
        return Err((StatusCode::BAD_REQUEST, Json(json!({ "error": "Geçersiz oturum kimliği" }))).into_response());
    }
    // Sıkıştırma sürüyorsa hemen 409 dönmek yerine sıkıştırmanın bitmesini bekle (en fazla 90 sn).
    if is_session_compacting(&sid) {
        let wait_start = std::time::Instant::now();
        while is_session_compacting(&sid) && wait_start.elapsed() < Duration::from_secs(90) {
            tokio::time::sleep(Duration::from_millis(120)).await;
        }
        if is_session_compacting(&sid) {
            return Err((
                StatusCode::CONFLICT,
                Json(json!({ "error": "Oturum bağlamı şu an sıkıştırılıyor; birkaç saniye bekleyin." })),
            )
                .into_response());
        }
    }
    let content = body
        .get("content")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let image_data_url = body
        .get("image_data_url")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let web_enabled = body
        .get("web_enabled")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let (active_model, default_agent, ctx_size) = read_active_model_from_yaml(&state.paths.qwen_yaml);
    let reasoning_effort = match body
        .get("reasoning_effort")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_ascii_lowercase())
        .as_deref()
    {
        Some("off") | Some("none") => "off".to_string(),
        Some("auto") => "auto".to_string(),
        Some("low") => "low".to_string(),
        Some("medium") => "medium".to_string(),
        Some("high") => "high".to_string(),
        Some("xhigh") => "xhigh".to_string(),
        _ => default_reasoning_effort(&state, &active_model),
    };
    if content.is_empty() && image_data_url.is_empty() {
        return Err((StatusCode::BAD_REQUEST, Json(json!({ "error": "Mesaj boş" }))).into_response());
    }
    if let Err(err) = validate_image_data_url(&image_data_url) {
        return Err((StatusCode::BAD_REQUEST, Json(json!({ "error": err }))).into_response());
    }
    let cloud_active = minus_agent::cloud::get_active_cloud_provider(&state.paths.data_dir).is_some();
    let (strata_up, llama_up) = {
        let sp = state.paths.strata_port;
        let lp = state.paths.llama_port;
        tokio::task::spawn_blocking(move || (port_open(sp), port_open(lp)))
            .await
            .unwrap_or((false, false))
    };
    // Çöken motorun iki portu da kapalıdır; mesajı geri çevirmek yerine motor açılıp beklenir.
    let booting_local_model = !cloud_active && !strata_up && !llama_up && {
        let st = state.clone();
        is_local_model_booting(&state) || tokio::task::spawn_blocking(move || engine_watch::revive(&st)).await.unwrap_or(false)
    };
    if !(cloud_active || strata_up || llama_up || booting_local_model) {
        return Err((
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "error": "Çalışan model yok. Strata'yı açın ya da Modeller'den bir yerel veya bulut model başlatın." })),
        )
            .into_response());
    }

    let agent_name = body
        .get("agent")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(&default_agent)
        .to_string();
    let job = Arc::new(StreamJob {
        inner: Mutex::new(StreamJobInner {
            events: Vec::new(),
            done: false,
            cancelled: false,
            local: false,
            start_ts: now_ms(),
            user_text: content.clone(),
        }),
        notify: Notify::new(),
    });

    let prev_job: Option<Arc<StreamJob>> = {
        let mut map = state.active_streams.lock().unwrap_or_else(|e| e.into_inner());
        // TOCTOU koruması: active_streams kilidi altındayken compaction durumunu yeniden doğrula.
        if is_session_compacting(&sid) {
            return Err((
                StatusCode::CONFLICT,
                Json(json!({ "ok": false, "error": "Oturum bağlamı şu an sıkıştırılıyor; birkaç saniye bekleyin." })),
            )
                .into_response());
        }
        let prev = map.get(&sid).cloned();
        if let Some(ref p) = prev {
            let mut pg = p.inner.lock().unwrap_or_else(|e| e.into_inner());
            if !pg.done && start == TurnStart::OnlyIfIdle {
                return Err((StatusCode::CONFLICT, Json(json!({ "ok": false, "error": "Sohbette süren bir yanıt var." }))).into_response());
            }
            if !pg.done {
                pg.cancelled = true;
                p.notify.notify_waiters();
            }
        }
        map.insert(sid.clone(), job.clone());
        prev
    };

    struct ActiveStreamDropGuard {
        state: Arc<AppState>,
        sid: String,
        job: Arc<StreamJob>,
    }
    impl Drop for ActiveStreamDropGuard {
        fn drop(&mut self) {
            {
                let mut g = self.job.inner.lock().unwrap_or_else(|e| e.into_inner());
                g.done = true;
            }
            self.job.notify.notify_waiters();
            let mut map = self.state.active_streams.lock().unwrap_or_else(|e| e.into_inner());
            if map.get(&self.sid).is_some_and(|cur| Arc::ptr_eq(cur, &self.job)) {
                map.remove(&self.sid);
            }
        }
    }

    let state_bg = state.clone();
    let job_bg = job.clone();
    let sid_bg = sid.clone();
    let content_bg = content.clone();
    let image_data_url_bg = image_data_url.clone();
    let reasoning_effort_bg = reasoning_effort.clone();
    let web_enabled_bg = web_enabled;
    let turn_epoch = next_session_turn_epoch(&sid_bg);
    tokio::spawn(async move {
        let _stream_guard = ActiveStreamDropGuard {
            state: state_bg.clone(),
            sid: sid_bg.clone(),
            job: job_bg.clone(),
        };
        struct StreamBytesCleanup(usize);
        impl Drop for StreamBytesCleanup {
            fn drop(&mut self) {
                if let Ok(mut bmap) = stream_event_bytes_map().lock() {
                    bmap.remove(&self.0);
                }
            }
        }
        let _bytes_cleanup = StreamBytesCleanup(Arc::as_ptr(&job_bg) as usize);
        // Yönlendirme (steer) yarış koruması: önceki tur canlı KV prefix snapshot + DB kaydını bitirene kadar bekle.
        if let Some(prev) = prev_job {
            let _ = tokio::time::timeout(Duration::from_secs(4), async {
                loop {
                    let notified = prev.notify.notified();
                    tokio::pin!(notified);
                    notified.as_mut().enable();
                    if prev.inner.lock().unwrap_or_else(|e| e.into_inner()).done {
                        break;
                    }
                    notified.await;
                }
            })
            .await;
        }
        let _admit_guard = crate::v4::engine::global_admission().acquire_high().await;
        let push = |b: Bytes| push_sse_event(&job_bg, b);

        let turn_start = std::time::Instant::now();
        // Yerel model portu henüz açılmadıysa SSE akışı açıkken periyodik keepalive göndererek bekle (iptal edilebilir).
        if booting_local_model {
            // Model yüklenirken durdurulan ya da kapanan uygulama yazılan mesajı götürmesin.
            let (db, sid_w, text) = (state_bg.paths.session_db.clone(), sid_bg.clone(), content_bg.clone());
            let image = save_user_image(&state_bg, &sid_bg, &image_data_url_bg);
            let kept = image.clone();
            let _ = tokio::task::spawn_blocking(move || persist_turn_user_message(&db, &sid_w, &text, "", kept.as_deref())).await;
            let boot_start = std::time::Instant::now();
            let mut last_ka = std::time::Instant::now();
            push(Bytes::from_static(b": keepalive\n\n"));
            while boot_start.elapsed() < Duration::from_secs(120) {
                if job_bg.inner.lock().unwrap_or_else(|e| e.into_inner()).cancelled {
                    push(Bytes::from_static(
                        b"data: {\"type\":\"stream_stopped\",\"reason\":\"user_cancelled\"}\n\n",
                    ));
                    return;
                }
                let sp = state_bg.paths.strata_port;
                let lp = state_bg.paths.llama_port;
                let (su, lu) = tokio::task::spawn_blocking(move || (port_open(sp), port_open(lp)))
                    .await
                    .unwrap_or((false, false));
                if su || lu || !is_local_model_booting(&state_bg) {
                    break;
                }
                if last_ka.elapsed() >= Duration::from_secs(4) {
                    push(Bytes::from_static(b": keepalive\n\n"));
                    last_ka = std::time::Instant::now();
                }
                tokio::time::sleep(Duration::from_millis(300)).await;
            }
            let (db, sid_w, text) = (state_bg.paths.session_db.clone(), sid_bg.clone(), content_bg.clone());
            let _ = tokio::task::spawn_blocking(move || {
                take_back_user_message(&db, &sid_w, &text);
                image.map(fs::remove_file)
            })
            .await;
        }
        let run_request = {
            let (data_dir, sid, text) = (state_bg.paths.data_dir.clone(), sid_bg.clone(), content_bg.clone());
            tokio::task::spawn_blocking(move || {
                let previous = GenerationRunStore::new(&data_dir).load_latest_checkpoint(&sid);
                minus_agent::context::run_request(&text, previous.as_ref())
            })
            .await
            .unwrap_or_default()
        };
        let prep = prepare_chat_context(
            &state_bg,
            &sid_bg,
            &content_bg,
            &image_data_url_bg,
            &active_model,
            web_enabled_bg,
        )
        .await;
        let mut messages = prep.messages;
        let llm_user_text_bg = prep.llm_user_text;
        let est_tokens = prep.est_tokens;
        let backend = prep.backend;
        let use_strata = backend.use_strata;
        let backend_base = backend.base.clone();
        let request_model = backend.request_model.clone();
        let cloud_provider = backend.cloud_provider.clone();
        let ctx_size = resolve_ctx_size(&state_bg, &backend, ctx_size).await;
        let compaction_pct = read_compaction_threshold_from_yaml(&state_bg.paths.qwen_yaml, &active_model);
        let max_tokens_cfg = match &cloud_provider {
            Some(cloud) => Some(cloud.max_tokens).filter(|&n| n > 0),
            None => read_max_tokens_from_yaml(&state_bg.paths.qwen_yaml, &active_model),
        };
        let compaction_trigger = compaction::trigger_tokens(ctx_size, compaction_pct);
        let tools_schema = builtin_agent_tools_schema();
        let tools_tok: u64 = if tools_schema.as_array().map(|a| !a.is_empty()).unwrap_or(false) {
            estimate_tokens(&tools_schema.to_string()) as u64
        } else {
            0
        };
        let est_total_initial = est_tokens.saturating_add(tools_tok);
        let engine_label = if let Some(ref cp) = cloud_provider {
            format!("cloud-{}", cp.provider)
        } else if use_strata {
            "rust-direct-strata".to_string()
        } else {
            "rust-direct-llama".to_string()
        };
        let meta = json!({
            "type": "agent_meta",
            "engine": engine_label,
            "model": request_model,
            "estimated_tokens": est_total_initial,
            "ctx_size": ctx_size,
            "max_tokens": max_tokens_cfg,
            "tools_enabled": true,
            "web_enabled": web_enabled_bg
        });
        push(Bytes::from(format!("data: {meta}\n\n")));
        push(Bytes::from_static(
            b"data: {\"type\":\"stream_started\"}\n\n",
        ));
        // Kullanıcı mesajını tur başında SQLite'a hemen işle ki akış ortasında durdurma veya
        // uygulama kapanışında yarım kalan iş akışı kaybolmasın.
        let user_msg_persisted_in_db = {
            let db_path = state_bg.paths.session_db.clone();
            let sid_u = sid_bg.clone();
            let content_u = content_bg.clone();
            let llm_user_u = llm_user_text_bg.clone();
            let image = save_user_image(&state_bg, &sid_bg, &image_data_url_bg);
            tokio::task::spawn_blocking(move || {
                persist_turn_user_message(&db_path, &sid_u, &content_u, &llm_user_u, image.as_deref())
            })
            .await
            .unwrap_or(false)
        };

        let mut full_text = String::new();
        let mut final_round_text = String::new();
        let mut full_reasoning = String::new();
        let mut db_tool_history: Vec<Value> = Vec::new();
        let mut total_gen_tok: u64 = 0;
        let mut sent_stopped = false;
        let p_tok = est_tokens.max(1);

        let mut rep_guard = RepetitionGuard::new(3);
        let mut progress = ProgressGuard::default();
        let mut turn_telem = UsageTelemetry::default();
        let mut sentence_buf = minus_audio::SentenceStreamBuffer::default();
        let mut total_tool_calls: u32 = 0;
        let mut total_tool_healed: u32 = 0;
        let mut total_tool_errors: u32 = 0;
        let mut turn_mutated_paths: Vec<PathBuf> = Vec::new();
        let mut turn_tools_used: Vec<String> = Vec::new();
        let mut last_tool_name = String::new();
        let mut verification_retries: u32 = 0;
        let mut files_verified = true;
        let mut display_checked = false;
        // Düzelen yanıt `final_round_text` içinde bütündür; `full_text` bozuk hâlini de taşır.
        let mut display_mended = false;
        // İçeriği görünmediği için geri gönderilen yanıt ve `db_tool_history` içindeki yeri.
        let mut returned_draft: Option<(usize, display_check::Draft)> = None;
        let is_adaptive_effort = reasoning_effort_bg == "auto";
        let mut effective_effort = if is_adaptive_effort {
            let todos_p = session_todos_path(&state_bg, Some(&sid_bg));
            let open_todos = todos::load_todos(&todos_p)
                .iter()
                .filter(|it| it.get("durum").and_then(|v| v.as_str()) != Some("bitti"))
                .count();
            select_adaptive_effort(&content_bg, open_todos).to_string()
        } else {
            reasoning_effort_bg.clone()
        };
        // Yerel motorda düzey istem metninin başındadır; değişirse bütün sohbet baştan okunur. Bu yüzden "auto"
        // metindeki düzeyi sabit tutar, yalnızca düşünme sınırını değiştirir.
        let local_auto = is_adaptive_effort && cloud_provider.is_none();
        let mut sent_effort = if local_auto {
            auto_prompt_effort(context_prep::live_effort(&sid_bg).as_deref(), &default_reasoning_effort(&state_bg, &active_model)).to_string()
        } else {
            effective_effort.clone()
        };

        let run_store = GenerationRunStore::new(&state_bg.paths.data_dir);
        let run_id = format!("run_{}_{}", sid_bg, now_ms());
        let mut completed_rounds: u32 = 0;
        let mut consecutive_overflow_retries: u8 = 0;
        let mut text_loop_nudges: u8 = 0;
        let mut silence_returned = false;
        // Motor bağlamın taştığını bildirdiyse sonraki tur, doluluğa bakmadan sıkıştırmayla başlar.
        let mut force_compact: Option<&'static str> = None;
        let mut last_persisted_ctx: u64 = est_tokens;
        let (mut prev_cached_ctx, mut calibration_ratio) = load_calibration(&state_bg, &sid_bg).await;
        let mut had_stream_error = false;
        let mut last_stream_error: Option<String> = None;
        let mut last_real_prompt_tok: u64 = 0;
        let mut last_raw_est_with_tools: u64 = 0;

        // Yerel tek-slotlu motorlarda (Strata / llama.cpp) paralel oturumların birbirinin KV-cache
        // önekini her turda silip ~100k token tam prefill yaptırmasını önlemek için motor bazlı tur kilidi.
        // Bulut sağlayıcıları (cloud_provider.is_some()) ve alt-ajanlar (tool_runner) bu kilidi kullanmaz.
        let mut _local_turn_guard: Option<tokio::sync::OwnedMutexGuard<()>> = None;
        let mut cancelled_while_queued = false;
        if cloud_provider.is_none() {
            job_bg.inner.lock().unwrap_or_else(|e| e.into_inner()).local = true;
            let turn_lock = local_backend_turn_lock(&backend_base);
            match turn_lock.clone().try_lock_owned() {
                Ok(guard) => {
                    _local_turn_guard = Some(guard);
                }
                Err(_) => {
                    let lock_fut = turn_lock.lock_owned();
                    tokio::pin!(lock_fut);
                    loop {
                        if job_bg.inner.lock().unwrap_or_else(|e| e.into_inner()).cancelled {
                            let st_p = state_bg.clone();
                            let sid_p = sid_bg.clone();
                            let _ = tokio::task::spawn_blocking(move || {
                                persist_session_context_len(&st_p, &sid_p, last_persisted_ctx, None);
                            })
                            .await;
                            push(Bytes::from_static(
                                b"data: {\"type\":\"stream_stopped\",\"reason\":\"user_cancelled\"}\n\n",
                            ));
                            sent_stopped = true;
                            cancelled_while_queued = true;
                            break;
                        }
                        tokio::select! {
                            guard = &mut lock_fut => {
                                _local_turn_guard = Some(guard);
                                break;
                            }
                            _ = tokio::time::sleep(Duration::from_millis(200)) => {}
                        }
                    }
                }
            }
        }

        let max_agent_rounds = read_max_iterations_from_yaml(&state_bg.paths.qwen_yaml);
        // Doluysa araçlar kapatılır ve model bu gerekçeyle son özetini yazar.
        let mut forced_finish: Option<String> = None;
        let review_on = self_review::enabled(&state_bg.paths.data_dir);
        let mut turn_log = self_review::TurnLog::default();
        let mut review: Option<self_review::Review> = None;
        let mut review_changed: Vec<String> = Vec::new();
        let mut guard: Option<(review_guard::Guard, Option<review_guard::Watch>)> = None;
        let mut work_noted = self_review::start_note(&state_bg.paths.data_dir, &content_bg).is_some();
        // Araç çalışmış bir turda yalnızca son bölümün metni ayrıca kaydedilir; ondan önce yazılıp kullanıcının gördüğü
        // metinler araç geçmişiyle birlikte saklanır.
        let keep_text = async |history: &mut Vec<Value>, text: &str, review_note: Option<&str>| {
            if text.trim().is_empty() {
                return;
            }
            let mut item = json!({ "role": "assistant", "content": text });
            if let Some(note) = review_note {
                item["self_review"] = self_review::marker(note);
            }
            history.push(item.clone());
            push(Bytes::from_static(b"data: {\"type\":\"agent_choice\",\"content\":\"\\n\\n\"}\n\n"));
            if user_msg_persisted_in_db {
                let (db, sid, agent, model) = (state_bg.paths.session_db.clone(), sid_bg.clone(), agent_name.clone(), active_model.clone());
                let _ = tokio::task::spawn_blocking(move || append_turn_tool_items(&db, &sid, &agent, &model, &[item])).await;
            }
        };
        for round in 0usize..max_agent_rounds {
            if cancelled_while_queued {
                break;
            }
            completed_rounds = (round + 1) as u32;
            if job_bg.inner.lock().unwrap_or_else(|e| e.into_inner()).cancelled {
                let st_p = state_bg.clone();
                let sid_p = sid_bg.clone();
                let _ = tokio::task::spawn_blocking(move || {
                    persist_session_context_len(&st_p, &sid_p, last_persisted_ctx, None);
                })
                .await;
                push(Bytes::from_static(
                    b"data: {\"type\":\"stream_stopped\",\"reason\":\"user_cancelled\"}\n\n",
                ));
                sent_stopped = true;
                break;
            }
            for recall_txt in crate::server::bg_jobs::take_pending_bg_recalls(&sid_bg) {
                append_user_message_merged(&mut messages, &recall_txt);
            }
            let raw_est_tok = estimate_messages_tokens(&messages).saturating_add(tools_tok);
            let mut round_prompt_tok = ((raw_est_tok as f64) * calibration_ratio).round().max(1.0) as u64;
            // Bir önceki turda motordan gelen gerçek prompt token sayısını taban (floor) al + yeni mesaj farkını ekle;
            // böylece tahmin sapması veya araç şeması yüzünden gerçek bağlam doluluğu asla düşük hesaplanmaz.
            if last_real_prompt_tok > 0 && last_raw_est_with_tools > 0 {
                let delta_raw = raw_est_tok.saturating_sub(last_raw_est_with_tools);
                let delta_cal = ((delta_raw as f64) * calibration_ratio).round().max(0.0) as u64;
                round_prompt_tok = round_prompt_tok.max(last_real_prompt_tok.saturating_add(delta_cal));
            }
            if force_compact.is_none()
                && ctx_size > 0
                && round_prompt_tok >= compaction_trigger
                && let Some((pruned, split)) = compaction::prune(&messages, calibration_ratio, ctx_size)
            {
                let before_tok = round_prompt_tok;
                let persisted = compaction::persist(&state_bg, &sid_bg, messages[split..].to_vec(), None).await;
                messages = pruned;
                round_prompt_tok = compaction::prompt_tokens(&messages, tools_tok, calibration_ratio);
                // Ölçülen son istem uzunluğu budanmış metne ait değil.
                turn_telem.prompt_tokens = 0;
                turn_telem.completion_tokens = 0;
                last_real_prompt_tok = 0;
                last_raw_est_with_tools = 0;
                last_persisted_ctx = round_prompt_tok;
                progress.reset_seen();
                rep_guard.reset_calls();
                minus_agent::context::record_compaction_metric("auto", "prune", before_tok.saturating_sub(round_prompt_tok));
                let event = json!({ "type": "context_pruned", "before_tokens": before_tok, "after_tokens": round_prompt_tok, "persisted": persisted });
                push(Bytes::from(format!("data: {event}\n\n")));
            }
            let compact_reason = force_compact.take().or((ctx_size > 0 && round_prompt_tok >= compaction_trigger).then_some("auto"));
            if let Some(reason) = compact_reason {
                let forced = reason != "auto";
                let window = if ctx_size > 0 { ctx_size } else { round_prompt_tok.max(8192) };
                let before_tok = round_prompt_tok;
                let (mut source, mut persisted) = (None, false);
                if let Some(split) = compaction::auto_split(&messages, calibration_ratio, window) {
                    let event = json!({ "type": "context_compacting", "before_tokens": before_tok });
                    push(Bytes::from(format!("data: {event}\n\n")));
                    let input = CompactionInput {
                        state: &state_bg,
                        backend: &backend,
                        tools: &tools_schema,
                        effort: &sent_effort,
                        ctx_size: window,
                        calibration: calibration_ratio,
                        sid: &sid_bg,
                        job: Some(&*job_bg),
                    };
                    // Özet yalnızca kullanıcı durdurunca boş döner; tur, geçmişe dokunmadan döngü başında kapanır.
                    let Some(done) = input.run(&messages, split).await else { continue };
                    persisted = compaction::persist(&state_bg, &sid_bg, messages[done.split..].to_vec(), Some(done.block)).await;
                    messages = done.messages;
                    source = Some(done.source);
                    round_prompt_tok = compaction::prompt_tokens(&messages, tools_tok, calibration_ratio);
                }
                // Özet yetmediyse ya da özetlenecek eski mesaj yoksa en büyük parçalar kesilir.
                let (limit_pct, target_pct) = if forced { (70, 70) } else { (95, 80) };
                if round_prompt_tok.saturating_mul(100) >= window.saturating_mul(limit_pct) {
                    let target = ((window * target_pct / 100) as f64 / calibration_ratio) as u64;
                    if hard_clamp_context(&mut messages, target.saturating_sub(tools_tok).max(2048)) > 0 {
                        source = source.or(Some("clamp"));
                        round_prompt_tok = compaction::prompt_tokens(&messages, tools_tok, calibration_ratio);
                    }
                }
                if let Some(source) = source {
                    turn_telem.prompt_tokens = 0;
                    turn_telem.completion_tokens = 0;
                    last_real_prompt_tok = 0;
                    last_raw_est_with_tools = 0;
                    last_persisted_ctx = round_prompt_tok;
                    // Özetlenen sonuçlar artık görünmüyor; aynı dosyayı yeniden okumak tekrar sayılmaz.
                    progress.reset_seen();
                    rep_guard.reset_calls();
                    minus_agent::context::record_compaction_metric(reason, source, before_tok.saturating_sub(round_prompt_tok));
                    let event = json!({
                        "type": "context_compacted",
                        "source": source,
                        "reason": reason,
                        "before_tokens": before_tok,
                        "after_tokens": round_prompt_tok,
                        "persisted": persisted
                    });
                    push(Bytes::from(format!("data: {event}\n\n")));
                }
            }
            let round_raw_before_call = estimate_messages_tokens(&messages).saturating_add(tools_tok).max(1);
            {
                let rs = run_store.clone();
                let rid = run_id.clone();
                let sid_cp = sid_bg.clone();
                let mutated_list: Vec<String> = turn_mutated_paths
                    .iter()
                    .take(12)
                    .map(|p| p.to_string_lossy().to_string())
                    .collect();
                let cp_state = json!({
                    "model": request_model,
                    "messages": messages.len(),
                    "context_len": round_prompt_tok,
                    "request": run_request,
                    "completed_rounds": completed_rounds,
                    "last_tool": last_tool_name,
                    "mutated_paths": mutated_list
                });
                let r_u32 = round as u32;
                let _ = tokio::task::spawn_blocking(move || {
                    let _ = rs.save_checkpoint(&rid, &sid_cp, r_u32, "running", &cp_state);
                })
                .await;
            }
            let outcome = run_stream_round(
                RoundRequest {
                    state_bg: &state_bg,
                    job_bg: &job_bg,
                    backend_base: &backend_base,
                    request_model: &request_model,
                    cloud_provider: cloud_provider.as_ref(),
                    messages: &messages,
                    tools_schema: &tools_schema,
                    allow_tools: true,
                    reasoning_effort_bg: &sent_effort,
                    thinking_budget: if local_auto { auto_thinking_budget(&effective_effort) } else { None },
                    max_tokens: max_tokens_cfg,
                    round,
                    round_prompt_tok,
                    prev_cached_ctx,
                    can_retry_overflow: consecutive_overflow_retries < 2,
                },
                TurnProgress {
                    full_text: &mut full_text,
                    full_reasoning: &mut full_reasoning,
                    total_gen_tok: &mut total_gen_tok,
                    sent_stopped: &mut sent_stopped,
                    rep_guard: &mut rep_guard,
                    turn_telem: &mut turn_telem,
                    sentence_buf: &mut sentence_buf,
                    total_tool_healed: &mut total_tool_healed,
                    total_tool_errors: &mut total_tool_errors,
                },
            )
            .await;
            if let Some(loop_warn) = outcome.text_loop_warning {
                text_loop_nudges = text_loop_nudges.saturating_add(1);
                if text_loop_nudges <= 3 {
                    keep_text(&mut db_tool_history, &outcome.round_text, None).await;
                    if !outcome.round_text.trim().is_empty() {
                        messages.push(json!({ "role": "assistant", "content": outcome.round_text }));
                    }
                    append_user_message_merged(&mut messages, &format!("[TEKRAR UYARISI]: {loop_warn}"));
                    continue;
                } else {
                    let msg = json!({ "type": "error", "error": loop_warn });
                    push(Bytes::from(format!("data: {msg}\n\n")));
                    sent_stopped = true;
                    final_round_text = outcome.round_text;
                    break;
                }
            }
            text_loop_nudges = 0;
            // Model düşünürken bağlam tavanına (finish_reason == "length") çarpıp boş cevap + 0 araçla durduysa
            // sessizce kesilmek yerine otomatik sıkıştırma + yeniden deneme tetikle.
            let round_live_ctx_pre = if turn_telem.prompt_tokens > 0 {
                turn_telem.prompt_tokens.saturating_add(turn_telem.completion_tokens.max(total_gen_tok))
            } else {
                round_prompt_tok.saturating_add(total_gen_tok)
            };
            let length_truncated_empty = outcome.finish_reason.as_deref() == Some("length")
                && outcome.round_text.trim().is_empty()
                && outcome.calls_to_run.is_empty()
                && (ctx_size == 0 || round_live_ctx_pre.saturating_mul(100) >= ctx_size.saturating_mul(85));
            if (outcome.context_overflow || length_truncated_empty) && consecutive_overflow_retries < 2 {
                consecutive_overflow_retries = consecutive_overflow_retries.saturating_add(1);
                // Gerçek token yoğunluğu tahminden yüksek olduğu için kalibrasyon katsayısını güvenlik payıyla büyüt.
                calibration_ratio = (calibration_ratio * 1.25).clamp(1.15, 2.20);
                if length_truncated_empty {
                    total_gen_tok = 0;
                }
                force_compact = Some(if outcome.context_overflow { "overflow_retry" } else { "length_exhausted_retry" });
                continue;
            }
            // Başarılı round tamamlandı; sonraki araç turlarında taşma olursa kurtarma yeniden çalışabilsin.
            consecutive_overflow_retries = 0;
            // Gerçek Strata/llama prompt token sayısına göre sonraki turları kalibre et
            if turn_telem.prompt_tokens > 0 {
                last_real_prompt_tok = turn_telem.prompt_tokens;
                last_raw_est_with_tools = round_raw_before_call;
                let measured_ratio = (turn_telem.prompt_tokens as f64) / (round_raw_before_call as f64);
                if measured_ratio.is_finite() && measured_ratio > 0.2 {
                    calibration_ratio = measured_ratio.clamp(0.75, 2.20);
                }
            }
            let round_live_ctx = if turn_telem.prompt_tokens > 0 {
                turn_telem.prompt_tokens.saturating_add(turn_telem.completion_tokens.max(total_gen_tok))
            } else {
                round_prompt_tok.saturating_add(total_gen_tok)
            };
            if round_live_ctx > 0 {
                last_persisted_ctx = round_live_ctx;
                if turn_telem.prompt_tokens > 0 {
                    prev_cached_ctx = round_live_ctx;
                }
                let state_m = state_bg.clone();
                let sid_m = sid_bg.clone();
                tokio::task::spawn_blocking(move || {
                    persist_session_context_len(&state_m, &sid_m, round_live_ctx, Some(calibration_ratio));
                });
            }
            if matches!(&outcome.error, Some(stream_round::StreamError::Failed(m)) if m == stream_round::NO_VISION_ERROR)
                && tool_runner::go_on_without_images(&request_model, &mut messages)
            {
                continue;
            }
            if outcome.should_break {
                if !outcome.round_text.is_empty() {
                    final_round_text = outcome.round_text.clone();
                }
                if let Some(error) = outcome.error {
                    had_stream_error = true;
                    last_stream_error = Some(error.into_message());
                }
                break;
            }
            let mut round_text = outcome.round_text;
            let mut calls_to_run = outcome.calls_to_run;
            total_tool_calls = total_tool_calls.saturating_add(calls_to_run.len() as u32);
            if calls_to_run.is_empty() {
                let pending_recalls = crate::server::bg_jobs::take_pending_bg_recalls(&sid_bg);
                if !pending_recalls.is_empty() {
                    keep_text(&mut db_tool_history, &round_text, None).await;
                    if !round_text.trim().is_empty() {
                        messages.push(json!({ "role": "assistant", "content": round_text }));
                    }
                    for recall_txt in pending_recalls {
                        append_user_message_merged(&mut messages, &recall_txt);
                    }
                    continue;
                }
                // Yalnız düşünüp duran model kullanıcıyı yanıtsız bırakmaz: bir kez geri döner.
                let cancelled = job_bg.inner.lock().unwrap_or_else(|e| e.into_inner()).cancelled;
                if round_text.trim().is_empty() && !silence_returned && !cancelled && review.is_none() && returned_draft.is_none() && round + 1 < max_agent_rounds {
                    silence_returned = true;
                    append_user_message_merged(&mut messages, "[SİSTEM]: Son adımında ne araç çağırdın ne de yanıt yazdın. İş bitmediyse gereken aracı çağır; bittiyse sonucu kullanıcıya yaz.");
                    continue;
                }
                let mut failed_checks: Vec<String> = Vec::new();
                // Deterministic Task Verification Gate: tur boyunca yazılan/düzenlenen dosyaları doğrula
                if !turn_mutated_paths.is_empty() {
                    // Yazması başarılı olup artık yerinde olmayan dosyayı sonraki bir adım silmiş ya da taşımıştır.
                    let paths_for_verify: Vec<PathBuf> = turn_mutated_paths.iter().filter(|p| p.exists()).cloned().collect();
                    let job_verify = job_bg.clone();
                    let report = tokio::task::spawn_blocking(move || {
                        // Derleyici sürerken "durdur" basılırsa beklenmez.
                        let cancelled = || job_verify.inner.lock().unwrap_or_else(|e| e.into_inner()).cancelled;
                        minus_tools::verifier::verify_turn_artifacts(&paths_for_verify, &cancelled)
                    })
                    .await
                    .unwrap_or_else(|_| minus_tools::verifier::VerificationReport::empty());
                    files_verified = report.passed;
                    if !report.items.is_empty() {
                        let ev_v = json!({
                            "type": "verification_result",
                            "passed": report.passed,
                            "checked": report.checked,
                            "failed": report.failed,
                            "unchecked": report.unchecked,
                            "attempt": verification_retries + 1,
                            "details": report.items,
                        });
                        push(Bytes::from(format!("data: {ev_v}\n\n")));
                        if !report.passed && verification_retries < 2 {
                            verification_retries += 1;
                            if is_adaptive_effort {
                                effective_effort = escalate_effort(&effective_effort);
                                if !local_auto {
                                    sent_effort = effective_effort.clone();
                                }
                            }
                            keep_text(&mut db_tool_history, &round_text, None).await;
                            if !round_text.trim().is_empty() {
                                messages.push(json!({ "role": "assistant", "content": round_text }));
                            }
                            let feedback = report.format_failure_feedback(verification_retries, 2);
                            append_user_message_merged(&mut messages, &feedback);
                            continue;
                        }
                        failed_checks.extend(report.items.iter().filter(|i| !i.ok).map(|i| format!("{}: {}", i.path, i.message)));
                    }
                }
                // Yanıtta gösterilmek istenen dosya görünmeyecekse model bir kez uyarılır.
                let stopped = job_bg.inner.lock().unwrap_or_else(|e| e.into_inner()).cancelled;
                if !display_checked && !stopped && round + 1 < max_agent_rounds && !round_text.trim().is_empty() {
                    display_checked = true;
                    let (root, sid, text) = (state_bg.paths.root.clone(), sid_bg.clone(), round_text.clone());
                    let found = tokio::task::spawn_blocking(move || display_check::check(&root, &sid, &text)).await.ok().flatten();
                    if let Some(draft) = found {
                        let row = db_tool_history.len();
                        keep_text(&mut db_tool_history, &round_text, None).await;
                        if let Some(sentence) = sentence_buf.flush() {
                            push(Bytes::from(format!("data: {}\n\n", json!({ "type": "tts_sentence", "sentence": sentence }))));
                        }
                        messages.push(json!({ "role": "assistant", "content": round_text }));
                        append_user_message_merged(&mut messages, &draft.message);
                        returned_draft = Some((row, draft));
                        continue;
                    }
                }
                // Düzeltilen yanıt denetime bütün hâliyle girer.
                if let Some((row, draft)) = returned_draft.take_if(|_| !stopped) {
                    display_mended = true;
                    let asked = json!(draft.message);
                    let settled = draft.settle(&state_bg, &sid_bg, &mut db_tool_history, row, &round_text, true).await;
                    if let Some(ev) = settled.event {
                        push(Bytes::from(format!("data: {ev}\n\n")));
                    }
                    if let Some(head) = settled.head {
                        if let Some(at) = messages.iter().rposition(|m| m["role"] == "user" && m["content"] == asked) {
                            messages.truncate(at.saturating_sub(1));
                        }
                        round_text = [head.as_str(), round_text.trim()].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n\n");
                    }
                }
                let may_go_on = review_on && !stopped && round + 1 < max_agent_rounds;
                // Denetimden sonra "denedim" diyen ama son değişiklikten beri hiçbir şey çalıştırmamış yanıt bir kez geri döner.
                if let Some(r) = review.as_mut().filter(|r| may_go_on && !r.claim_returned && turn_log.claim_is_empty(&round_text)) {
                    r.claim_returned = true;
                    let note = self_review::EMPTY_CLAIM_NOTE;
                    keep_text(&mut db_tool_history, &round_text, Some(note)).await;
                    messages.push(json!({ "role": "assistant", "content": round_text }));
                    append_user_message_merged(&mut messages, note);
                    continue;
                }
                // Gerçek iş teslimden önce bir kez denetlenir; gerek olup olmadığına turda olanların kaydı karar verir.
                if may_go_on && review.is_none() {
                    let (log, request, answer, st, sid) = (std::mem::take(&mut turn_log), content_bg.clone(), round_text.clone(), state_bg.clone(), sid_bg.clone());
                    let planned = tokio::task::spawn_blocking(move || {
                        let plan = todos::load_todos(&session_todos_path(&st, Some(&sid)));
                        let open = plan.iter().filter(|t| t["durum"] != "bitti").filter_map(|t| t["aciklama"].as_str().map(String::from)).collect::<Vec<_>>();
                        let trials = self_review::trial_dir(&st, &sid);
                        let mut check = log.plan(&request, &answer, &open, &failed_checks, &trials);
                        let guard = check.is_some().then(|| {
                            let folder = session_workspace(&st, Some(&sid));
                            // Kendi çalışma klasörü olmayan sohbet Minus'un klasöründedir; orada sürekli yazılır, izlenmez.
                            let watch = (folder != st.paths.root).then(|| review_guard::Watch::start(&folder, &log.own_files(&folder)));
                            (review_guard::Guard::new(trials.clone(), folder), watch)
                        });
                        let trials = (!trials.exists()).then_some(trials);
                        // Kullanıcının aynı adlı bir klasörü varsa içine bir şey konmaz.
                        if let (Some((review_level::Level::Thorough, note)), Some(dir)) = (check.as_mut(), trials.as_deref()) {
                            let folder = session_workspace(&st, Some(&sid));
                            note.push_str(&self_review::prepare_trial(dir, &folder, &log.own_files(&folder)));
                        }
                        (log, check, trials, guard)
                    })
                    .await;
                    let (log, check, trials, new_guard) = planned.unwrap_or_default();
                    (turn_log, guard) = (log, new_guard);
                    if let Some((level, note)) = check {
                        review = Some(self_review::Review {
                            level,
                            answer: round_text.clone(),
                            note: note.clone(),
                            first_round: round + 1,
                            mark: turn_log.mark(),
                            last_fix_round: round + 1,
                            last_fix: turn_log.last_fix(),
                            tokens_before: total_gen_tok,
                            row: db_tool_history.len(),
                            trial_dir: trials,
                            claim_returned: false,
                            started: std::time::Instant::now(),
                        });
                        keep_text(&mut db_tool_history, &round_text, Some(&note)).await;
                        messages.push(json!({ "role": "assistant", "content": round_text }));
                        append_user_message_merged(&mut messages, &note);
                        // Düzeltmeden sonra aynı komutu yeniden çalıştırmak tekrar sayılmaz.
                        progress.reset_seen();
                        rep_guard.reset_calls();
                        if let Some(sentence) = sentence_buf.flush() {
                            push(Bytes::from(format!("data: {}\n\n", json!({ "type": "tts_sentence", "sentence": sentence }))));
                        }
                        push(Bytes::from(format!("data: {}\n\n", json!({ "type": "self_review", "phase": "started", "level": level.name() }))));
                        continue;
                    }
                }
                final_round_text = round_text.clone();
                break;
            }
            if let Some((_, last_name, _, _)) = calls_to_run.last() {
                last_tool_name = last_name.clone();
            }
            for (_, tname, _, _) in &calls_to_run {
                if !turn_tools_used.iter().any(|x| x == tname) && turn_tools_used.len() < 20 {
                    turn_tools_used.push(tname.clone());
                }
            }
            let round_call_snapshot: Vec<(String, String, Value)> = calls_to_run
                .iter()
                .map(|(cid, name, args, _)| (cid.clone(), name.clone(), args.clone()))
                .collect();
            let prev_hist_len = db_tool_history.len();
            // Denetim, kullanıcının öteki dosyalarına ve hesaplarına dokunamaz.
            for (_, tool, args, refused) in calls_to_run.iter_mut().filter(|c| c.3.is_none()) {
                *refused = tools_schedule::windows_task_refusal(tool, args, &content_bg);
            }
            if let Some((g, watch)) = guard.take() {
                let (log, st, sid, mut calls) = (std::mem::take(&mut turn_log), state_bg.clone(), sid_bg.clone(), calls_to_run.clone());
                let checked = tokio::task::spawn_blocking(move || {
                    for (_, tool, args, refused) in calls.iter_mut().filter(|c| c.3.is_none()) {
                        *refused = g.check(tool, args, self_review::write_target(&st, &sid, tool, args), &log).err();
                    }
                    (g, log, calls)
                })
                .await;
                if let Ok((g, log, calls)) = checked {
                    (guard, turn_log, calls_to_run) = (Some((g, watch)), log, calls);
                }
            }
            // Kalkan çökerse denetim kalkansız sürmez.
            if review.is_some() && guard.is_none() {
                calls_to_run.iter_mut().for_each(|c| c.3 = Some(format!("{} denetim kalkanı çalışmadı", self_review::REFUSED)));
            }
            let before_tools = if review_on {
                let (st, sid, calls) = (state_bg.clone(), sid_bg.clone(), round_call_snapshot.clone());
                tokio::task::spawn_blocking(move || self_review::look_before(&st, &sid, &calls)).await.unwrap_or_default()
            } else {
                Default::default()
            };
            let ctx_usage_pct = round_live_ctx
                .saturating_mul(100)
                .checked_div(ctx_size)
                .unwrap_or(0);
            run_round_tools(
                &state_bg,
                &job_bg,
                &sid_bg,
                &backend_base,
                &request_model,
                use_strata,
                cloud_provider.as_ref(),
                ctx_size,
                ctx_usage_pct,
                web_enabled_bg,
                calls_to_run,
                &round_text,
                &mut messages,
                &mut db_tool_history,
            )
            .await;
            if review_on {
                turn_log.record(before_tools, &round_call_snapshot, &db_tool_history[prev_hist_len..]);
            }
            if db_tool_history.len() == prev_hist_len {
                // Araç başlamadan durduruldu: bu bölümün metni başka hiçbir yerde kalmaz.
                final_round_text = round_text.clone();
            }
            let verdict = {
                let observed: Vec<ToolObservation<'_>> = db_tool_history[prev_hist_len..]
                    .iter()
                    .filter(|m| m.get("role").and_then(|v| v.as_str()) == Some("tool"))
                    .filter_map(|m| {
                        let id = m.get("tool_call_id")?.as_str()?;
                        let (_, name, args) = round_call_snapshot.iter().find(|(cid, _, _)| cid == id)?;
                        Some(ToolObservation {
                            name,
                            args,
                            result: m.get("content")?.as_str()?,
                            is_error: m.pointer("/tool_meta/is_error").and_then(|v| v.as_bool()) == Some(true),
                        })
                    })
                    .collect();
                progress.observe_round(&observed)
            };
            match verdict {
                ProgressVerdict::Continue => {}
                // Uyarı, KV-cache öneki bozulmasın diye son araç sonucunun sonuna eklenir (canlı bağlam ve kayıt aynı kalır).
                ProgressVerdict::Nudge(note) => {
                    for list in [&mut messages, &mut db_tool_history] {
                        if let Some(m) = list.iter_mut().rev().find(|m| m.get("role").and_then(|v| v.as_str()) == Some("tool"))
                            && let Some(Value::String(c)) = m.get_mut("content")
                        {
                            c.push_str("\n\n");
                            c.push_str(&note);
                        }
                    }
                }
                ProgressVerdict::Stop(reason) => forced_finish = Some(reason),
            }
            // Çalıştırılan program işe ait olmayan bir dosyayı değiştirdiyse model bunu kullanıcıya söyler.
            if let Some((_, slot)) = guard.as_mut()
                && let Some(mut watch) = slot.take()
            {
                let own = turn_log.own_files(&session_workspace(&state_bg, Some(&sid_bg)));
                let (watch, changed) = tokio::task::spawn_blocking(move || { let changed = watch.changed(&own); (watch, changed) }).await.map_or((None, Vec::new()), |(w, c)| (Some(w), c));
                *slot = watch;
                if !changed.is_empty() {
                    let note = self_review::side_effect_note(&changed);
                    for list in [&mut messages, &mut db_tool_history] {
                        if let Some(Value::String(c)) = list.iter_mut().rev().find(|m| m["role"] == "tool").and_then(|m| m.get_mut("content")) {
                            c.push_str(&note);
                        }
                    }
                    review_changed.extend(changed);
                }
            }
            // Model yeni bir projeye girdiyse oranın kuralları ve projeye ait hafıza araç sonucuna eklenir.
            let rules = {
                let (st, calls) = (state_bg.clone(), round_call_snapshot.clone());
                let said = context_prep::headings_in(&messages);
                tokio::task::spawn_blocking(move || project_rules::for_calls(&st, &calls, &|line| said.contains(line))).await.unwrap_or_default()
            };
            if !rules.is_empty() {
                for list in [&mut messages, &mut db_tool_history] {
                    if let Some(Value::String(c)) = list.iter_mut().rev().find(|m| m["role"] == "tool").and_then(|m| m.get_mut("content")) {
                        c.push_str(&format!("\n\n{rules}"));
                    }
                }
            }
            // İş, isteğin sözünden anlaşılmayan gerçek bir kod işine dönüştüyse deneme notu bir kez burada verilir.
            if review_on && !work_noted && review.is_none() && round_call_snapshot.iter().any(|(_, tool, _)| matches!(tool.as_str(), "write_file" | "edit_file")) {
                let (log, request) = (std::mem::take(&mut turn_log), content_bg.clone());
                let (log, real) = tokio::task::spawn_blocking(move || { let real = log.is_real_work(&request); (log, real) }).await.unwrap_or_default();
                turn_log = log;
                if real {
                    work_noted = true;
                    for list in [&mut messages, &mut db_tool_history] {
                        if let Some(Value::String(c)) = list.iter_mut().rev().find(|m| m["role"] == "tool").and_then(|m| m.get_mut("content")) {
                            c.push_str(&format!("\n\n{}", self_review::late_note()));
                        }
                    }
                }
            }
            // Her tamamlanan araç turunu anında SQLite'a yaz: kullanıcı durdursa veya Minus'u
            // hemen kapatsa bile o ana kadar tamamlanan adımlar sohbet geçmişinde görünür.
            if user_msg_persisted_in_db && db_tool_history.len() > prev_hist_len {
                let db_path = state_bg.paths.session_db.clone();
                let sid_t = sid_bg.clone();
                let ag_t = agent_name.clone();
                let mod_t = active_model.clone();
                let new_items = db_tool_history[prev_hist_len..].to_vec();
                let _ = tokio::task::spawn_blocking(move || {
                    append_turn_tool_items(&db_path, &sid_t, &ag_t, &mod_t, &new_items)
                })
                .await;
            }
            // Yalnızca hata vermeden tamamlanan dosya yazma/düzenleme çağrılarını doğrulama listesine ekle
            let succeeded_ids: std::collections::HashSet<&str> = db_tool_history
                .iter()
                .skip(prev_hist_len)
                .filter(|m| m.get("role").and_then(|v| v.as_str()) == Some("tool"))
                .filter(|m| m.pointer("/tool_meta/is_error").and_then(|v| v.as_bool()) != Some(true))
                .filter_map(|m| m.get("tool_call_id").and_then(|v| v.as_str()))
                .collect();
            let succeeded_vals: Vec<Value> = round_call_snapshot
                .iter()
                .filter(|(cid, _, _)| succeeded_ids.contains(cid.as_str()))
                .map(|(_, name, args)| json!({ "name": name, "arguments": args }))
                .collect();
            let turn_workspace = session_workspace(&state_bg, Some(&sid_bg));
            let round_mutated = minus_tools::verifier::extract_mutated_paths_from_tool_calls(
                &succeeded_vals,
                &turn_workspace,
            );
            let sb_dir = session_sandbox_dir(&state_bg.paths.root, &sid_bg);
            for p in round_mutated {
                if p.exists() {
                    turn_mutated_paths.push(p);
                    continue;
                }
                if let (Some(sb), Ok(rel)) = (sb_dir.as_ref(), p.strip_prefix(&turn_workspace)) {
                    let real_p = sb.join(sandbox_category_for_file(&rel.to_string_lossy())).join(rel);
                    if real_p.is_file() {
                        turn_mutated_paths.push(real_p);
                        continue;
                    }
                }
                turn_mutated_paths.push(p);
            }
            if let Some(r) = review.as_mut() {
                if turn_log.last_fix() > r.last_fix {
                    (r.last_fix, r.last_fix_round) = (turn_log.last_fix(), round + 1);
                }
                if let Some(reason) = r.limit(round) {
                    forced_finish.get_or_insert_with(|| reason.to_string());
                }
            }
            if round + 1 == max_agent_rounds {
                forced_finish.get_or_insert_with(|| format!("Maksimum araç turu sınırına ({max_agent_rounds} tur) ulaşıldı"));
            }
            if forced_finish.is_some() {
                break;
            }
        }

        if let Some(finish_reason) = forced_finish
            && !had_stream_error
            && !sent_stopped
            && !job_bg.inner.lock().unwrap_or_else(|e| e.into_inner()).cancelled
        {
            let wrap_prompt = if review.is_some() {
                self_review::closing_note(&finish_reason)
            } else {
                format!("[SİSTEM]: {finish_reason}. Yeni araç çağırmadan şu ana kadar yaptıklarını, bulgularını ve kaldıysa kalan adımları kullanıcıya net biçimde özetle.")
            };
            append_user_message_merged(&mut messages, &wrap_prompt);
            let wrap_est = compaction::prompt_tokens(&messages, tools_tok, calibration_ratio);
            let wrap_outcome = run_stream_round(
                RoundRequest {
                    state_bg: &state_bg,
                    job_bg: &job_bg,
                    backend_base: &backend_base,
                    request_model: &request_model,
                    cloud_provider: cloud_provider.as_ref(),
                    messages: &messages,
                    tools_schema: &tools_schema,
                    allow_tools: false,
                    reasoning_effort_bg: &sent_effort,
                    thinking_budget: if local_auto { auto_thinking_budget(&effective_effort) } else { None },
                    max_tokens: max_tokens_cfg,
                    round: max_agent_rounds,
                    round_prompt_tok: wrap_est,
                    prev_cached_ctx,
                    can_retry_overflow: false,
                },
                TurnProgress {
                    full_text: &mut full_text,
                    full_reasoning: &mut full_reasoning,
                    total_gen_tok: &mut total_gen_tok,
                    sent_stopped: &mut sent_stopped,
                    rep_guard: &mut rep_guard,
                    turn_telem: &mut turn_telem,
                    sentence_buf: &mut sentence_buf,
                    total_tool_healed: &mut total_tool_healed,
                    total_tool_errors: &mut total_tool_errors,
                },
            )
            .await;
            if !wrap_outcome.round_text.trim().is_empty() {
                final_round_text = wrap_outcome.round_text;
            } else if review.is_none() {
                let fallback_notice = format!(
                    "\n\n[Uyarı: Maksimum {max_agent_rounds} ajan turu sınırına ulaşıldığı için işlem bu adımda durduruldu. Devam etmek için \"devam et\" yazabilirsin.]"
                );
                full_text.push_str(&fallback_notice);
                final_round_text = fallback_notice.clone();
                let ev_t = json!({ "type": "agent_choice", "content": fallback_notice });
                push(Bytes::from(format!("data: {ev_t}\n\n")));
            }
        }

        if let Some(r) = &review {
            let (tool_calls, files_changed) = turn_log.since(r.mark);
            let (jobs, trials) = (turn_log.jobs_since(r.mark), r.trial_dir.clone());
            let _ = tokio::task::spawn_blocking(move || self_review::clean_up(&jobs, trials.as_deref())).await;
            let event = json!({
                "type": "self_review",
                "phase": "finished",
                "level": r.level.name(),
                "untested_claim": turn_log.claim_is_empty(&final_round_text),
                "side_effects": review_changed,
                "new_files": turn_log.new_files_since(r.mark),
                "completed": !had_stream_error && !final_round_text.trim().is_empty() && !job_bg.inner.lock().unwrap_or_else(|e| e.into_inner()).cancelled,
                "tool_calls": tool_calls,
                "files_changed": files_changed,
                "output_tokens": total_gen_tok.saturating_sub(r.tokens_before),
                "duration_ms": r.started.elapsed().as_millis() as u64
            });
            push(Bytes::from(format!("data: {event}\n\n")));
        }
        if let Some(rem_sentence) = sentence_buf.flush() {
            let ev_s = json!({
                "type": "tts_sentence",
                "sentence": rem_sentence
            });
            push(Bytes::from(format!("data: {ev_s}\n\n")));
        }
        let mut actual_in = if turn_telem.prompt_tokens > 0 { turn_telem.prompt_tokens } else { p_tok };
        let mut actual_out = if turn_telem.completion_tokens > 0 { turn_telem.completion_tokens } else { total_gen_tok };
        let mut actual_cached = turn_telem.cached_tokens;

        let was_cancelled = job_bg.inner.lock().unwrap_or_else(|e| e.into_inner()).cancelled;
        let mut assistant_to_save = if db_tool_history.is_empty() && !display_mended { full_text.clone() } else { std::mem::take(&mut final_round_text) };
        // Sohbete yazılan son satır: arada araç çalışmadıysa geri gönderilen yanıt da onun başındadır.
        let mut saved_text = assistant_to_save.clone();
        if let Some((row, draft)) = returned_draft {
            let finished = !was_cancelled && !had_stream_error && !sent_stopped;
            let message = draft.message.clone();
            let settled = draft.settle(&state_bg, &sid_bg, &mut db_tool_history, row, &assistant_to_save, finished).await;
            if let Some(ev) = settled.event {
                push(Bytes::from(format!("data: {ev}\n\n")));
            }
            if let Some(head) = settled.head {
                if assistant_to_save.trim().is_empty() {
                    // Karşılıksız kalan uyarı geçmişte kalmaz; geçerli olan ilk yanıttır.
                    messages.pop_if(|m| m["role"] == "user" && m["content"] == json!(message));
                }
                saved_text = [head.as_str(), assistant_to_save.trim()].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n\n");
            }
        }
        let concurrent_active = state_bg
            .active_streams
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .filter(|j| !j.inner.lock().map(|g| g.done).unwrap_or(true))
            .count();
        let (strata_read_tps, strata_write_tps) = if use_strata && !was_cancelled && concurrent_active <= 1 {
            let mut found = (0.0_f64, 0.0_f64);
            // Tek kaynak: doğrudan Strata motorunun /metrics (18500) ucundan tamamlanan son isteği (requests[0]) oku (maks ~300ms kuyruk gecikmesi).
            // Eşzamanlı başka aktif akış varsa veya token sayıları aşırı sapıyorsa başka isteğin metriğiyle ezme.
            for attempt in 0..4 {
                if attempt > 0 {
                    tokio::time::sleep(Duration::from_millis(75)).await;
                }
                if let Some(sm) = fetch_strata_metrics_json(&state_bg.http, state_bg.paths.strata_port, true).await {
                    let live_state = sm.pointer("/live/state").and_then(|v| v.as_str()).unwrap_or("");
                    if matches!(live_state, "reading" | "generating") && attempt < 3 {
                        continue;
                    }
                    if let Some(last) = sm.get("requests").and_then(|r| r.as_array()).and_then(|a| a.first()) {
                        let pt_opt = last.get("prompt_tokens").and_then(|v| v.as_u64()).filter(|&n| n > 0);
                        let ot_opt = last.get("output_tokens").and_then(|v| v.as_u64()).filter(|&n| n > 0);
                        let pt_mismatch = match (turn_telem.prompt_tokens, pt_opt) {
                            (t, Some(m)) if t > 0 => {
                                let diff = t.abs_diff(m);
                                diff > 64 && diff.saturating_mul(2) > t.max(m)
                            }
                            _ => false,
                        };
                        let ot_mismatch = match (turn_telem.completion_tokens, ot_opt) {
                            (t, Some(m)) if t > 0 => {
                                let diff = t.abs_diff(m);
                                diff > 64 && diff.saturating_mul(2) > t.max(m)
                            }
                            _ => false,
                        };
                        if pt_mismatch || ot_mismatch {
                            continue;
                        }
                        let r_tps = strata_prefill_of(last).unwrap_or(0.0);
                        let w_tps = ot_opt
                            .filter(|&n| n > 1)
                            .and_then(|_| last.get("decode_tok_s").and_then(|v| v.as_f64()))
                            .filter(|&x| x.is_finite() && x > 0.0)
                            .unwrap_or(0.0);
                        if let Some(pt) = pt_opt {
                            actual_in = pt;
                        }
                        if let Some(ot) = ot_opt {
                            actual_out = ot;
                        }
                        if let Some(re) = last.get("reused").and_then(|v| v.as_u64()) {
                            actual_cached = re.min(actual_in);
                        }
                        found = (r_tps, w_tps);
                        break;
                    }
                }
            }
            found
        } else {
            (0.0, 0.0)
        };
        drop(_local_turn_guard);
        let final_ctx_len = actual_in.saturating_add(actual_out);
        let st_end = state_bg.clone();
        let sid_end = sid_bg.clone();
        let _ = tokio::task::spawn_blocking(move || {
            persist_session_context_len(&st_end, &sid_end, final_ctx_len, None);
        })
        .await;
        if strata_write_tps > 0.0 {
            turn_telem.decode_tps = strata_write_tps;
        }

        let ev_usage = json!({
            "type": "token_usage",
            "usage": {
                "input_tokens": actual_in,
                "output_tokens": actual_out,
                "context_length": final_ctx_len,
                "context_limit": ctx_size,
                "prompt_tps": strata_read_tps,
                "decode_tps": if use_strata { strata_write_tps } else { turn_telem.decode_tps },
                "last_message": {
                    "cached_input_tokens": actual_cached
                }
            }
        });
        push(Bytes::from(format!("data: {ev_usage}\n\n")));
        let final_cp_status = if job_bg.inner.lock().map(|g| g.cancelled).unwrap_or(false) {
            "interrupted"
        } else if had_stream_error || (sent_stopped && full_text.is_empty()) {
            "error"
        } else {
            "completed"
        };
        {
            let rs = run_store.clone();
            let rid = run_id.clone();
            let sid_cp = sid_bg.clone();
            let cp_status = final_cp_status.to_string();
            let mutated_list: Vec<String> = turn_mutated_paths
                .iter()
                .take(12)
                .map(|p| p.to_string_lossy().to_string())
                .collect();
            let cp_state = json!({
                "model": request_model,
                "messages": messages.len(),
                "tool_calls": total_tool_calls,
                "request": run_request,
                "completed_rounds": completed_rounds,
                "last_tool": last_tool_name,
                "mutated_paths": mutated_list
            });
            let _ = tokio::task::spawn_blocking(move || {
                let _ = rs.save_checkpoint(&rid, &sid_cp, completed_rounds, &cp_status, &cp_state);
            })
            .await;
        }
        // (modele yeniden verilmeyecek baş kısım, denetimin izi kalsın mı)
        let mut settle: Option<(usize, bool)> = None;
        if let Some(r) = review {
            let empty = assistant_to_save.trim().is_empty();
            if empty && db_tool_history.len() == r.row + 1 {
                // Hiçbir şey yapamadan duran denetim iz bırakmaz: geçerli olan, kullanıcının gördüğü yanıttır.
                db_tool_history.pop();
                messages.pop_if(|m| m["role"] == "user" && m["content"] == json!(r.note));
                assistant_to_save = r.answer.clone();
                saved_text = r.answer;
                settle = Some((0, false));
            } else if empty {
                settle = Some((r.answer.len(), true));
                saved_text = r.answer;
            } else {
                assistant_to_save = assistant_to_save.trim_start().to_string();
                // Dosya değiştiyse modelden düzeltilmiş tam yanıt istenir; kısa bir ek verdiyse asıl yanıt yine korunur.
                let replaced = turn_log.since(r.mark).1 > 0 && assistant_to_save.len() * 2 >= r.answer.len();
                let head = if replaced { String::new() } else { format!("{}\n\n", r.answer) };
                saved_text = format!("{head}{assistant_to_save}");
                settle = Some((head.len(), true));
            }
        }
        // Yanıtsız kalan istek, sonraki mesajla birlikte yeniden yapılacak iş gibi okunmasın.
        if was_cancelled && saved_text.trim().is_empty() {
            assistant_to_save = "Yanıt kullanıcı tarafından durduruldu.".into();
            saved_text = assistant_to_save.clone();
        }
        // Episodic Memory: çok adımlı başarılı görevleri 0-LLM maliyetle kaydet; dosyası bozuk kalan iş örnek gösterilmez
        if !was_cancelled && !had_stream_error && total_tool_calls >= 2 && !turn_tools_used.is_empty() {
            let ep_db = state_bg.paths.memory_db.clone();
            let ep_ws = state_bg.paths.root.to_string_lossy().to_string();
            let ep_goal = run_request.clone();
            let ep_tools = turn_tools_used.clone();
            let ep_lessons: String = saved_text.trim().chars().take(500).collect();
            tokio::task::spawn_blocking(move || {
                let _ = minus_memory::record_episodic_run(
                    &ep_db,
                    &ep_ws,
                    &ep_goal,
                    &ep_tools,
                    if files_verified { "success" } else { "failed" },
                    &ep_lessons,
                );
            });
        }
        // Canlı KV-cache önbelleği: sonraki tur veya yönlendirme (steer) tam bu byte-identical prefix üzerinden devam etsin.
        if !assistant_to_save.is_empty() {
            let last_is_same_asst = messages
                .last()
                .map(|m| {
                    m.get("role").and_then(|v| v.as_str()) == Some("assistant")
                        && m.get("content").and_then(|v| v.as_str()) == Some(assistant_to_save.as_str())
                })
                .unwrap_or(false);
            if !last_is_same_asst {
                messages.push(json!({ "role": "assistant", "content": assistant_to_save }));
            }
        }
        let deleted_mid_stream = if was_cancelled {
            let sess_db = state_bg.paths.session_db.clone();
            let sid_chk = sid_bg.clone();
            let exists = tokio::task::spawn_blocking(move || session_exists_in_db(&sess_db, &sid_chk))
                .await
                .unwrap_or(true);
            !exists
        } else {
            false
        };
        let turn_is_current = is_current_session_turn_epoch(&sid_bg, turn_epoch) && {
            let map = state_bg.active_streams.lock().unwrap_or_else(|e| e.into_inner());
            map.get(&sid_bg).is_none_or(|cur| Arc::ptr_eq(cur, &job_bg))
        };
        let mut live_history_saved = false;
        if !deleted_mid_stream && (!assistant_to_save.is_empty() || !full_text.is_empty() || !full_reasoning.is_empty() || !db_tool_history.is_empty()) {
            let db_path = state_bg.paths.session_db.clone();
            let sid_save = sid_bg.clone();
            let agent_save = agent_name.clone();
            let model_save = active_model.clone();
            let content_save = content_bg.clone();
            let llm_user_save = llm_user_text_bg.clone();
            let tools_save = db_tool_history.clone();
            let reasoning_save = full_reasoning.clone();
            let asst_save = saved_text;
            let save_ok = tokio::task::spawn_blocking(move || {
                if user_msg_persisted_in_db {
                    let saved = finalize_turn_assistant_message(
                        &db_path,
                        &sid_save,
                        &agent_save,
                        &model_save,
                        &asst_save,
                        &reasoning_save,
                        actual_in as i64,
                        actual_out as i64,
                    );
                    if let Some((skip, keep_drafts)) = settle {
                        self_review::settle_rows(&db_path, &sid_save, skip, keep_drafts);
                    }
                    saved
                } else {
                    save_direct_turn_to_session_db_with_llm_user(
                        &db_path,
                        &sid_save,
                        &agent_save,
                        &model_save,
                        &content_save,
                        &llm_user_save,
                        &tools_save,
                        &asst_save,
                        &reasoning_save,
                        actual_in as i64,
                        actual_out as i64,
                    )
                }
            })
            .await
            .unwrap_or(false);
            if !save_ok {
                let ev = json!({ "type": "error", "error": "Yanıt sohbete kaydedilemedi; sohbeti yeniden açınca görünmez. Gerekliyse şimdi kopyala." });
                push(Bytes::from(format!("data: {ev}\n\n")));
            }
            if save_ok && !had_stream_error && turn_is_current {
                snapshot_session_live_messages(&sid_bg, &active_model, &sent_effort, &messages);
                live_history_saved = true;
            }
            if !was_cancelled {
                crate::memory::learn_from_turn(crate::memory::Memory::new(&state_bg.paths), content_bg.clone());
            }
        }
        // "Bitti" haberi kayıttan sonra gider: o anda yenilenen ya da kapanan pencere yanıtı kaybetmez.
        if !sent_stopped {
            push(Bytes::from_static(
                b"data: {\"type\":\"stream_stopped\",\"reason\":\"completed\"}\n\n",
            ));
        }
        push(Bytes::from_static(b"data: [DONE]\n\n"));
        // Yanıt başlamadan durdurulan ya da hatayla biten turun istemi yalnızca veritabanındadır.
        if turn_is_current && !live_history_saved {
            invalidate_session_prefix_cache(&sid_bg);
        }
        let stat_rec = TurnStatRecord {
            session_id: sid_bg.clone(),
            model: request_model.clone(),
            backend: if use_strata { "strata".into() } else { "llama.cpp".into() },
            prompt_tokens: if turn_telem.prompt_tokens > 0 { turn_telem.prompt_tokens } else { p_tok },
            cached_tokens: turn_telem.cached_tokens,
            completion_tokens: if turn_telem.completion_tokens > 0 { turn_telem.completion_tokens } else { total_gen_tok },
            ttft_ms: turn_telem.ttft_ms,
            decode_tps: turn_telem.decode_tps,
            cache_hit_pct: turn_telem.cache_hit_pct(),
            tool_calls: total_tool_calls,
            tool_healed: total_tool_healed,
            tool_errors: total_tool_errors,
            client: "minus-ui".into(),
        };
        crate::v4::proxy::global_api_monitor().record(minus_proxy::ApiTraceEntry {
            id: format!("chat_{}", now_ms()),
            ts_ms: now_ms(),
            protocol: "native_chat".into(),
            endpoint: format!("/api/sessions/{sid_bg}/send"),
            client: "minus-ui".into(),
            model: request_model.clone(),
            status: if had_stream_error { 502 } else { 200 },
            prompt_tokens: stat_rec.prompt_tokens,
            cached_tokens: stat_rec.cached_tokens,
            completion_tokens: stat_rec.completion_tokens,
            cache_hit_pct: stat_rec.cache_hit_pct,
            ttft_ms: stat_rec.ttft_ms,
            duration_ms: turn_start.elapsed().as_millis() as u64,
            healed_tools: total_tool_healed,
            error: if had_stream_error {
                Some(last_stream_error.unwrap_or_else(|| "stream_failed".into()))
            } else {
                None
            },
            replay_payload: None,
        });
        let stats_dir = state_bg.paths.data_dir.clone();
        let _ = tokio::task::spawn_blocking(move || {
            if let Err(e) = ProfileStatsStore::new(&stats_dir).record(&stat_rec) {
                eprintln!("[minus] ProfileStatsStore::record hatası: {e}");
            }
        })
        .await;
        {
            let mut lm = state_bg.live_metrics.lock().unwrap_or_else(|e| e.into_inner());
            lm.active = 0;
            lm.phase = "idle".to_string();
        }

        {
            let mut g = job_bg.inner.lock().unwrap_or_else(|e| e.into_inner());
            g.done = true;
        }
        job_bg.notify.notify_waiters();
        {
            let mut map = state_bg.active_streams.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(cur) = map.get(&sid_bg)
                && Arc::ptr_eq(cur, &job_bg)
            {
                map.remove(&sid_bg);
            }
        }
        // Kullanıcının durdurduğu tur kendiliğinden yeniden başlamaz; bekleyen haberler sonraki mesajla gider.
        if !job_bg.inner.lock().unwrap_or_else(|e| e.into_inner()).cancelled {
            crate::server::bg_jobs::wake_with_pending_recalls(&state_bg, &sid_bg);
        }
    });

    Ok(job)
}

/// `messages` sonundaki mesaj zaten `role: "user"` ise metni içine birleştirir (string veya multimodal dizi);
/// aksi halde yeni bir `role: "user"` mesajı ekler (ardışık `user/user` HTTP 400 hatasını önler).
fn append_user_message_merged(messages: &mut Vec<Value>, text: &str) {
    if messages
        .last()
        .and_then(|m| m.get("role"))
        .and_then(|v| v.as_str())
        == Some("user")
        && let Some(last) = messages.last_mut()
    {
        if let Some(existing) = last.get("content").and_then(|v| v.as_str()).map(|s| s.to_string()) {
            last["content"] = json!(format!("{existing}\n\n{text}"));
            return;
        }
        if let Some(arr) = last.get_mut("content").and_then(|v| v.as_array_mut()) {
            arr.push(json!({ "type": "text", "text": format!("\n\n{text}") }));
            return;
        }
    }
    messages.push(json!({ "role": "user", "content": text }));
}

fn append_user_multimodal_merged(messages: &mut Vec<Value>, text: &str, image_data_url: &str) {
    if messages
        .last()
        .and_then(|m| m.get("role"))
        .and_then(|v| v.as_str())
        == Some("user")
        && let Some(last) = messages.last_mut()
    {
        if let Some(existing) = last.get("content").and_then(|v| v.as_str()).map(|s| s.to_string()) {
            let mut parts = vec![json!({ "type": "text", "text": existing })];
            if !text.is_empty() {
                parts.push(json!({ "type": "text", "text": text }));
            }
            parts.push(json!({ "type": "image_url", "image_url": { "url": image_data_url } }));
            last["content"] = json!(parts);
            return;
        }
        if let Some(arr) = last.get_mut("content").and_then(|v| v.as_array_mut()) {
            if !text.is_empty() {
                arr.push(json!({ "type": "text", "text": text }));
            }
            arr.push(json!({ "type": "image_url", "image_url": { "url": image_data_url } }));
            return;
        }
    }
    let mut parts: Vec<Value> = Vec::new();
    if !text.is_empty() {
        parts.push(json!({ "type": "text", "text": text }));
    }
    parts.push(json!({ "type": "image_url", "image_url": { "url": image_data_url } }));
    messages.push(json!({ "role": "user", "content": parts }));
}

pub(super) fn select_adaptive_effort(prompt: &str, open_todos: usize) -> &'static str {
    let trimmed = prompt.trim();
    let chars = trimmed.chars().count();
    let low = trimmed.to_lowercase();
    const HIGH_SUBSTRINGS: &[&str] = &[
        "```",
        ".rs",
        ".py",
        ".js",
        ".jsx",
        ".ts",
        ".tsx",
        ".toml",
        ".sql",
        ".json",
        "cargo.toml",
        "düzelt",
        "duzelt",
        "hata",
        "mimari",
        "refactor",
        "yarış",
        "compaction",
        "migration",
        "denetle",
        "analiz",
        "optimize",
        "implement",
        "debug",
        "planla",
        "kapsamlı",
    ];
    const HIGH_WORDS: &[&str] = &["bug", "race", "fix", "audit", "crash", "panic"];
    let has_high_word = low
        .split(|c: char| !c.is_alphanumeric())
        .any(|w| HIGH_WORDS.contains(&w));
    if open_todos >= 2
        || chars >= 220
        || has_high_word
        || HIGH_SUBSTRINGS.iter().any(|s| low.contains(s))
    {
        return "high";
    }
    if chars < 60 && open_todos == 0 {
        return "low";
    }
    "medium"
}

/// "auto" sohbetin istem metnindeki düzey: önbellekte hangi metin varsa o, yoksa açılışta ısıtılan metin.
/// Modele düşünmemeyi ya da az düşünmeyi söyleyen düzeyler, zor bir işte sınırı açmayı boşa çıkaracağından kullanılmaz.
fn auto_prompt_effort<'a>(live: Option<&'a str>, default: &'a str) -> &'a str {
    [live.unwrap_or(""), default].into_iter().find(|e| matches!(*e, "medium" | "high" | "xhigh")).unwrap_or("medium")
}

/// "auto" düzeyinin yerel motordaki karşılığı: en çok kaç belirteç düşünülür. `None` sınırsızdır.
fn auto_thinking_budget(level: &str) -> Option<u64> {
    match level {
        "low" => Some(512),
        "medium" => Some(3000),
        _ => None,
    }
}

pub(super) fn escalate_effort(cur: &str) -> String {
    match cur.trim().to_ascii_lowercase().as_str() {
        "off" | "none" | "low" => "medium".to_string(),
        "medium" => "high".to_string(),
        "high" => "xhigh".to_string(),
        other => other.to_string(),
    }
}

#[cfg(test)]
#[path = "ayar_testleri.rs"]
mod ayar_testleri;

#[cfg(test)]
mod tests {
    #[test]
    fn validate_image_data_url_and_cap_stream_events_and_epoch_work() {
        use super::{
            cap_stream_events_memory, is_current_session_turn_epoch, next_session_turn_epoch,
            validate_image_data_url,
        };
        assert!(validate_image_data_url("").is_ok());
        assert!(validate_image_data_url("data:image/png;base64,iVBORw0KGgo=").is_ok());
        assert!(validate_image_data_url("data:image/svg+xml;base64,PHN2Zz4=").is_err());
        assert!(validate_image_data_url("data:image/png;base64,!!!notbase64!!!").is_err());
        assert!(validate_image_data_url("http://127.0.0.1/img.png").is_err());

        // Small events (< 2048 bytes) must also be evicted when total exceeds max_bytes
        let mut events: Vec<bytes::Bytes> = (0..30).map(|_| bytes::Bytes::from(vec![b'a'; 100])).collect();
        cap_stream_events_memory(&mut events, 1800);
        let total: usize = events.iter().map(|e| e.len()).sum();
        assert!(total <= 1800, "small events must be capped: total={total}");

        let e1 = next_session_turn_epoch("epoch-test-sid");
        let e2 = next_session_turn_epoch("epoch-test-sid");
        assert!(!is_current_session_turn_epoch("epoch-test-sid", e1));
        assert!(is_current_session_turn_epoch("epoch-test-sid", e2));
    }

    #[test]
    fn adaptive_effort_selects_and_escalates() {
        use super::{escalate_effort, select_adaptive_effort};
        assert_eq!(select_adaptive_effort("selam", 0), "low");
        assert_eq!(select_adaptive_effort("bugün hava nasıl?", 0), "low");
        assert_eq!(
            select_adaptive_effort(
                "Cargo.toml ve context.rs içindeki compaction yarış koşulunu düzelt",
                0
            ),
            "high"
        );
        assert_eq!(select_adaptive_effort("devam et", 3), "high");
        assert_eq!(escalate_effort("low"), "medium");
        assert_eq!(escalate_effort("medium"), "high");
        assert_eq!(escalate_effort("high"), "xhigh");
        // Kolay sorudan zor işe geçerken istem metni aynı kalır, yalnızca sınır açılır.
        use super::{auto_prompt_effort, auto_thinking_budget};
        assert_eq!(auto_prompt_effort(None, "high"), "high");
        assert_eq!(auto_prompt_effort(Some("xhigh"), "high"), "xhigh");
        assert_eq!(auto_prompt_effort(Some("low"), "off"), "medium");
        assert!(auto_thinking_budget("low") < auto_thinking_budget("medium"));
        assert_eq!(auto_thinking_budget("high"), None);
    }
}



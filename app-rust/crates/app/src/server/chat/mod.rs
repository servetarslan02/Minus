use super::*;

mod context_prep;
mod stream_round;
pub(super) mod tool_runner;

pub(super) use context_prep::{clear_all_session_prefix_caches, invalidate_session_prefix_cache};
use context_prep::{prepare_chat_context, snapshot_session_live_messages};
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

fn local_backend_turn_lock(backend_base: &str) -> Arc<tokio::sync::Mutex<()>> {
    let key = backend_base.trim().trim_end_matches('/').to_string();
    let mut g = LOCAL_BACKEND_TURN_LOCKS
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    g.entry(key)
        .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
        .clone()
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
    let sid_t = sid.trim();
    if sid_t.is_empty()
        || sid_t.len() > 128
        || sid_t.contains("..")
        || sid_t.contains('/')
        || sid_t.contains('\\')
        || sid_t.chars().any(|c| c.is_control())
    {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "Geçersiz oturum kimliği" }))).into_response();
    }
    // Sıkıştırma sürüyorsa hemen 409 dönmek yerine sıkıştırmanın bitmesini bekle (en fazla 90 sn).
    if is_session_compacting(&sid) {
        let wait_start = std::time::Instant::now();
        while is_session_compacting(&sid) && wait_start.elapsed() < Duration::from_secs(90) {
            tokio::time::sleep(Duration::from_millis(120)).await;
        }
        if is_session_compacting(&sid) {
            return (
                StatusCode::CONFLICT,
                Json(json!({ "error": "Oturum bağlamı şu an sıkıştırılıyor; birkaç saniye bekleyin." })),
            )
                .into_response();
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
        _ => read_reasoning_effort_from_yaml(&state.paths.qwen_yaml, &active_model)
            .unwrap_or_else(|| "high".to_string()),
    };
    if content.is_empty() && image_data_url.is_empty() {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "Mesaj boş" }))).into_response();
    }
    if let Err(err) = validate_image_data_url(&image_data_url) {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": err }))).into_response();
    }
    let cloud_active = minus_agent::cloud::get_active_cloud_provider(&state.paths.data_dir).is_some();
    let (strata_up, llama_up) = {
        let sp = state.paths.strata_port;
        let lp = state.paths.llama_port;
        tokio::task::spawn_blocking(move || (port_open(sp), port_open(lp)))
            .await
            .unwrap_or((false, false))
    };
    let booting_local_model = !cloud_active && !strata_up && !llama_up && is_local_model_booting(&state);
    let direct_llama = body
        .get("direct_llama")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
        || cloud_active
        || strata_up
        || llama_up
        || booting_local_model;

    let agent_api_up = if !direct_llama {
        let ap = state.paths.agent_api_port;
        tokio::task::spawn_blocking(move || port_open(ap))
            .await
            .unwrap_or(false)
    } else {
        true
    };
    if !direct_llama && !agent_api_up {
        let st = start_agent_api(&state);
        if st.get("ok").and_then(|v| v.as_bool()) != Some(true) {
            return (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(json!({ "error": st.get("error") })),
            )
                .into_response();
        }
    }
    let agent_name = body
        .get("agent")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(&default_agent)
        .to_string();

    let payload = if !image_data_url.is_empty() {
        let mut mc = Vec::new();
        if !content.is_empty() {
            mc.push(json!({ "type": "text", "text": content }));
        }
        mc.push(json!({ "type": "image_url", "image_url": { "url": image_data_url } }));
        json!({ "messages": [{ "role": "user", "multi_content": mc }] })
    } else {
        json!({ "messages": [{ "role": "user", "content": content }] })
    };

    let job = Arc::new(StreamJob {
        inner: Mutex::new(StreamJobInner {
            events: Vec::new(),
            done: false,
            cancelled: false,
            start_ts: now_ms(),
            user_text: content.clone(),
        }),
        notify: Notify::new(),
    });

    let prev_job: Option<Arc<StreamJob>> = {
        let mut map = state.active_streams.lock().unwrap_or_else(|e| e.into_inner());
        // TOCTOU koruması: active_streams kilidi altındayken compaction durumunu yeniden doğrula.
        if is_session_compacting(&sid) {
            return (
                StatusCode::CONFLICT,
                Json(json!({ "ok": false, "error": "Oturum bağlamı şu an sıkıştırılıyor; birkaç saniye bekleyin." })),
            )
                .into_response();
        }
        let prev = map.get(&sid).cloned();
        if let Some(ref p) = prev {
            let mut pg = p.inner.lock().unwrap_or_else(|e| e.into_inner());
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

        if direct_llama {
            let turn_start = std::time::Instant::now();
            // Yerel model portu henüz açılmadıysa SSE akışı açıkken periyodik keepalive göndererek bekle (iptal edilebilir).
            if booting_local_model {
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
            }
            let session_goal = {
                let db_p = state_bg.paths.session_db.clone();
                let sid_g = sid_bg.clone();
                let txt_g = content.clone();
                tokio::task::spawn_blocking(move || {
                    upsert_session_goal_for_turn(&db_p, &sid_g, &txt_g)
                })
                .await
                .ok()
                .flatten()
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
            let use_strata = prep.use_strata;
            let backend_base = prep.backend_base;
            let request_model = prep.request_model;
            let prefix_key = prep.prefix_key;
            let cloud_provider = prep.cloud_provider;
            // Canlı Strata /v1/models (`meta.n_ctx`) veya monitor context.maxTokens değeri bulut dışında statik YAML limitine tercih edilir.
            let ctx_size = if let Some(ref cp) = cloud_provider {
                cp.context_size.max(8192)
            } else if use_strata {
                let model_ctx = fetch_strata_loaded_ctx(&state_bg.http, state_bg.paths.strata_port)
                    .await
                    .unwrap_or(0);
                let mon_ctx = fetch_strata_monitor_json_fresh(&state_bg.http, state_bg.paths.strata_port, false)
                    .await
                    .and_then(|m| m.pointer("/context/maxTokens").and_then(|v| v.as_u64()))
                    .unwrap_or(0);
                let best = if mon_ctx > 0 && model_ctx > 0 {
                    mon_ctx.min(model_ctx)
                } else if mon_ctx > 0 {
                    mon_ctx
                } else {
                    model_ctx
                };
                if best > 0 { best } else { ctx_size }
            } else {
                ctx_size
            };
            let compaction_pct = read_compaction_threshold_from_yaml(&state_bg.paths.qwen_yaml, &active_model);
            let max_tokens_cfg = read_max_tokens_from_yaml(&state_bg.paths.qwen_yaml, &active_model);
            let tier1_pct = compaction_pct.saturating_sub(7).max(50);
            let tier3_pct = compaction_pct.saturating_add(3).min(98);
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
                "compaction_threshold_pct": compaction_pct,
                "needs_compaction": needs_compaction_at(est_total_initial, ctx_size, compaction_pct),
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
                tokio::task::spawn_blocking(move || {
                    persist_turn_user_message(&db_path, &sid_u, &content_u, &llm_user_u)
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

            let run_store = GenerationRunStore::new(&state_bg.paths.data_dir);
            let run_id = format!("run_{}_{}", sid_bg, now_ms());
            let mut completed_rounds: u32 = 0;
            let mut consecutive_overflow_retries: u8 = 0;
            let mut text_loop_nudges: u8 = 0;
            // (summary, db_tool_history_len_at_compact): tur sonunda yalnızca özetlenen eski aralığı silmek için.
            let mut pending_db_compaction: Option<(String, usize)> = None;
            let mut last_persisted_ctx: u64 = est_tokens;
            let (mut prev_cached_ctx, mut calibration_ratio): (u64, f64) = {
                let st_m = state_bg.clone();
                let sid_m = sid_bg.clone();
                tokio::task::spawn_blocking(move || {
                    let _g = st_m.metrics_lock.lock().unwrap_or_else(|e| e.into_inner());
                    let m = load_web_metrics(&st_m.paths.web_metrics_json);
                    let entry = m.get(&sid_m);
                    let prev_ctx = entry.and_then(|v| v.get("context_len")).and_then(|v| v.as_u64()).unwrap_or(0);
                    let cal = entry
                        .and_then(|v| v.get("calibration_ratio"))
                        .and_then(|v| v.as_f64())
                        .filter(|r| r.is_finite() && *r > 0.2)
                        .map(|r| r.clamp(0.75, 2.20))
                        .unwrap_or(1.0);
                    (prev_ctx, cal)
                })
                .await
                .unwrap_or((0, 1.0))
            };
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
                                    persist_session_context_len(&st_p, &sid_p, last_persisted_ctx);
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

            const TIER1_COOLDOWN_ROUNDS: usize = 6;
            let mut tier1_last_cleared_round: Option<usize> = None;
            let max_agent_rounds = read_max_iterations_from_yaml(&state_bg.paths.qwen_yaml);
            // Doluysa araçlar kapatılır ve model bu gerekçeyle son özetini yazar.
            let mut forced_finish: Option<String> = None;
            for round in 0usize..max_agent_rounds {
                if cancelled_while_queued {
                    break;
                }
                completed_rounds = (round + 1) as u32;
                if job_bg.inner.lock().unwrap_or_else(|e| e.into_inner()).cancelled {
                    let st_p = state_bg.clone();
                    let sid_p = sid_bg.clone();
                    let _ = tokio::task::spawn_blocking(move || {
                        persist_session_context_len(&st_p, &sid_p, last_persisted_ctx);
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
                // Kademe 1 (KV-Cache Dostu — tier1_pct..compaction_pct): Yalnızca Kademe 2 eşiğinin altındayken eski büyük araç
                // çıktılarını mezar taşına indirge; ≥ compaction_pct ise önce Kademe 2 LLM özetleyici gerçek araç çıktılarını görsün.
                // Soğuma süresi (TIER1_COOLDOWN_ROUNDS) sayesinde her araç turunda ortadaki mesajları değiştirip KV-cache önekini bozmaz.
                if ctx_size > 0
                    && round_prompt_tok.saturating_mul(100) >= ctx_size.saturating_mul(tier1_pct)
                    && round_prompt_tok.saturating_mul(100) < ctx_size.saturating_mul(compaction_pct)
                    && tier1_last_cleared_round
                        .is_none_or(|last| round.saturating_sub(last) >= TIER1_COOLDOWN_ROUNDS)
                {
                    // Kaba toplu temizlik (son 6 tur korunur) ile eşik altına inerek sonraki turlarda KV-cache önekini koru.
                    if clear_old_tool_results(&mut messages, 12, 1200) > 0 {
                        tier1_last_cleared_round = Some(round);
                        let before_t1 = round_prompt_tok;
                        last_real_prompt_tok = 0;
                        last_raw_est_with_tools = 0;
                        progress.reset_seen();
                        rep_guard.reset_calls();
                        let after_raw = estimate_messages_tokens(&messages).saturating_add(tools_tok);
                        round_prompt_tok = ((after_raw as f64) * calibration_ratio).round().max(1.0) as u64;
                        minus_agent::context::record_compaction_metric(
                            "tier1",
                            before_t1.saturating_sub(round_prompt_tok),
                        );
                    }
                }
                // Kademe 2 (≥ compaction_pct): Kalıcı otomatik LLM compaction (az mesajda %82'ye acil budama)
                if ctx_size > 0 && round_prompt_tok.saturating_mul(100) >= ctx_size.saturating_mul(compaction_pct) {
                    let before_tok = round_prompt_tok;
                    let start_idx = usize::from(
                        messages
                            .first()
                            .and_then(|m| m.get("role"))
                            .and_then(|v| v.as_str())
                            == Some("system"),
                    );
                    if let Some(split_at) = find_safe_auto_compact_split(&messages, 6) {
                        let old_slice = messages[start_idx..split_at].to_vec();
                        let cloud_key = cloud_provider.as_ref().map(|c| c.api_key.as_str());
                        let transcript_budget = recommended_compaction_transcript_chars(ctx_size);
                        let (summary, summary_src) = generate_summary_via_llm_with_budget(
                            &state_bg.http,
                            &backend_base,
                            cloud_key,
                            Some(&request_model),
                            &old_slice,
                            6000,
                            transcript_budget,
                        )
                        .await;
                        let summary = if let Some(ref g) = session_goal {
                            let lock_blk = minus_agent::context::format_goal_lock_block(g);
                            if !lock_blk.is_empty() && !summary.contains(minus_agent::context::GOAL_LOCK_HEADER) {
                                format!("{lock_blk}\n\n{summary}")
                            } else {
                                summary
                            }
                        } else {
                            summary
                        };
                        let summary_block = format!("[OTOMATIK COMPACTION OZETI]\n{summary}");
                        messages = rebuild_messages_with_compaction_summary(
                            &messages,
                            start_idx,
                            split_at,
                            &summary_block,
                        );
                        // Bellek/DB sınır kaymasını önlemek için: tur içi araç/kullanıcı geçmişi henüz DB'ye yazılmadıysa
                        // kalıcı DB sıkıştırmasını tur sonuna (`save_direct_turn_to_session_db_with_llm_user` sonrasına) ertele.
                        let persisted = if round == 0 && db_tool_history.is_empty() {
                            let st_c = state_bg.clone();
                            let sid_c = sid_bg.clone();
                            let ag_c = agent_name.clone();
                            let mod_c = active_model.clone();
                            let sum_c = summary.clone();
                            tokio::task::spawn_blocking(move || {
                                persist_compacted_summary_with_state(
                                    &st_c,
                                    &sid_c,
                                    &ag_c,
                                    &mod_c,
                                    6,
                                    &sum_c,
                                    false,
                                )
                                .map(|n| n > 0)
                                .unwrap_or(false)
                            })
                            .await
                            .unwrap_or(false)
                        } else {
                            false
                        };
                        if !persisted {
                            pending_db_compaction = Some((summary.clone(), db_tool_history.len()));
                        }
                        tier1_last_cleared_round = None;
                        turn_telem.prompt_tokens = 0;
                        last_real_prompt_tok = 0;
                        last_raw_est_with_tools = 0;
                        progress.reset_seen();
                        rep_guard.reset_calls();
                        let after_raw = estimate_messages_tokens(&messages).saturating_add(tools_tok);
                        round_prompt_tok = ((after_raw as f64) * calibration_ratio).round().max(1.0) as u64;
                        minus_agent::context::record_compaction_metric(
                            "tier2",
                            before_tok.saturating_sub(round_prompt_tok),
                        );
                        let ev_c = json!({
                            "type": "context_compacted",
                            "tier": 2,
                            "source": summary_src,
                            "before_tokens": before_tok,
                            "after_tokens": round_prompt_tok,
                            "persisted": persisted,
                            "goal_preserved": session_goal.is_some()
                        });
                        push(Bytes::from(format!("data: {ev_c}\n\n")));
                    } else {
                        let target_82 = ctx_size.saturating_mul(82) / 100;
                        let target_raw = ((target_82 as f64) / calibration_ratio.max(0.75)).round().max(0.0) as u64;
                        let target_msgs = target_raw.saturating_sub(tools_tok).max(2048);
                        if minus_agent::context::hard_clamp_context_with_goal(&mut messages, target_msgs, session_goal.as_ref()) > 0 {
                            tier1_last_cleared_round = None;
                            turn_telem.prompt_tokens = 0;
                            last_real_prompt_tok = 0;
                            last_raw_est_with_tools = 0;
                            progress.reset_seen();
                            rep_guard.reset_calls();
                            let after_raw = estimate_messages_tokens(&messages).saturating_add(tools_tok);
                            round_prompt_tok = ((after_raw as f64) * calibration_ratio).round().max(1.0) as u64;
                            let ev_c = json!({
                                "type": "context_compacted",
                                "tier": 2,
                                "before_tokens": before_tok,
                                "after_tokens": round_prompt_tok,
                                "persisted": false,
                                "goal_preserved": session_goal.is_some()
                            });
                            push(Bytes::from(format!("data: {ev_c}\n\n")));
                        }
                    }
                }
                // Kademe 3: Acil Taşma Bariyeri (bağlam hâlâ ≥ tier3_pct ise deterministik tavan → %85)
                if ctx_size > 0 && round_prompt_tok.saturating_mul(100) >= ctx_size.saturating_mul(tier3_pct) {
                    let before_tok = round_prompt_tok;
                    let target_85 = ctx_size.saturating_mul(85) / 100;
                    let target_raw = ((target_85 as f64) / calibration_ratio.max(0.75)).round().max(0.0) as u64;
                    let target_msgs = target_raw.saturating_sub(tools_tok).max(2048);
                    if minus_agent::context::hard_clamp_context_with_goal(&mut messages, target_msgs, session_goal.as_ref()) > 0 {
                        turn_telem.prompt_tokens = 0;
                        last_real_prompt_tok = 0;
                        last_raw_est_with_tools = 0;
                        progress.reset_seen();
                        rep_guard.reset_calls();
                        let after_raw = estimate_messages_tokens(&messages).saturating_add(tools_tok);
                        round_prompt_tok = ((after_raw as f64) * calibration_ratio).round().max(1.0) as u64;
                        minus_agent::context::record_compaction_metric(
                            "tier3",
                            before_tok.saturating_sub(round_prompt_tok),
                        );
                        let ev_c = json!({
                            "type": "context_compacted",
                            "tier": 3,
                            "before_tokens": before_tok,
                            "after_tokens": round_prompt_tok,
                            "persisted": false,
                            "goal_preserved": session_goal.is_some()
                        });
                        push(Bytes::from(format!("data: {ev_c}\n\n")));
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
                        "goal_summary": session_goal.as_ref().map(|g| g.goal_summary.as_str()).unwrap_or(""),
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
                        reasoning_effort_bg: &effective_effort,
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
                        if !outcome.round_text.trim().is_empty() {
                            messages.push(json!({ "role": "assistant", "content": outcome.round_text }));
                        }
                        append_user_message_merged(&mut messages, &format!("[TEKRAR UYARISI]: {loop_warn}"));
                        continue;
                    } else {
                        let msg = json!({ "type": "error", "error": loop_warn });
                        push(Bytes::from(format!("data: {msg}\n\n")));
                        sent_stopped = true;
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
                    let before_tok = round_prompt_tok.max(turn_telem.prompt_tokens);
                    let target_70 = if ctx_size > 0 {
                        let raw_70 = ((ctx_size.saturating_mul(70) / 100) as f64 / calibration_ratio.max(0.75)).round().max(0.0) as u64;
                        raw_70.saturating_sub(tools_tok)
                    } else {
                        round_raw_before_call.saturating_sub(tools_tok).saturating_mul(65) / 100
                    };
                    let start_idx = usize::from(
                        messages
                            .first()
                            .and_then(|m| m.get("role"))
                            .and_then(|v| v.as_str())
                            == Some("system"),
                    );
                    if let Some(split_at) = find_safe_auto_compact_split(&messages, 6) {
                        let old_slice = messages[start_idx..split_at].to_vec();
                        let raw_summary = build_compaction_summary(&old_slice, 4200);
                        let summary = if let Some(ref g) = session_goal {
                            let lock_blk = minus_agent::context::format_goal_lock_block(g);
                            if !lock_blk.is_empty() && !raw_summary.contains(minus_agent::context::GOAL_LOCK_HEADER) {
                                format!("{lock_blk}\n\n{raw_summary}")
                            } else {
                                raw_summary
                            }
                        } else {
                            raw_summary
                        };
                        let summary_block = format!("[OTOMATIK COMPACTION OZETI]\n{summary}");
                        messages = rebuild_messages_with_compaction_summary(
                            &messages,
                            start_idx,
                            split_at,
                            &summary_block,
                        );
                        pending_db_compaction = Some((summary, db_tool_history.len()));
                    }
                    let _ = minus_agent::context::hard_clamp_context_with_goal(
                        &mut messages,
                        target_70.max(2048),
                        session_goal.as_ref(),
                    );
                    turn_telem.prompt_tokens = 0;
                    turn_telem.completion_tokens = 0;
                    if length_truncated_empty {
                        total_gen_tok = 0;
                    }
                    last_real_prompt_tok = 0;
                    last_raw_est_with_tools = 0;
                    progress.reset_seen();
                    rep_guard.reset_calls();
                    let after_raw = estimate_messages_tokens(&messages).saturating_add(tools_tok);
                    let after_tok = ((after_raw as f64) * calibration_ratio).round().max(1.0) as u64;
                    minus_agent::context::record_compaction_metric(
                        "overflow_retry",
                        before_tok.saturating_sub(after_tok),
                    );
                    let ev_c = json!({
                        "type": "context_compacted",
                        "tier": 3,
                        "source": "local_fallback",
                        "reason": if outcome.context_overflow { "overflow_retry" } else { "length_exhausted_retry" },
                        "before_tokens": before_tok,
                        "after_tokens": after_tok,
                        "persisted": false,
                        "goal_preserved": session_goal.is_some()
                    });
                    push(Bytes::from(format!("data: {ev_c}\n\n")));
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
                        persist_session_context_len(&state_m, &sid_m, round_live_ctx);
                    });
                }
                if outcome.should_break {
                    if !outcome.round_text.is_empty() {
                        final_round_text = outcome.round_text.clone();
                    }
                    if outcome.stream_failed {
                        had_stream_error = true;
                        if let Some(err) = outcome.error_text {
                            last_stream_error = Some(err);
                        }
                    }
                    break;
                }
                let round_text = outcome.round_text;
                let calls_to_run = outcome.calls_to_run;
                total_tool_calls = total_tool_calls.saturating_add(calls_to_run.len() as u32);
                if calls_to_run.is_empty() {
                    let pending_recalls = crate::server::bg_jobs::take_pending_bg_recalls(&sid_bg);
                    if !pending_recalls.is_empty() {
                        for recall_txt in pending_recalls {
                            append_user_message_merged(&mut messages, &recall_txt);
                        }
                        continue;
                    }
                    // Deterministic Task Verification Gate: tur boyunca yazılan/düzenlenen dosyaları doğrula
                    if !turn_mutated_paths.is_empty() {
                        let paths_for_verify = turn_mutated_paths.clone();
                        let report = tokio::task::spawn_blocking(move || {
                            minus_tools::verifier::verify_turn_artifacts(&paths_for_verify)
                        })
                        .await
                        .unwrap_or_else(|_| minus_tools::verifier::VerificationReport::empty());
                        if report.checked > 0 {
                            let ev_v = json!({
                                "type": "verification_result",
                                "passed": report.passed,
                                "checked": report.checked,
                                "failed": report.failed,
                                "attempt": verification_retries + 1,
                                "details": report.items,
                            });
                            push(Bytes::from(format!("data: {ev_v}\n\n")));
                            if !report.passed && verification_retries < 2 {
                                verification_retries += 1;
                                if is_adaptive_effort {
                                    effective_effort = escalate_effort(&effective_effort);
                                }
                                if !round_text.trim().is_empty() {
                                    messages.push(json!({ "role": "assistant", "content": round_text }));
                                }
                                let feedback = report.format_failure_feedback(verification_retries, 2);
                                append_user_message_merged(&mut messages, &feedback);
                                continue;
                            }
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
                let wrap_prompt = format!(
                    "[SİSTEM]: {finish_reason}. Yeni araç çağırmadan şu ana kadar yaptıklarını, bulgularını ve kaldıysa kalan adımları kullanıcıya net biçimde özetle."
                );
                append_user_message_merged(&mut messages, &wrap_prompt);
                let empty_tools = json!([]);
                let wrap_est = estimate_messages_tokens(&messages);
                let wrap_outcome = run_stream_round(
                    RoundRequest {
                        state_bg: &state_bg,
                        job_bg: &job_bg,
                        backend_base: &backend_base,
                        request_model: &request_model,
                        cloud_provider: cloud_provider.as_ref(),
                        messages: &messages,
                        tools_schema: &empty_tools,
                        reasoning_effort_bg: &effective_effort,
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
                } else {
                    let fallback_notice = format!(
                        "\n\n[Uyarı: Maksimum {max_agent_rounds} ajan turu sınırına ulaşıldığı için işlem bu adımda durduruldu. Devam etmek için \"devam et\" yazabilirsin.]"
                    );
                    full_text.push_str(&fallback_notice);
                    final_round_text = fallback_notice.clone();
                    let ev_t = json!({ "type": "text_delta", "text": fallback_notice });
                    push(Bytes::from(format!("data: {ev_t}\n\n")));
                }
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
                    if let Some(sm) = fetch_strata_metrics_json_fresh(&state_bg.http, true).await {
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
                persist_session_context_len(&st_end, &sid_end, final_ctx_len);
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
            if !sent_stopped {
                push(Bytes::from_static(
                    b"data: {\"type\":\"stream_stopped\",\"reason\":\"completed\"}\n\n",
                ));
            }
            push(Bytes::from_static(b"data: [DONE]\n\n"));
            let final_cp_status = if job_bg.inner.lock().map(|g| g.cancelled).unwrap_or(false) {
                "interrupted"
            } else if sent_stopped && full_text.is_empty() {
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
                    "goal_summary": session_goal.as_ref().map(|g| g.goal_summary.as_str()).unwrap_or(""),
                    "completed_rounds": completed_rounds,
                    "last_tool": last_tool_name,
                    "mutated_paths": mutated_list
                });
                let _ = tokio::task::spawn_blocking(move || {
                    let _ = rs.save_checkpoint(&rid, &sid_cp, completed_rounds, &cp_status, &cp_state);
                })
                .await;
            }
            let assistant_to_save = if db_tool_history.is_empty() {
                full_text.clone()
            } else {
                final_round_text.clone()
            };
            // Episodic Memory: çok adımlı başarılı görevleri 0-LLM maliyetle kaydet
            if !was_cancelled && !had_stream_error && total_tool_calls >= 2 && !turn_tools_used.is_empty() {
                let ep_db = state_bg.paths.memory_db.clone();
                let ep_ws = state_bg.paths.root.to_string_lossy().to_string();
                let ep_goal = session_goal
                    .as_ref()
                    .map(|g| g.goal_summary.clone())
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| content_bg.chars().take(280).collect());
                let ep_tools = turn_tools_used.clone();
                let ep_lessons: String = assistant_to_save.trim().chars().take(500).collect();
                tokio::task::spawn_blocking(move || {
                    let _ = minus_memory::record_episodic_run(
                        &ep_db,
                        &ep_ws,
                        &ep_goal,
                        &ep_tools,
                        "success",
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
            if had_stream_error
                && turn_is_current {
                    invalidate_session_prefix_cache(&sid_bg);
                }
            if !deleted_mid_stream && (!full_text.is_empty() || !full_reasoning.is_empty() || !db_tool_history.is_empty()) {
                let deferred_keep_recent = pending_db_compaction.as_ref().map(|(_, hist_at_compact)| {
                    let added_after_compact = db_tool_history
                        .len()
                        .saturating_sub(*hist_at_compact)
                        .saturating_add(usize::from(!assistant_to_save.is_empty()));
                    6usize.saturating_add(added_after_compact).min(100)
                });
                let db_path = state_bg.paths.session_db.clone();
                let sid_save = sid_bg.clone();
                let agent_save = agent_name.clone();
                let model_save = active_model.clone();
                let content_save = content_bg.clone();
                let llm_user_save = llm_user_text_bg.clone();
                let tools_save = db_tool_history.clone();
                let reasoning_save = full_reasoning.clone();
                let asst_save = assistant_to_save.clone();
                let deferred_save = pending_db_compaction.as_ref().map(|(s, _)| s.clone());
                let keep_recent_save = deferred_keep_recent.unwrap_or(6);
                let state_save = state_bg.clone();
                let save_ok = tokio::task::spawn_blocking(move || {
                    if user_msg_persisted_in_db {
                        let _ = finalize_turn_assistant_message(
                            &db_path,
                            &sid_save,
                            &agent_save,
                            &model_save,
                            &asst_save,
                            &reasoning_save,
                            actual_in as i64,
                            actual_out as i64,
                        );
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
                        );
                    }
                    if let Some(ref deferred_summary) = deferred_save {
                        let _ = persist_compacted_summary_with_state(
                            &state_save,
                            &sid_save,
                            &agent_save,
                            &model_save,
                            keep_recent_save,
                            deferred_summary,
                            false,
                        );
                    }
                })
                .await
                .is_ok();
                if save_ok && !had_stream_error && turn_is_current {
                    snapshot_session_live_messages(&sid_bg, prefix_key, &messages);
                }
                if !was_cancelled {
                    crate::v4::extras::spawn_background_memory_extraction_scoped(
                        state_bg.http.clone(),
                        state_bg.paths.data_dir.clone(),
                        state_bg.paths.memory_db.clone(),
                        content_bg.clone(),
                        assistant_to_save,
                        state_bg.paths.root.to_string_lossy().to_string(),
                    );
                }
            } else if !deleted_mid_stream
                && let Some((ref deferred_summary, _)) = pending_db_compaction
            {
                // Overflow/retry sonrası yanıt üretilemese bile sıkıştırmayı DB'ye kalıcı işle
                // ki sonraki tur aynı taşan geçmişle tekrar başarısız olmasın.
                let state_save = state_bg.clone();
                let sid_save = sid_bg.clone();
                let agent_save = agent_name.clone();
                let model_save = active_model.clone();
                let sum_save = deferred_summary.clone();
                let _ = tokio::task::spawn_blocking(move || {
                    let _ = persist_compacted_summary_with_state(
                        &state_save,
                        &sid_save,
                        &agent_save,
                        &model_save,
                        6,
                        &sum_save,
                        true,
                    );
                })
                .await;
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
        } else {
            let url = format!(
                "{}/api/sessions/{}/agent/{}",
                state_bg.paths.agent_base(),
                sid_bg,
                agent_name
            );
            let res = state_bg
                .http
                .post(&url)
                .header(header::ACCEPT, "text/event-stream")
                .json(&payload)
                .timeout(Duration::from_secs(1800))
                .send()
                .await;

            match res {
                Ok(resp) if resp.status().is_success() => {
                    let mut stream = resp.bytes_stream();
                    while let Some(item) = stream.next().await {
                        if job_bg.inner.lock().unwrap_or_else(|e| e.into_inner()).cancelled {
                            push(Bytes::from_static(
                                b"data: {\"type\":\"stream_stopped\",\"reason\":\"user_cancelled\"}\n\n",
                            ));
                            break;
                        }
                        match item {
                            Ok(chunk) => push(chunk),
                            Err(e) => {
                                let msg = json!({ "type": "error", "error": e.to_string() });
                                push(Bytes::from(format!("data: {msg}\n\n")));
                                break;
                            }
                        }
                    }
                }
                Ok(resp) => {
                    let code = resp.status().as_u16();
                    let txt = resp.text().await.unwrap_or_default();
                    let msg = json!({ "type": "error", "error": format!("HTTP {code}: {txt}") });
                    push(Bytes::from(format!("data: {msg}\n\n")));
                }
                Err(e) => {
                    let msg = json!({ "type": "error", "error": e.to_string() });
                    push(Bytes::from(format!("data: {msg}\n\n")));
                }
            }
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
        let trailing_recalls = crate::server::bg_jobs::take_pending_bg_recalls(&sid_bg);
        let session_alive = if !trailing_recalls.is_empty() {
            let sess_db = state_bg.paths.session_db.clone();
            let sid_chk = sid_bg.clone();
            tokio::task::spawn_blocking(move || session_exists_in_db(&sess_db, &sid_chk))
                .await
                .unwrap_or(false)
        } else {
            false
        };
        if !trailing_recalls.is_empty() && session_alive {
            let port = crate::server::actual_web_port().unwrap_or(state_bg.paths.web_port);
            let url = format!(
                "http://127.0.0.1:{}/api/sessions/{}/send",
                port, sid_bg
            );
            let http = state_bg.http.clone();
            let combined_recall = trailing_recalls.join("\n\n");
            let payload = json!({
                "content": combined_recall,
                "web_enabled": false,
                "reasoning_effort": "low"
            });
            let auth_token = {
                let cfg = crate::v4::auth_mw::global_auth_config()
                    .read()
                    .unwrap_or_else(|e| e.into_inner());
                if cfg.enabled {
                    cfg.api_keys.iter().find(|k| !k.trim().is_empty()).cloned()
                } else {
                    None
                }
            };
            tokio::spawn(async move {
                let mut req = http.post(&url).json(&payload);
                if let Some(tok) = auth_token {
                    req = req.bearer_auth(tok);
                }
                match req.send().await {
                    Ok(resp) if !resp.status().is_success() => {
                        eprintln!("[minus] trailing recall HTTP {}: {url}", resp.status());
                    }
                    Err(e) => {
                        eprintln!("[minus] trailing recall hatası ({url}): {e}");
                    }
                    _ => {}
                }
            });
        }
    });

    pipe_job_response(job)
}

/// Kademe 2 / overflow_retry sonrası özet bloğunu `messages` dizisinin başına güvenli biçimde yerleştirir:
/// - `start_idx == 1` ise `system` mesajını korur; `0` ise sistem mesajı olmadan başlar.
/// - `tail[0]` `user` ise (string veya multimodal array) ayrı bir `user` mesajı eklemeden birleştirir (ardışık `user/user` HTTP 400 önlenir).
fn rebuild_messages_with_compaction_summary(
    messages: &[Value],
    start_idx: usize,
    split_at: usize,
    summary_block: &str,
) -> Vec<Value> {
    let mut compacted = Vec::with_capacity(messages.len().saturating_sub(split_at) + 2);
    if start_idx == 1
        && let Some(sys) = messages.first()
    {
        compacted.push(sys.clone());
    }
    let mut tail = messages[split_at..].to_vec();
    if tail
        .first()
        .and_then(|m| m.get("role"))
        .and_then(|v| v.as_str())
        == Some("user")
    {
        if let Some(existing) = tail[0]
            .get("content")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
        {
            tail[0]["content"] = json!(format!("{summary_block}\n\n{existing}"));
        } else if let Some(arr) = tail[0].get_mut("content").and_then(|v| v.as_array_mut()) {
            arr.insert(0, json!({ "type": "text", "text": format!("{summary_block}\n\n") }));
        } else {
            tail[0]["content"] = json!(summary_block);
        }
    } else {
        compacted.push(json!({ "role": "user", "content": summary_block }));
    }
    compacted.extend(tail);
    compacted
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

/// Otomatik sıkıştırma (Kademe 2 & overflow_retry) için yetim `tool` mesajı oluşturmayan
/// ve `assistant(tool_calls)` + eşleşen `tool_call_id` bloğunu atomik tutan güvenli bölme indeksini bulur.
fn find_safe_auto_compact_split(messages: &[Value], keep_recent: usize) -> Option<usize> {
    use std::collections::HashSet;
    let start_idx = usize::from(
        messages
            .first()
            .and_then(|m| m.get("role"))
            .and_then(|v| v.as_str())
            == Some("system"),
    );
    if messages.len() <= keep_recent.saturating_add(start_idx + 1) {
        return None;
    }
    let is_tool = |idx: usize| -> bool {
        messages
            .get(idx)
            .and_then(|m| m.get("role"))
            .and_then(|v| v.as_str())
            == Some("tool")
    };
    let is_atomic_boundary = |split: usize| -> bool {
        if split <= start_idx || split >= messages.len() || is_tool(split) {
            return false;
        }
        let mut prefix_tc_ids: HashSet<&str> = HashSet::new();
        for m in &messages[start_idx..split] {
            if m.get("role").and_then(|v| v.as_str()) == Some("assistant")
                && let Some(tcs) = m.get("tool_calls").and_then(|v| v.as_array())
            {
                for tc in tcs {
                    if let Some(id) = tc.get("id").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
                        prefix_tc_ids.insert(id);
                    }
                }
            }
        }
        if prefix_tc_ids.is_empty() {
            return true;
        }
        for m in &messages[split..] {
            if m.get("role").and_then(|v| v.as_str()) == Some("tool")
                && let Some(id) = m.get("tool_call_id").and_then(|v| v.as_str())
                && prefix_tc_ids.contains(id)
            {
                return false;
            }
        }
        true
    };
    let target = messages.len().saturating_sub(keep_recent);
    if target <= start_idx {
        return None;
    }
    for forward in target..messages.len() {
        if is_atomic_boundary(forward) {
            return Some(forward);
        }
    }
    (start_idx + 1..=target).rev().find(|&back| is_atomic_boundary(back))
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

pub(super) fn escalate_effort(cur: &str) -> String {
    match cur.trim().to_ascii_lowercase().as_str() {
        "off" | "none" | "low" => "medium".to_string(),
        "medium" => "high".to_string(),
        "high" => "xhigh".to_string(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod auto_compact_split_tests {
    use super::{find_safe_auto_compact_split, rebuild_messages_with_compaction_summary};
    use serde_json::{json, Value};

    fn msg(role: &str) -> Value {
        json!({ "role": role, "content": "x" })
    }

    #[test]
    fn auto_compact_split_backs_up_to_owning_assistant_on_all_tool_tail() {
        // system + user + asst + tool + asst(tc) + 6x tool = 11 mesaj
        let mut msgs = vec![msg("system"), msg("user"), msg("assistant"), msg("tool"), msg("assistant")];
        for _ in 0..6 {
            msgs.push(msg("tool"));
        }
        let split = find_safe_auto_compact_split(&msgs, 6).expect("owning assistant bulunmalı");
        assert_eq!(split, 4, "tüm 6 tool mesajının sahibi olan assistant(idx=4) korunmalı");
        assert_eq!(msgs[split]["role"], "assistant");
    }

    #[test]
    fn auto_compact_split_returns_none_when_no_safe_boundary_exists() {
        // system + assistant(idx=1) + 7x tool = 9 mesaj -> index 1'i bölmeden yetimsiz sınır yok
        let mut msgs = vec![msg("system"), msg("assistant")];
        for _ in 0..7 {
            msgs.push(msg("tool"));
        }
        assert_eq!(find_safe_auto_compact_split(&msgs, 6), None);
    }

    #[test]
    fn auto_compact_split_skips_mid_tool_block_forward_when_non_tool_follows() {
        let msgs = vec![
            msg("system"),
            msg("user"),
            msg("assistant"),
            msg("tool"),
            msg("tool"),
            msg("user"),
            msg("assistant"),
            msg("user"),
            msg("assistant"),
            msg("user"),
        ];
        // len=10, target=4 (tool) -> forward=5 (user)
        let split = find_safe_auto_compact_split(&msgs, 6).expect("ileri kullanıcı sınırı");
        assert_eq!(split, 5);
        assert_eq!(msgs[split]["role"], "user");
    }

    #[test]
    fn rebuild_messages_with_compaction_summary_handles_multimodal_user_and_systemless() {
        let msgs = vec![
            msg("system"),
            msg("user"),
            msg("assistant"),
            json!({
                "role": "user",
                "content": [
                    { "type": "text", "text": "görseli yorumla" },
                    { "type": "image_url", "image_url": { "url": "data:image/png;base64,AAAA" } }
                ]
            }),
            msg("assistant"),
        ];
        let rebuilt = rebuild_messages_with_compaction_summary(
            &msgs,
            1,
            3,
            "[OTOMATIK COMPACTION OZETI]\nÖzet içeriği",
        );
        assert_eq!(rebuilt.len(), 3, "system + birleştirilmiş multimodal user + assistant = 3 olmalı");
        assert_eq!(rebuilt[0]["role"], "system");
        assert_eq!(rebuilt[1]["role"], "user");
        let arr = rebuilt[1]["content"].as_array().expect("multimodal array korunmalı");
        assert_eq!(arr.len(), 3);
        assert!(arr[0]["text"].as_str().unwrap().contains("[OTOMATIK COMPACTION OZETI]"));
        for w in rebuilt.windows(2) {
            assert!(!(w[0]["role"] == "user" && w[1]["role"] == "user"));
        }

        // Sistem mesajı olmayan (start_idx = 0) akışta da ilk mesaj düşmeden doğru bölünmeli
        let no_sys = vec![
            msg("user"),
            msg("assistant"),
            msg("user"),
            msg("assistant"),
            msg("user"),
            msg("assistant"),
            msg("user"),
            msg("assistant"),
            msg("user"),
        ];
        let split = find_safe_auto_compact_split(&no_sys, 6).expect("system-siz split bulunmalı");
        assert_eq!(split, 3);
        let rebuilt_no_sys = rebuild_messages_with_compaction_summary(&no_sys, 0, split, "[OTOMATIK COMPACTION OZETI]\nX");
        assert_eq!(rebuilt_no_sys[0]["role"], "user");

        // content: null olan user mesajında da ardışık user/user oluşmamalı
        let null_user = vec![
            msg("system"),
            msg("user"),
            msg("assistant"),
            json!({ "role": "user", "content": Value::Null }),
            msg("assistant"),
        ];
        let rebuilt_null = rebuild_messages_with_compaction_summary(&null_user, 1, 3, "[OZET]");
        assert_eq!(rebuilt_null.len(), 3);
        assert_eq!(rebuilt_null[1]["role"], "user");
        assert_eq!(rebuilt_null[1]["content"], "[OZET]");
        for w in rebuilt_null.windows(2) {
            assert!(!(w[0]["role"] == "user" && w[1]["role"] == "user"));
        }
    }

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
    }
}



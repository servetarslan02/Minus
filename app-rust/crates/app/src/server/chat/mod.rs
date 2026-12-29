use super::*;

mod context_prep;
mod stream_round;
mod tool_runner;

pub(super) use context_prep::invalidate_session_prefix_cache;
use context_prep::{prepare_chat_context, snapshot_session_live_messages};
use stream_round::run_stream_round;
use tool_runner::run_round_tools;

pub(super) fn push_sse_event(job: &Arc<StreamJob>, b: Bytes) {
    let mut g = job.inner.lock().unwrap_or_else(|e| e.into_inner());
    g.events.push(b);
    drop(g);
    job.notify.notify_waiters();
}
pub(super) async fn api_send_message(
    State(state): State<Arc<AppState>>,
    AxumPath(sid): AxumPath<String>,
    Json(body): Json<Value>,
) -> Response {
    if sid.trim().is_empty() {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "Geçersiz oturum kimliği" }))).into_response();
    }
    if is_session_compacting(&sid) {
        return (
            StatusCode::CONFLICT,
            Json(json!({ "error": "Oturum bağlamı şu an sıkıştırılıyor; birkaç saniye bekleyin." })),
        )
            .into_response();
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
    let reasoning_effort = match body
        .get("reasoning_effort")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_ascii_lowercase())
        .as_deref()
    {
        Some("off") | Some("none") => "off".to_string(),
        Some("low") => "low".to_string(),
        Some("medium") => "medium".to_string(),
        Some("high") => "high".to_string(),
        Some("xhigh") => "xhigh".to_string(),
        _ => "high".to_string(),
    };
    if content.is_empty() && image_data_url.is_empty() {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "Mesaj boş" }))).into_response();
    }
    let cloud_active = minus_agent::cloud::get_active_cloud_provider(&state.paths.data_dir).is_some();
    let strata_up = port_open(state.paths.strata_port);
    let llama_up = port_open(state.paths.llama_port);
    let direct_llama = body
        .get("direct_llama")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
        || cloud_active
        || strata_up
        || llama_up;

    if !direct_llama && !port_open(state.paths.agent_api_port) {
        let st = start_agent_api(&state);
        if st.get("ok").and_then(|v| v.as_bool()) != Some(true) {
            return (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(json!({ "error": st.get("error") })),
            )
                .into_response();
        }
    }
    let (active_model, default_agent, ctx_size) = read_active_model_from_yaml(&state.paths.qwen_yaml);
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

    let state_bg = state.clone();
    let job_bg = job.clone();
    let sid_bg = sid.clone();
    let content_bg = content.clone();
    let image_data_url_bg = image_data_url.clone();
    let reasoning_effort_bg = reasoning_effort.clone();
    let _web_enabled_bg = web_enabled;
    tokio::spawn(async move {
        // Yönlendirme (steer) yarış koruması: önceki tur canlı KV prefix snapshot + DB kaydını bitirene kadar bekle.
        if let Some(prev) = prev_job {
            let _ = tokio::time::timeout(Duration::from_secs(4), async {
                loop {
                    if prev.inner.lock().unwrap_or_else(|e| e.into_inner()).done {
                        break;
                    }
                    prev.notify.notified().await;
                }
            })
            .await;
        }
        let _admit_guard = crate::v4::engine::global_admission().acquire_high().await;
        let push = |b: Bytes| {
            let mut g = job_bg.inner.lock().unwrap_or_else(|e| e.into_inner());
            g.events.push(b);
            drop(g);
            job_bg.notify.notify_waiters();
        };

        if direct_llama {
            let prep = prepare_chat_context(
                &state_bg,
                &sid_bg,
                &content_bg,
                &image_data_url_bg,
                &active_model,
            )
            .await;
            let mut messages = prep.messages;
            let llm_user_text_bg = prep.llm_user_text;
            let est_tokens = prep.est_tokens;
            let use_strata = prep.use_strata;
            let backend_base = prep.backend_base;
            let request_model = prep.request_model;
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
                "compaction_threshold_pct": compaction_pct,
                "needs_compaction": needs_compaction_at(est_total_initial, ctx_size, compaction_pct),
                "tools_enabled": true,
                "web_enabled": true
            });
            push(Bytes::from(format!("data: {meta}\n\n")));
            push(Bytes::from_static(
                b"data: {\"type\":\"stream_started\"}\n\n",
            ));

            let mut full_text = String::new();
            let mut final_round_text = String::new();
            let mut full_reasoning = String::new();
            let mut db_tool_history: Vec<Value> = Vec::new();
            let mut total_gen_tok: u64 = 0;
            let mut sent_stopped = false;
            let p_tok = est_tokens.max(1);

            let mut rep_guard = RepetitionGuard::new(3);
            let mut turn_telem = UsageTelemetry::default();
            let mut sentence_buf = minus_audio::SentenceStreamBuffer::default();
            let mut total_tool_calls: u32 = 0;
            let mut total_tool_healed: u32 = 0;
            let mut total_tool_errors: u32 = 0;

            let run_store = GenerationRunStore::new(&state_bg.paths.data_dir);
            let run_id = format!("run_{}_{}", sid_bg, now_ms());
            let mut completed_rounds: u32 = 0;
            let mut overflow_retried = false;
            let mut text_loop_nudges: u8 = 0;
            let mut pending_db_compaction_summary: Option<String> = None;
            let mut last_persisted_ctx: u64 = est_tokens;
            let mut prev_cached_ctx: u64 = {
                let _g = state_bg.metrics_lock.lock().unwrap_or_else(|e| e.into_inner());
                load_web_metrics(&state_bg.paths.web_metrics_json)
                    .get(&sid_bg)
                    .and_then(|v| v.get("context_len"))
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0)
            };
            // Oturum yeniden açıldığında 0. turda gerçek Strata/llama token ölçeğini kullan (HTTP 400 taşmasını önler).
            let mut calibration_ratio: f64 = if prev_cached_ctx > 0 && est_total_initial > 0 {
                ((prev_cached_ctx as f64) / (est_total_initial as f64)).clamp(0.85, 2.00)
            } else {
                1.0
            };
            let mut last_real_prompt_tok: u64 = 0;
            let mut last_raw_est_with_tools: u64 = 0;

            for _round in 0usize.. {
                completed_rounds = (_round + 1) as u32;
                if job_bg.inner.lock().unwrap_or_else(|e| e.into_inner()).cancelled {
                    persist_session_context_len(&state_bg, &sid_bg, last_persisted_ctx);
                    push(Bytes::from_static(
                        b"data: {\"type\":\"stream_stopped\",\"reason\":\"user_cancelled\"}\n\n",
                    ));
                    sent_stopped = true;
                    break;
                }
                for recall_txt in crate::server::bg_jobs::take_pending_bg_recalls(&sid_bg) {
                    messages.push(json!({ "role": "user", "content": recall_txt }));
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
                if ctx_size > 0
                    && round_prompt_tok.saturating_mul(100) >= ctx_size.saturating_mul(tier1_pct)
                    && round_prompt_tok.saturating_mul(100) < ctx_size.saturating_mul(compaction_pct)
                {
                    if clear_old_tool_results(&mut messages, 8, 1200) > 0 {
                        last_real_prompt_tok = 0;
                        last_raw_est_with_tools = 0;
                        let after_raw = estimate_messages_tokens(&messages).saturating_add(tools_tok);
                        round_prompt_tok = ((after_raw as f64) * calibration_ratio).round().max(1.0) as u64;
                    }
                }
                // Kademe 2 (≥ compaction_pct): Kalıcı otomatik LLM compaction (az mesajda %82'ye acil budama)
                if ctx_size > 0 && round_prompt_tok.saturating_mul(100) >= ctx_size.saturating_mul(compaction_pct) {
                    let before_tok = round_prompt_tok;
                    if let Some(split_at) = find_safe_auto_compact_split(&messages, 6) {
                        let old_slice = messages[1..split_at].to_vec();
                        let cloud_key = cloud_provider.as_ref().map(|c| c.api_key.as_str());
                        let transcript_budget = recommended_compaction_transcript_chars(ctx_size);
                        let (summary, _src) = generate_summary_via_llm_with_budget(
                            &state_bg.http,
                            &backend_base,
                            cloud_key,
                            Some(&request_model),
                            &old_slice,
                            6000,
                            transcript_budget,
                        )
                        .await;
                        let mut compacted = Vec::with_capacity(8);
                        compacted.push(messages[0].clone());
                        let summary_block = format!("[OTOMATIK COMPACTION OZETI]\n{summary}");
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
                            } else {
                                compacted.push(json!({ "role": "user", "content": summary_block }));
                            }
                        } else {
                            compacted.push(json!({ "role": "user", "content": summary_block }));
                        }
                        compacted.extend(tail);
                        messages = compacted;
                        // Bellek/DB sınır kaymasını önlemek için: tur içi araç/kullanıcı geçmişi henüz DB'ye yazılmadıysa
                        // kalıcı DB sıkıştırmasını tur sonuna (`save_direct_turn_to_session_db_with_llm_user` sonrasına) ertele.
                        let persisted = if _round == 0 && db_tool_history.is_empty() {
                            persist_compacted_summary_with_state(
                                &state_bg,
                                &sid_bg,
                                &agent_name,
                                &active_model,
                                6,
                                &summary,
                            )
                            .map(|n| n > 0)
                            .unwrap_or(false)
                        } else {
                            false
                        };
                        if !persisted {
                            pending_db_compaction_summary = Some(summary.clone());
                        }
                        turn_telem.prompt_tokens = 0;
                        last_real_prompt_tok = 0;
                        last_raw_est_with_tools = 0;
                        let after_raw = estimate_messages_tokens(&messages).saturating_add(tools_tok);
                        round_prompt_tok = ((after_raw as f64) * calibration_ratio).round().max(1.0) as u64;
                        let ev_c = json!({
                            "type": "context_compacted",
                            "tier": 2,
                            "before_tokens": before_tok,
                            "after_tokens": round_prompt_tok,
                            "persisted": persisted
                        });
                        push(Bytes::from(format!("data: {ev_c}\n\n")));
                    } else {
                        let target_82 = ctx_size.saturating_mul(82) / 100;
                        let target_raw = ((target_82 as f64) / calibration_ratio.max(0.75)).round().max(0.0) as u64;
                        let target_msgs = target_raw.saturating_sub(tools_tok).max(2048);
                        if hard_clamp_context(&mut messages, target_msgs) > 0 {
                            turn_telem.prompt_tokens = 0;
                            last_real_prompt_tok = 0;
                            last_raw_est_with_tools = 0;
                            let after_raw = estimate_messages_tokens(&messages).saturating_add(tools_tok);
                            round_prompt_tok = ((after_raw as f64) * calibration_ratio).round().max(1.0) as u64;
                            let ev_c = json!({
                                "type": "context_compacted",
                                "tier": 2,
                                "before_tokens": before_tok,
                                "after_tokens": round_prompt_tok,
                                "persisted": false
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
                    if hard_clamp_context(&mut messages, target_msgs) > 0 {
                        turn_telem.prompt_tokens = 0;
                        last_real_prompt_tok = 0;
                        last_raw_est_with_tools = 0;
                        let after_raw = estimate_messages_tokens(&messages).saturating_add(tools_tok);
                        round_prompt_tok = ((after_raw as f64) * calibration_ratio).round().max(1.0) as u64;
                        let ev_c = json!({
                            "type": "context_compacted",
                            "tier": 3,
                            "before_tokens": before_tok,
                            "after_tokens": round_prompt_tok,
                            "persisted": false
                        });
                        push(Bytes::from(format!("data: {ev_c}\n\n")));
                    }
                }
                let round_raw_before_call = estimate_messages_tokens(&messages).saturating_add(tools_tok).max(1);
                let _ = run_store.save_checkpoint(
                    &run_id,
                    &sid_bg,
                    _round as u32,
                    "running",
                    &json!({
                        "model": request_model,
                        "messages": messages.len(),
                        "context_len": round_prompt_tok
                    }),
                );
                let outcome = run_stream_round(
                    &state_bg,
                    &job_bg,
                    &backend_base,
                    &request_model,
                    cloud_provider.as_ref(),
                    &messages,
                    &tools_schema,
                    &reasoning_effort_bg,
                    _round,
                    round_prompt_tok,
                    prev_cached_ctx,
                    !overflow_retried,
                    &mut full_text,
                    &mut full_reasoning,
                    &mut total_gen_tok,
                    &mut sent_stopped,
                    &mut rep_guard,
                    &mut turn_telem,
                    &mut sentence_buf,
                    &mut total_tool_healed,
                    &mut total_tool_errors,
                )
                .await;
                if let Some(loop_warn) = outcome.text_loop_warning {
                    text_loop_nudges = text_loop_nudges.saturating_add(1);
                    if text_loop_nudges <= 3 {
                        if !outcome.round_text.trim().is_empty() {
                            messages.push(json!({ "role": "assistant", "content": outcome.round_text }));
                        }
                        messages.push(json!({
                            "role": "user",
                            "content": format!("[TEKRAR UYARISI]: {loop_warn}")
                        }));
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
                if (outcome.context_overflow || length_truncated_empty) && !overflow_retried {
                    overflow_retried = true;
                    let before_tok = round_prompt_tok.max(turn_telem.prompt_tokens);
                    let target_70 = if ctx_size > 0 {
                        let raw_70 = ((ctx_size.saturating_mul(70) / 100) as f64 / calibration_ratio.max(0.75)).round().max(0.0) as u64;
                        raw_70.saturating_sub(tools_tok)
                    } else {
                        round_raw_before_call.saturating_sub(tools_tok).saturating_mul(65) / 100
                    };
                    if let Some(split_at) = find_safe_auto_compact_split(&messages, 6) {
                        let old_slice = messages[1..split_at].to_vec();
                        let summary = build_compaction_summary(&old_slice, 4200);
                        let summary_block = format!("[OTOMATIK COMPACTION OZETI]\n{summary}");
                        let mut compacted = Vec::with_capacity(8);
                        compacted.push(messages[0].clone());
                        let mut tail = messages[split_at..].to_vec();
                        if tail.first().and_then(|m| m.get("role")).and_then(|v| v.as_str()) == Some("user") {
                            if let Some(existing) = tail[0].get("content").and_then(|v| v.as_str()).map(|s| s.to_string()) {
                                tail[0]["content"] = json!(format!("{summary_block}\n\n{existing}"));
                            } else {
                                compacted.push(json!({ "role": "user", "content": summary_block }));
                            }
                        } else {
                            compacted.push(json!({ "role": "user", "content": summary_block }));
                        }
                        compacted.extend(tail);
                        messages = compacted;
                        pending_db_compaction_summary = Some(summary);
                    }
                    let _ = hard_clamp_context(&mut messages, target_70.max(2048));
                    turn_telem.prompt_tokens = 0;
                    turn_telem.completion_tokens = 0;
                    last_real_prompt_tok = 0;
                    last_raw_est_with_tools = 0;
                    let after_raw = estimate_messages_tokens(&messages).saturating_add(tools_tok);
                    let after_tok = ((after_raw as f64) * calibration_ratio).round().max(1.0) as u64;
                    let ev_c = json!({
                        "type": "context_compacted",
                        "tier": 3,
                        "reason": if outcome.context_overflow { "overflow_retry" } else { "length_exhausted_retry" },
                        "before_tokens": before_tok,
                        "after_tokens": after_tok,
                        "persisted": false
                    });
                    push(Bytes::from(format!("data: {ev_c}\n\n")));
                    continue;
                }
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
                    persist_session_context_len(&state_bg, &sid_bg, round_live_ctx);
                }
                if outcome.should_break {
                    break;
                }
                let round_text = outcome.round_text;
                let calls_to_run = outcome.calls_to_run;
                total_tool_calls = total_tool_calls.saturating_add(calls_to_run.len() as u32);
                if calls_to_run.is_empty() {
                    let pending_recalls = crate::server::bg_jobs::take_pending_bg_recalls(&sid_bg);
                    if !pending_recalls.is_empty() {
                        for recall_txt in pending_recalls {
                            messages.push(json!({ "role": "user", "content": recall_txt }));
                        }
                        continue;
                    }
                    final_round_text = round_text.clone();
                    break;
                }
                let ctx_usage_pct = if ctx_size > 0 {
                    round_live_ctx.saturating_mul(100) / ctx_size
                } else {
                    0
                };
                run_round_tools(
                    &state_bg,
                    &job_bg,
                    &sid_bg,
                    &backend_base,
                    &request_model,
                    use_strata,
                    cloud_provider.as_ref(),
                    ctx_usage_pct,
                    calls_to_run,
                    &round_text,
                    &mut messages,
                    &mut db_tool_history,
                )
                .await;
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
            let (strata_read_tps, strata_write_tps) = if use_strata && !was_cancelled {
                let mut found = (0.0_f64, 0.0_f64);
                // Tek kaynak: doğrudan Strata motorunun /metrics (18500) ucundan tamamlanan son isteği (requests[0]) oku.
                for attempt in 0..20 {
                    if attempt > 0 {
                        tokio::time::sleep(Duration::from_millis(80)).await;
                    }
                    if let Some(sm) = fetch_strata_metrics_json_fresh(&state_bg.http, true).await {
                        let live_state = sm.pointer("/live/state").and_then(|v| v.as_str()).unwrap_or("");
                        if matches!(live_state, "reading" | "generating") && attempt < 15 {
                            continue;
                        }
                        if let Some(last) = sm.get("requests").and_then(|r| r.as_array()).and_then(|a| a.first()) {
                            let r_tps = strata_prefill_of(last).unwrap_or(0.0);
                            let w_tps = last
                                .get("output_tokens")
                                .and_then(|v| v.as_u64())
                                .filter(|&n| n > 1)
                                .and_then(|_| last.get("decode_tok_s").and_then(|v| v.as_f64()))
                                .filter(|&x| x.is_finite() && x > 0.0)
                                .unwrap_or(0.0);
                            if let Some(pt) = last.get("prompt_tokens").and_then(|v| v.as_u64()).filter(|&n| n > 0) {
                                actual_in = pt;
                            }
                            if let Some(ot) = last.get("output_tokens").and_then(|v| v.as_u64()).filter(|&n| n > 0) {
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
            let final_ctx_len = actual_in.saturating_add(actual_out);
            persist_session_context_len(&state_bg, &sid_bg, final_ctx_len);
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
                "cancelled"
            } else if sent_stopped && full_text.is_empty() {
                "error"
            } else {
                "completed"
            };
            let _ = run_store.save_checkpoint(
                &run_id,
                &sid_bg,
                completed_rounds,
                final_cp_status,
                &json!({
                    "model": request_model,
                    "messages": messages.len(),
                    "tool_calls": total_tool_calls
                }),
            );
            let assistant_to_save = if db_tool_history.is_empty() {
                full_text.clone()
            } else {
                final_round_text.clone()
            };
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
            let deleted_mid_stream = was_cancelled && !session_exists_in_db(&state_bg.paths.session_db, &sid_bg);
            if !deleted_mid_stream {
                snapshot_session_live_messages(&sid_bg, &messages);
            }
            if !deleted_mid_stream && (!full_text.is_empty() || !full_reasoning.is_empty() || !db_tool_history.is_empty()) {
                if was_cancelled {
                    let db_path = state_bg.paths.session_db.clone();
                    let sid_save = sid_bg.clone();
                    let agent_save = agent_name.clone();
                    let model_save = active_model.clone();
                    let content_save = content_bg.clone();
                    let llm_user_save = llm_user_text_bg.clone();
                    let tools_save = db_tool_history.clone();
                    let reasoning_save = full_reasoning.clone();
                    let deferred_save = pending_db_compaction_summary.clone();
                    let state_save = state_bg.clone();
                    let _ = tokio::task::spawn_blocking(move || {
                        save_direct_turn_to_session_db_with_llm_user(
                            &db_path,
                            &sid_save,
                            &agent_save,
                            &model_save,
                            &content_save,
                            &llm_user_save,
                            &tools_save,
                            &assistant_to_save,
                            &reasoning_save,
                            actual_in as i64,
                            actual_out as i64,
                        );
                        if let Some(ref deferred_summary) = deferred_save {
                            let _ = persist_compacted_summary_with_state(
                                &state_save,
                                &sid_save,
                                &agent_save,
                                &model_save,
                                6,
                                deferred_summary,
                            );
                        }
                    })
                    .await;
                } else {
                    save_direct_turn_to_session_db_with_llm_user(
                        &state_bg.paths.session_db,
                        &sid_bg,
                        &agent_name,
                        &active_model,
                        &content_bg,
                        &llm_user_text_bg,
                        &db_tool_history,
                        &assistant_to_save,
                        &full_reasoning,
                        actual_in as i64,
                        actual_out as i64,
                    );
                    if let Some(ref deferred_summary) = pending_db_compaction_summary {
                        let _ = persist_compacted_summary_with_state(
                            &state_bg,
                            &sid_bg,
                            &agent_name,
                            &active_model,
                            6,
                            deferred_summary,
                        );
                    }
                    crate::v4::extras::spawn_background_memory_extraction(
                        state_bg.http.clone(),
                        state_bg.paths.data_dir.clone(),
                        state_bg.paths.memory_db.clone(),
                        content_bg.clone(),
                        assistant_to_save,
                    );
                }
            }
            let stats_store = ProfileStatsStore::new(&state_bg.paths.data_dir);
            let _ = stats_store.record(&TurnStatRecord {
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
            });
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
        let mut map = state_bg.active_streams.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(cur) = map.get(&sid_bg) {
            if Arc::ptr_eq(cur, &job_bg) {
                map.remove(&sid_bg);
            }
        }
        drop(map);
        let trailing_recalls = crate::server::bg_jobs::take_pending_bg_recalls(&sid_bg);
        if !trailing_recalls.is_empty() && session_exists_in_db(&state_bg.paths.session_db, &sid_bg) {
            let url = format!(
                "http://127.0.0.1:{}/api/sessions/{}/send",
                state_bg.paths.web_port, sid_bg
            );
            let http = state_bg.http.clone();
            let combined_recall = trailing_recalls.join("\n\n");
            let payload = json!({
                "content": combined_recall,
                "web_enabled": false,
                "reasoning_effort": "low"
            });
            tokio::spawn(async move {
                let _ = http.post(&url).json(&payload).send().await;
            });
        }
    });

    pipe_job_response(job)
}

/// Otomatik sıkıştırma (Kademe 2 & overflow_retry) için yetim `tool` mesajı oluşturmayan
/// güvenli bölme indeksini (`messages[1..split_at]` özetlenir, `messages[split_at..]` korunur) bulur.
fn find_safe_auto_compact_split(messages: &[Value], keep_recent: usize) -> Option<usize> {
    if messages.len() <= keep_recent.saturating_add(2) {
        return None;
    }
    let is_tool = |idx: usize| -> bool {
        messages
            .get(idx)
            .and_then(|m| m.get("role"))
            .and_then(|v| v.as_str())
            == Some("tool")
    };
    let target = messages.len().saturating_sub(keep_recent);
    if target <= 1 {
        return None;
    }
    let mut forward = target;
    while forward < messages.len() && is_tool(forward) {
        forward += 1;
    }
    if forward > 1 && forward < messages.len() {
        return Some(forward);
    }
    // Kuyruk tamamen `tool` mesajlarından oluşuyorsa: geriye yürüyüp bu araç çağrılarının
    // sahibi olan `assistant` mesajını kuyruğa dahil et (asla yetim `tool` üretme).
    let mut back = target;
    while back > 1 && is_tool(back) {
        back -= 1;
    }
    if back > 1 && !is_tool(back) {
        Some(back)
    } else {
        None
    }
}

#[cfg(test)]
mod auto_compact_split_tests {
    use super::find_safe_auto_compact_split;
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
}



use super::*;
/// Strata'nın kendi `serve/web/app.js` (`contextParts`, satır 820–837) formülünün birebir Rust karşılığı.
pub(super) fn compute_strata_context_fill(m: &Value) -> Option<Value> {
    let live = m.get("live")?;
    let eng = m.get("engine")?;
    let last = m
        .get("requests")
        .and_then(|r| r.as_array())
        .and_then(|a| a.first())
        .or_else(|| m.get("last"));

    let ctx = eng.get("max_context").and_then(|v| v.as_u64()).unwrap_or(0);
    if ctx == 0 {
        return None;
    }
    let state_str = live.get("state").and_then(|v| v.as_str()).unwrap_or("idle");
    let mut cached: u64 = 0;
    let mut reading: u64 = 0;
    let mut answer: u64 = 0;

    if state_str == "reading" || state_str == "generating" {
        let p = live.get("prompt_tokens").and_then(|v| v.as_u64()).unwrap_or(0);
        let reused = live.get("reused").and_then(|v| v.as_u64()).unwrap_or(0);
        cached = reused.min(p);
        if state_str == "generating" {
            reading = p.saturating_sub(cached);
            answer = live.get("generated").and_then(|v| v.as_u64()).unwrap_or(0);
        } else {
            let prompt_read = live.get("prompt_read").and_then(|v| v.as_u64()).unwrap_or(0);
            reading = prompt_read.saturating_sub(cached).min(p.saturating_sub(cached));
        }
    } else if state_str == "idle"
        && let Some(l) = last {
            let eng_gen = eng.get("gen").and_then(|v| v.as_u64());
            let last_gen = l.get("gen").and_then(|v| v.as_u64());
            let same_gen = match (eng_gen, last_gen) {
                (Some(eg), Some(lg)) => eg == lg,
                _ => true,
            };
            if same_gen {
                let lp = l.get("prompt_tokens").and_then(|v| v.as_u64()).unwrap_or(0);
                let lo = l.get("output_tokens").and_then(|v| v.as_u64()).unwrap_or(0);
                cached = lp.saturating_add(lo);
            }
        }

    let used = cached.saturating_add(reading).saturating_add(answer);
    let free = ctx.saturating_sub(used);
    let pct = (((used as f64 / ctx as f64).min(1.0)) * 100.0).round() as u64;
    Some(json!({
        "source": "strata-metrics",
        "state": state_str,
        "max_context": ctx,
        "used": used,
        "pct": pct,
        "cached": cached,
        "reading": reading,
        "answer": answer,
        "free": free
    }))
}

pub(super) async fn api_slots(
    State(state): State<Arc<AppState>>,
    Query(q): Query<HashMap<String, String>>,
) -> Json<Value> {
    let fresh = q.get("fresh").map(|v| v == "1" || v == "true").unwrap_or(false);
    let active_stream_sessions: Vec<String> = state
        .active_streams
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .filter_map(|(sid, job)| {
            let is_done = job.inner.lock().map(|g| g.done).unwrap_or(true);
            if !is_done { Some(sid.clone()) } else { None }
        })
        .collect();
    let (bg_jobs_running, bg_recall_seq, bg_jobs_list) = crate::server::bg_jobs::bg_telemetry_snapshot();
    let strata_port = state.paths.strata_port;
    let llama_port = state.paths.llama_port;
    let qwen_yaml = state.paths.qwen_yaml.clone();
    let (strata_up, llama_up, ctx_size) = tokio::task::spawn_blocking(move || {
        let su = port_open(strata_port);
        let lu = port_open(llama_port);
        let ctx = if su {
            read_active_model_from_yaml(&qwen_yaml).2
        } else {
            0
        };
        (su, lu, ctx)
    })
    .await
    .unwrap_or((false, false, 0));
    if strata_up {
        // Her iki kaynağı paralel çek: 18500/metrics gerçek context_fill verir, 47831/api/monitor kabuk yedeğidir.
        let (mon_opt, metrics_opt) = tokio::join!(
            fetch_strata_monitor_json_fresh(&state.http, strata_port, fresh),
            fetch_strata_metrics_json(&state.http, strata_port, fresh),
        );

        // Gerçek Strata motoru (/metrics) yanıt verdiyse birebir Strata Monitor formülüyle dön.
        if let Some(m) = metrics_opt {
            let live = m.get("live").unwrap_or(&Value::Null);
            let totals = m.get("totals").unwrap_or(&Value::Null);
            let last = m
                .get("requests")
                .and_then(|r| r.as_array())
                .and_then(|a| a.first())
                .or_else(|| m.get("last"))
                .unwrap_or(&Value::Null);

            let state_str = live.get("state").and_then(|v| v.as_str()).unwrap_or("idle");
            let phase_str = live.get("phase").and_then(|v| v.as_str()).unwrap_or("");
            let is_read = state_str == "reading";
            let is_gen = state_str == "generating" && phase_str != "generating an image";
            let queued = live.get("queued").and_then(|v| v.as_u64()).unwrap_or(0);
            let phase = if is_read {
                "reading"
            } else if is_gen {
                "writing"
            } else {
                "idle"
            };

            let last_dec = last
                .get("output_tokens")
                .and_then(|v| v.as_u64())
                .filter(|&n| n > 1)
                .and_then(|_| {
                    last.get("decode_tok_s")
                        .and_then(|v| v.as_f64())
                        .filter(|&x| x.is_finite() && x > 0.0)
                });
            // Tek kaynak kuralı: aktif istekte önceki isteğin veya ömür boyu ortalamanın hızı ASLA gösterilmez.
            let speed = if is_gen {
                live.get("tok_s")
                    .and_then(|v| v.as_f64())
                    .filter(|&x| x.is_finite() && x > 0.0)
                    .or_else(|| live.get("tok_s_mean").and_then(|v| v.as_f64()).filter(|&x| x.is_finite() && x > 0.0))
            } else if is_read {
                None
            } else {
                last_dec
            }
            .unwrap_or(0.0);

            let last_pre = strata_prefill_of(last);
            let prefill = if is_read || is_gen {
                live.get("prefill_tok_s")
                    .or_else(|| live.get("prefill_tok_s_mean"))
                    .and_then(|v| v.as_f64())
                    .filter(|&x| x.is_finite() && x > 0.0)
            } else {
                last_pre
            }
            .unwrap_or(0.0);

            let ctx_fill = compute_strata_context_fill(&m);
            let cf_used = ctx_fill.as_ref().and_then(|c| c.get("used")).and_then(|v| v.as_u64()).unwrap_or(0);
            let cf_cached = ctx_fill.as_ref().and_then(|c| c.get("cached")).and_then(|v| v.as_u64()).unwrap_or(0);
            let cf_reading = ctx_fill.as_ref().and_then(|c| c.get("reading")).and_then(|v| v.as_u64()).unwrap_or(0);
            let cf_answer = ctx_fill.as_ref().and_then(|c| c.get("answer")).and_then(|v| v.as_u64()).unwrap_or(0);
            let cf_max = ctx_fill.as_ref().and_then(|c| c.get("max_context")).and_then(|v| v.as_u64()).unwrap_or(0);

            let prompt_tokens = if is_read || is_gen {
                live.get("prompt_tokens").and_then(|v| v.as_u64()).unwrap_or(0)
            } else {
                last.get("prompt_tokens").and_then(|v| v.as_u64()).unwrap_or(0)
            };
            let turn_cached = if is_read || is_gen {
                cf_cached
            } else {
                last.get("reused").and_then(|v| v.as_u64()).unwrap_or(0).min(prompt_tokens)
            };
            let turn_output = if is_gen {
                cf_answer
            } else if is_read {
                0
            } else {
                last.get("output_tokens").and_then(|v| v.as_u64()).unwrap_or(0)
            };
            let cache_hit_pct = if prompt_tokens > 0 {
                (((turn_cached as f64 / prompt_tokens as f64).min(1.0)) * 100.0).round() as u64
            } else {
                0
            };
            let prompt_read = live
                .get("prompt_read")
                .and_then(|v| v.as_u64())
                .unwrap_or(cf_cached.saturating_add(cf_reading));
            let prompt_total = live
                .get("prompt_total")
                .and_then(|v| v.as_u64())
                .unwrap_or(prompt_tokens);

            let t_pt = totals.get("prompt_tokens").and_then(|v| v.as_f64()).unwrap_or(0.0);
            let t_reused = totals.get("reused").and_then(|v| v.as_f64()).unwrap_or(0.0);
            let t_ps = totals.get("prompt_ms").and_then(|v| v.as_f64()).unwrap_or(0.0) / 1000.0;
            let t_ot = totals.get("output_tokens").and_then(|v| v.as_f64()).unwrap_or(0.0);
            let t_ds = totals.get("decode_ms").and_then(|v| v.as_f64()).unwrap_or(0.0) / 1000.0;

            let max_ctx = if cf_max > 0 { cf_max } else { ctx_size };

            let new_prompt_tokens = prompt_tokens.saturating_sub(turn_cached);
            let read_done_tokens = if is_read {
                cf_reading.min(new_prompt_tokens)
            } else if is_gen {
                new_prompt_tokens
            } else {
                0
            };
            let read_remaining_tokens = if is_read {
                new_prompt_tokens.saturating_sub(read_done_tokens)
            } else {
                0
            };
            let read_pct = if is_read && new_prompt_tokens > 0 {
                (((read_done_tokens as f64 / new_prompt_tokens as f64).min(1.0)) * 100.0).round() as u64
            } else if is_gen {
                100
            } else {
                0
            };
            let read_eta_s = if is_read && prefill > 0.0 && read_remaining_tokens > 0 {
                ((read_remaining_tokens as f64 / prefill) * 10.0).round() / 10.0
            } else {
                0.0
            };

            return Json(json!({
                "ok": true,
                "backend": "strata",
                "strata_running": true,
                "llama_running": llama_up,
                "slots": [],
                "is_processing": is_read || is_gen || queued > 0,
                "phase": phase,
                "n_ctx": max_ctx,
                "n_past": cf_used,
                "n_prompt_tokens": prompt_tokens,
                "n_prompt_tokens_cache": turn_cached,
                "n_prompt_tokens_processed": prompt_read,
                "n_decoded": turn_output,
                "context_fill": ctx_fill,
                "strata_turn": {
                    "source": "strata-metrics",
                    "state": state_str,
                    "prompt_tokens": prompt_tokens,
                    "cached_tokens": turn_cached,
                    "new_prompt_tokens": new_prompt_tokens,
                    "read_done_tokens": read_done_tokens,
                    "read_remaining_tokens": read_remaining_tokens,
                    "read_pct": read_pct,
                    "read_eta_s": read_eta_s,
                    "output_tokens": turn_output,
                    "cache_hit_pct": cache_hit_pct,
                    "read_tps": prefill,
                    "write_tps": speed
                },
                "metrics": {
                    "prompt_tokens_total": (t_pt - t_reused).max(0.0),
                    "prompt_tokens_cached_total": t_reused,
                    "prompt_seconds_total": t_ps,
                    "tokens_predicted_total": t_ot,
                    "tokens_predicted_seconds_total": t_ds
                },
                "log_metrics": {
                    "read_tps": prefill,
                    "write_tps": speed,
                    "write_tps_3s": speed,
                    "n_gen": turn_output
                },
                "strata_live": {
                    "state": state_str,
                    "tok_s": live.get("tok_s"),
                    "tok_s_mean": live.get("tok_s_mean"),
                    "prefill_tok_s_mean": live.get("prefill_tok_s_mean"),
                    "prompt_tokens": prompt_tokens,
                    "prompt_done": prompt_read,
                    "prompt_read": prompt_read,
                    "prompt_total": prompt_total,
                    "reused": turn_cached,
                    "generated": turn_output,
                    "elapsed_s": live.get("elapsed_s")
                },
                "strata_last": {
                    "id": last.get("id"),
                    "duration_s": last.get("duration_s"),
                    "prompt_tokens": last.get("prompt_tokens"),
                    "reused": last.get("reused"),
                    "output_tokens": last.get("output_tokens"),
                    "decode_tok_s": last.get("decode_tok_s"),
                    "prompt_ms": last.get("prompt_ms"),
                    "decode_ms": last.get("decode_ms"),
                    "prefill_tok_s": last_pre,
                    "hit_rate": last.get("hit_rate")
                },
                "active_stream_sessions": active_stream_sessions,
                "bg_jobs_running": bg_jobs_running,
                "bg_recall_seq": bg_recall_seq,
                "bg_jobs": bg_jobs_list
            }));
        }

        if let Some(m) = mon_opt {
            let (lm_active, lm_phase, lm_read_tps, lm_write_tps, lm_out_tok, lm_in_tok) = {
                let lm = state.live_metrics.lock().unwrap_or_else(|e| e.into_inner());
                (
                    lm.active,
                    lm.phase.clone(),
                    lm.prompt_tps,
                    lm.decode_tps,
                    lm.output_tokens,
                    lm.prompt_tokens,
                )
            };
            let reqs = m.get("requests").and_then(|v| v.as_array());
            let has_active_req = reqs
                .map(|arr| {
                    arr.iter().any(|r| {
                        matches!(
                            r.get("state").and_then(|s| s.as_str()),
                            Some("generating" | "queued" | "reading" | "prefill")
                        )
                    })
                })
                .unwrap_or(false);
            let phase_raw = m.get("phase").and_then(|v| v.as_str()).unwrap_or("idle");
            let is_read = matches!(phase_raw, "reading" | "prefill" | "prefilling" | "prompt");
            let is_gen = matches!(phase_raw, "generating" | "thinking" | "writing" | "decoding");
            let running = m.pointer("/queue/running").and_then(|v| v.as_u64()).unwrap_or(0);
            let waiting = m.pointer("/queue/waiting").and_then(|v| v.as_u64()).unwrap_or(0);
            let is_processing =
                is_read || is_gen || running > 0 || waiting > 0 || lm_active > 0 || has_active_req;
            let phase = if is_read {
                "reading"
            } else if is_gen {
                "writing"
            } else if lm_active > 0 && (lm_phase == "reading" || lm_phase == "writing") {
                if lm_phase == "reading" { "reading" } else { "writing" }
            } else if has_active_req {
                "writing"
            } else {
                "idle"
            };
            let last_done = reqs.and_then(|arr| {
                arr.iter()
                    .find(|r| r.get("state").and_then(|s| s.as_str()) == Some("done"))
                    .or_else(|| arr.first())
            });

            let live_write = m
                .get("outputTps")
                .and_then(|v| v.as_f64())
                .filter(|&x| x.is_finite() && x > 0.0)
                .or_else(|| (lm_active > 0 && lm_write_tps.is_finite() && lm_write_tps > 0.0).then_some(lm_write_tps));
            let live_read = m
                .get("promptTps")
                .and_then(|v| v.as_f64())
                .filter(|&x| x.is_finite() && x > 0.0)
                .or_else(|| (lm_active > 0 && lm_read_tps.is_finite() && lm_read_tps > 0.0).then_some(lm_read_tps));
            let last_write = last_done
                .and_then(|r| r.get("tps"))
                .and_then(|v| v.as_f64())
                .filter(|&x| x.is_finite() && x > 0.0);
            let last_read = last_done
                .and_then(|r| r.get("promptTps"))
                .and_then(|v| v.as_f64())
                .filter(|&x| x.is_finite() && x > 0.0);

            let is_live_turn = lm_active > 0 || has_active_req;
            let speed = if is_live_turn {
                live_write
            } else {
                last_write.or(live_write)
            }
            .unwrap_or(0.0);
            let prefill = if is_live_turn {
                live_read
            } else {
                last_read.or(live_read)
            }
            .unwrap_or(0.0);

            let prompt_done = m.pointer("/prompt/done").and_then(|v| v.as_u64()).unwrap_or(0);
            let context_used = m
                .pointer("/context/usedTokens")
                .and_then(|v| v.as_u64())
                .filter(|&x| x > 0);
            let prompt_only = m
                .pointer("/prompt/total")
                .and_then(|v| v.as_u64())
                .filter(|&x| x > 0)
                .or_else(|| if is_live_turn { None } else { last_done.and_then(|r| r.get("tokensIn")).and_then(|v| v.as_u64()) })
                .unwrap_or(0);
            let prompt_total = if prompt_only > 0 {
                prompt_only
            } else if lm_active > 0 && lm_in_tok > 0 {
                lm_in_tok
            } else {
                context_used.unwrap_or(0)
            };
            let generated = m
                .pointer("/generation/done")
                .and_then(|v| v.as_u64())
                .filter(|&x| x > 0)
                .or_else(|| if is_live_turn { Some(lm_out_tok) } else { last_done.and_then(|r| r.get("tokensOut")).and_then(|v| v.as_u64()) })
                .unwrap_or(0);
            let n_past = match context_used {
                Some(used) => used,
                None => prompt_total.saturating_add(generated),
            };
            let mon_ctx = m
                .pointer("/context/maxTokens")
                .and_then(|v| v.as_u64())
                .unwrap_or(0);
            let model_ctx = fetch_strata_loaded_ctx(&state.http, strata_port)
                .await
                .unwrap_or(0);
            let max_ctx = if model_ctx > 0 && mon_ctx > 0 {
                mon_ctx.min(model_ctx)
            } else if mon_ctx > 0 {
                mon_ctx
            } else if model_ctx > 0 {
                model_ctx
            } else {
                ctx_size
            };

            let cached_tokens = m
                .pointer("/prompt/cached")
                .or_else(|| m.pointer("/prompt/reused"))
                .or_else(|| m.pointer("/context/cachedTokens"))
                .and_then(|v| v.as_u64())
                .or_else(|| {
                    last_done
                        .and_then(|r| r.get("cachedTokens").or_else(|| r.get("reused")))
                        .and_then(|v| v.as_u64())
                })
                .unwrap_or(0);
            let mut hit_rate = last_done
                .and_then(|r| r.get("hitRate").or_else(|| r.get("hit_rate")))
                .and_then(|v| v.as_f64());
            if hit_rate.is_none() && prompt_total > 0 && cached_tokens > 0 {
                hit_rate = Some((cached_tokens as f64 / prompt_total as f64).min(1.0));
            }

            return Json(json!({
                "ok": true,
                "backend": "strata",
                "strata_running": true,
                "llama_running": llama_up,
                "slots": [],
                "is_processing": is_processing,
                "phase": phase,
                "n_ctx": max_ctx,
                "n_past": n_past,
                "n_prompt_tokens": prompt_total,
                "n_prompt_tokens_cache": cached_tokens,
                "n_prompt_tokens_processed": if prompt_done > 0 { prompt_done } else { prompt_total.saturating_sub(cached_tokens) },
                "n_decoded": generated,
                "metrics": Value::Null,
                "log_metrics": {
                    "read_tps": prefill,
                    "write_tps": speed,
                    "write_tps_3s": speed,
                    "n_gen": generated
                },
                "strata_live": {
                    "state": phase_raw,
                    "tok_s": live_write,
                    "prefill_tok_s": live_read,
                    "prompt_done": prompt_done,
                    "prompt_total": prompt_total,
                    "reused": cached_tokens,
                    "generated": generated
                },
                "strata_last": {
                    "id": last_done.and_then(|r| r.get("id")),
                    "duration_ms": last_done.and_then(|r| r.get("durationMs")),
                    "prompt_tokens": last_done.and_then(|r| r.get("tokensIn")),
                    "reused": cached_tokens,
                    "hit_rate": hit_rate,
                    "output_tokens": last_done.and_then(|r| r.get("tokensOut")),
                    "decode_tok_s": last_write,
                    "prefill_tok_s": last_read
                },
                "active_stream_sessions": active_stream_sessions,
                "bg_jobs_running": bg_jobs_running,
                "bg_recall_seq": bg_recall_seq,
                "bg_jobs": bg_jobs_list
            }));
        }

        let lm = state.live_metrics.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let metrics_val = json!({
            "prompt_tokens_total": lm.prompt_tokens as f64,
            "prompt_tokens_cached_total": 0.0,
            "prompt_seconds_total": lm.prompt_ms / 1000.0,
            "tokens_predicted_total": lm.output_tokens as f64,
            "tokens_predicted_seconds_total": lm.decode_ms / 1000.0
        });
        let log_metrics = json!({
            "read_tps": lm.prompt_tps,
            "write_tps": lm.decode_tps,
            "write_tps_3s": lm.decode_tps,
            "n_gen": lm.output_tokens
        });
        return Json(json!({
            "ok": true,
            "backend": "strata",
            "strata_running": true,
            "llama_running": llama_up,
            "slots": [],
            "is_processing": lm.active > 0,
            "phase": lm.phase,
            "n_ctx": ctx_size,
            "n_past": lm.prompt_tokens.saturating_add(lm.output_tokens),
            "n_prompt_tokens": lm.prompt_tokens,
            "n_prompt_tokens_cache": 0,
            "n_prompt_tokens_processed": lm.prompt_tokens,
            "n_decoded": lm.output_tokens,
            "metrics": metrics_val,
            "log_metrics": log_metrics,
            "active_stream_sessions": active_stream_sessions,
            "bg_jobs_running": bg_jobs_running,
            "bg_recall_seq": bg_recall_seq,
            "bg_jobs": bg_jobs_list
        }));
    }
    if !llama_up {
        return Json(json!({
            "ok": false,
            "llama_running": false,
            "strata_running": false,
            "slots": [],
            "is_processing": false,
            "phase": "idle",
            "n_ctx": 0,
            "n_past": 0,
            "n_prompt_tokens": 0,
            "n_prompt_tokens_cache": 0,
            "n_prompt_tokens_processed": 0,
            "n_decoded": 0,
            "metrics": Value::Null,
            "log_metrics": Value::Null,
            "active_stream_sessions": active_stream_sessions,
            "bg_jobs_running": bg_jobs_running,
            "bg_recall_seq": bg_recall_seq,
            "bg_jobs": bg_jobs_list
        }));
    }
    let worker_port = find_llama_worker_port(&state.paths.logs_dir);
    let target_base = match worker_port {
        Some(p) => format!("http://127.0.0.1:{p}"),
        None => state.paths.llama_base(),
    };
    let req_slots = state
        .http
        .get(format!("{target_base}/slots"))
        .timeout(Duration::from_millis(800))
        .send();
    let req_metrics = state
        .http
        .get(format!("{target_base}/metrics"))
        .timeout(Duration::from_millis(800))
        .send();
    let (slots_res, metrics_res) = tokio::join!(req_slots, req_metrics);

    let slots = match slots_res {
        Ok(r) if r.status().is_success() => r.json::<Value>().await.unwrap_or(json!([])),
        _ => json!([]),
    };
    let log_metrics = parse_tail_llama_out_log(&state.paths.logs_dir);

    let first_slot = slots.as_array().and_then(|arr| {
        arr.iter()
            .find(|s| s.get("is_processing").and_then(|v| v.as_bool()).unwrap_or(false))
            .or_else(|| {
                arr.iter().max_by_key(|s| {
                    s.get("n_past").and_then(|v| v.as_u64()).unwrap_or(0)
                })
            })
            .or_else(|| arr.first())
    });
    let is_processing = first_slot
        .and_then(|s| s.get("is_processing"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let n_ctx = first_slot
        .and_then(|s| s.get("n_ctx"))
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    let n_past = first_slot
        .and_then(|s| s.get("n_past"))
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    let n_prompt_tokens = first_slot
        .and_then(|s| s.get("n_prompt_tokens").or_else(|| s.get("n_prompt_tokens_total")))
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    let n_prompt_tokens_cache = first_slot
        .and_then(|s| s.get("n_prompt_tokens_cache"))
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    let n_prompt_tokens_processed = first_slot
        .and_then(|s| s.get("n_prompt_tokens_processed"))
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    let n_decoded = first_slot
        .and_then(|s| {
            s.get("n_decoded")
                .and_then(|v| v.as_u64())
                .filter(|&n| n > 0)
                .or_else(|| {
                    s.get("next_token")
                        .and_then(|nt| nt.as_array())
                        .and_then(|arr| arr.first())
                        .and_then(|item| item.get("n_decoded"))
                        .and_then(|v| v.as_u64())
                })
        })
        .unwrap_or_else(|| {
            if is_processing {
                log_metrics.get("n_gen").and_then(|v| v.as_u64()).unwrap_or(0)
            } else {
                0
            }
        });

    let metrics_text = metrics_res
        .ok()
        .filter(|r| r.status().is_success());
    let mut metrics_totals: std::collections::HashMap<&'static str, f64> =
        std::collections::HashMap::new();
    if let Some(r) = metrics_text
        && let Ok(txt) = r.text().await {
            for line in txt.lines() {
                let line = line.trim();
                if line.starts_with('#') || line.is_empty() {
                    continue;
                }
                let metric_name = line
                    .split(|c: char| c.is_whitespace() || c == '{')
                    .next()
                    .unwrap_or("");
                for key in [
                    "llamacpp:prompt_tokens_total",
                    "llamacpp:prompt_tokens_cached_total",
                    "llamacpp:prompt_seconds_total",
                    "llamacpp:tokens_predicted_total",
                    "llamacpp:tokens_predicted_seconds_total",
                ] {
                    if metric_name == key
                        && let Some(val_str) = line.split_whitespace().last()
                            && let Ok(v) = val_str.parse::<f64>()
                            && v.is_finite() {
                                let short = key.strip_prefix("llamacpp:").unwrap_or(key);
                                *metrics_totals.entry(short).or_insert(0.0) += v;
                            }
                }
            }
        }
    let metrics_val = if metrics_totals.is_empty() {
        Value::Null
    } else {
        let mut metrics = Map::new();
        for (k, v) in metrics_totals {
            metrics.insert(k.to_string(), json!(v));
        }
        Value::Object(metrics)
    };
    Json(json!({
        "ok": true,
        "llama_running": true,
        "worker_port": worker_port,
        "slots": slots,
        "is_processing": is_processing,
        "n_ctx": n_ctx,
        "n_past": n_past,
        "n_prompt_tokens": n_prompt_tokens,
        "n_prompt_tokens_cache": n_prompt_tokens_cache,
        "n_prompt_tokens_processed": n_prompt_tokens_processed,
        "n_decoded": n_decoded,
        "metrics": metrics_val,
        "log_metrics": log_metrics,
        "active_stream_sessions": active_stream_sessions,
        "bg_jobs_running": bg_jobs_running,
        "bg_recall_seq": bg_recall_seq,
        "bg_jobs": bg_jobs_list
    }))
}


//! Slot durumu: Strata izleyicisi.

use super::*;

/// Strata kabuk izleyicisinden (`/api/monitor`).
#[allow(clippy::too_many_arguments)]
pub(super) async fn strata_monitor_slots(state: &AppState, m: Value, llama_up: bool, ctx_size: u64, strata_port: u16, active_stream_sessions: &[String], bg_jobs_running: usize, bg_recall_seq: u64, bg_jobs_list: &[Value]) -> Json<Value> {
    let (lm_active, lm_phase, lm_read_tps, lm_write_tps, lm_out_tok, lm_in_tok) = {
        let lm = state.live_metrics.locked();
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
    let phase = monitor_phase(is_read, is_gen, lm_active, &lm_phase, has_active_req);
    let last_done = reqs.and_then(|arr| {
        arr.iter()
            .find(|r| r.get("state").and_then(|s| s.as_str()) == Some("done"))
            .or_else(|| arr.first())
    });

    let live = LiveCounters { active: lm_active, read_tps: lm_read_tps, write_tps: lm_write_tps };
    let is_live_turn = lm_active > 0 || has_active_req;
    let Speeds { live_write, live_read, last_write, last_read, speed, prefill } = speeds(&m, &live, last_done, is_live_turn);

    let Tokens { prompt_done, prompt_total, generated, n_past, cached_tokens, hit_rate } =
        token_counts(&m, last_done, is_live_turn, (lm_active, lm_in_tok, lm_out_tok));
    let max_ctx = context_limit(state, &m, strata_port, ctx_size).await;

    Json(json!({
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
    }))
}

/// Sohbet döngüsünün kendi tuttuğu anlık ölçümler.
struct LiveCounters {
    active: u64,
    read_tps: f64,
    write_tps: f64,
}

struct Speeds {
    live_write: Option<f64>,
    live_read: Option<f64>,
    last_write: Option<f64>,
    last_read: Option<f64>,
    speed: f64,
    prefill: f64,
}

/// Süren turda anlık, boştayken son biten isteğin hızları.
fn speeds(m: &Value, live: &LiveCounters, last_done: Option<&Value>, is_live_turn: bool) -> Speeds {
    let live_write = m
        .get("outputTps")
        .and_then(|v| v.as_f64())
        .filter(|&x| x.is_finite() && x > 0.0)
        .or_else(|| (live.active > 0 && live.write_tps.is_finite() && live.write_tps > 0.0).then_some(live.write_tps));
    let live_read = m
        .get("promptTps")
        .and_then(|v| v.as_f64())
        .filter(|&x| x.is_finite() && x > 0.0)
        .or_else(|| (live.active > 0 && live.read_tps.is_finite() && live.read_tps > 0.0).then_some(live.read_tps));
    let last_write = last_done
        .and_then(|r| r.get("tps"))
        .and_then(|v| v.as_f64())
        .filter(|&x| x.is_finite() && x > 0.0);
    let last_read = last_done
        .and_then(|r| r.get("promptTps"))
        .and_then(|v| v.as_f64())
        .filter(|&x| x.is_finite() && x > 0.0);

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

    Speeds { live_write, live_read, last_write, last_read, speed, prefill }
}

struct Tokens {
    prompt_done: u64,
    prompt_total: u64,
    generated: u64,
    n_past: u64,
    cached_tokens: u64,
    hit_rate: Option<f64>,
}

/// Okunan, üretilen ve önbellekten gelen belirteç sayıları.
fn token_counts(m: &Value, last_done: Option<&Value>, is_live_turn: bool, (lm_active, lm_in_tok, lm_out_tok): (u64, u64, u64)) -> Tokens {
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

    Tokens { prompt_done, prompt_total, generated, n_past, cached_tokens, hit_rate }
}

/// İzleyicinin ve yüklü modelin bildirdiği bağlamın küçüğü; ikisi de yoksa ayardaki.
async fn context_limit(state: &AppState, m: &Value, strata_port: u16, ctx_size: u64) -> u64 {
    let mon_ctx = m
        .pointer("/context/maxTokens")
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    let model_ctx = fetch_strata_loaded_ctx(&state.http, strata_port)
        .await
        .unwrap_or(0);
    if model_ctx > 0 && mon_ctx > 0 {
        mon_ctx.min(model_ctx)
    } else if mon_ctx > 0 {
        mon_ctx
    } else if model_ctx > 0 {
        model_ctx
    } else {
        ctx_size
    }
}

/// Panelde gösterilen evre; motor söylemiyorsa akışın kendi sayacına bakılır.
fn monitor_phase(is_read: bool, is_gen: bool, lm_active: u64, lm_phase: &str, has_active_req: bool) -> &'static str {
    if is_read {
        "reading"
    } else if is_gen {
        "writing"
    } else if lm_active > 0 && (lm_phase == "reading" || lm_phase == "writing") {
        if lm_phase == "reading" { "reading" } else { "writing" }
    } else if has_active_req {
        "writing"
    } else {
        "idle"
    }
}

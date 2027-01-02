//! Slot durumu: Strata /metrics.

use super::*;

/// Strata'nın `/metrics` ölçümünden (birebir Strata Monitor formülü).
pub(super) fn strata_metrics_slots(m: Value, llama_up: bool, ctx_size: u64, active_stream_sessions: &[String], bg_jobs_running: usize, bg_recall_seq: u64, bg_jobs_list: &[Value]) -> Json<Value> {
    let live = m.get("live").unwrap_or(&Value::Null);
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

    let (speed, prefill, last_pre) = current_speeds(live, last, is_read, is_gen);

    let ctx_fill = compute_strata_context_fill(&m);
    let TurnTokens { used: cf_used, cached: cf_cached, reading: cf_reading, max: cf_max, prompt: prompt_tokens, turn_cached, turn_output, cache_hit_pct } = turn_tokens(ctx_fill.as_ref(), live, last, is_read, is_gen);
    let prompt_read = live
        .get("prompt_read")
        .and_then(|v| v.as_u64())
        .unwrap_or(cf_cached.saturating_add(cf_reading));
    let prompt_total = live
        .get("prompt_total")
        .and_then(|v| v.as_u64())
        .unwrap_or(prompt_tokens);

    let max_ctx = if cf_max > 0 { cf_max } else { ctx_size };

    let reading = read_progress(prompt_tokens.saturating_sub(turn_cached), cf_reading, prefill, is_read, is_gen);

    Json(json!({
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
            "new_prompt_tokens": reading.fresh,
            "read_done_tokens": reading.done,
            "read_remaining_tokens": reading.remaining,
            "read_pct": reading.pct,
            "read_eta_s": reading.eta_s,
            "output_tokens": turn_output,
            "cache_hit_pct": cache_hit_pct,
            "read_tps": prefill,
            "write_tps": speed
        },
        "metrics": lifetime_metrics(m.get("totals").unwrap_or(&Value::Null)),
        "log_metrics": {
            "read_tps": prefill,
            "write_tps": speed,
            "write_tps_3s": speed,
            "n_gen": turn_output
        },
        "strata_live": live_block(live, state_str, prompt_tokens, turn_cached, prompt_read, prompt_total, turn_output),
        "strata_last": last_request(last, last_pre),
        "active_stream_sessions": active_stream_sessions,
        "bg_jobs_running": bg_jobs_running,
        "bg_recall_seq": bg_recall_seq,
        "bg_jobs": bg_jobs_list
    }))
}

struct TurnTokens {
    used: u64,
    cached: u64,
    reading: u64,
    max: u64,
    prompt: u64,
    turn_cached: u64,
    turn_output: u64,
    cache_hit_pct: u64,
}

fn turn_tokens(ctx_fill: Option<&Value>, live: &Value, last: &Value, is_read: bool, is_gen: bool) -> TurnTokens {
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
    TurnTokens { used: cf_used, cached: cf_cached, reading: cf_reading, max: cf_max, prompt: prompt_tokens, turn_cached, turn_output, cache_hit_pct }
}

fn live_block(live: &Value, state_str: &str, prompt_tokens: u64, turn_cached: u64, prompt_read: u64, prompt_total: u64, turn_output: u64) -> Value {
    json!({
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
    })
}

/// Anlık yazma ve okuma hızı; boştayken son isteğinki. (yazma, okuma, son isteğin okuma hızı)
fn current_speeds(live: &Value, last: &Value, is_read: bool, is_gen: bool) -> (f64, f64, Option<f64>) {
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

    (speed, prefill, last_pre)
}

/// İstemin yeni kısmının ne kadarının okunduğu.
struct ReadProgress {
    fresh: u64,
    done: u64,
    remaining: u64,
    pct: u64,
    eta_s: f64,
}

fn read_progress(new_prompt_tokens: u64, cf_reading: u64, prefill: f64, is_read: bool, is_gen: bool) -> ReadProgress {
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

    ReadProgress { fresh: new_prompt_tokens, done: read_done_tokens, remaining: read_remaining_tokens, pct: read_pct, eta_s: read_eta_s }
}

/// Motor açıldığından beri biriken toplamlar.
fn lifetime_metrics(totals: &Value) -> Value {
    let t_pt = totals.get("prompt_tokens").and_then(|v| v.as_f64()).unwrap_or(0.0);
    let t_reused = totals.get("reused").and_then(|v| v.as_f64()).unwrap_or(0.0);
    let t_ps = totals.get("prompt_ms").and_then(|v| v.as_f64()).unwrap_or(0.0) / 1000.0;
    let t_ot = totals.get("output_tokens").and_then(|v| v.as_f64()).unwrap_or(0.0);
    let t_ds = totals.get("decode_ms").and_then(|v| v.as_f64()).unwrap_or(0.0) / 1000.0;

    json!({
        "prompt_tokens_total": (t_pt - t_reused).max(0.0),
        "prompt_tokens_cached_total": t_reused,
        "prompt_seconds_total": t_ps,
        "tokens_predicted_total": t_ot,
        "tokens_predicted_seconds_total": t_ds
    })
}

/// Son biten isteğin özeti.
fn last_request(last: &Value, last_pre: Option<f64>) -> Value {
    json!({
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
    })
}

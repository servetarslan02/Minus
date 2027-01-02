//! Turun belirteç ve hız ölçümünü toplar, arayüze bildirir.

use super::*;

/// Son yanıt için ölçülen belirteçler.
#[derive(Clone, Copy)]
pub(super) struct Usage {
    pub input: u64,
    pub output: u64,
}

pub(super) async fn report(c: &TurnCtx, s: &mut TurnState, local_turn_guard: Option<tokio::sync::OwnedMutexGuard<()>>) -> Usage {
    let push = |b: Bytes| push_sse_event(&c.job_bg, b);
let was_cancelled = c.job_bg.inner.locked().cancelled;
let mut actual_in = if s.turn_telem.prompt_tokens > 0 { s.turn_telem.prompt_tokens } else { c.p_tok };
let mut actual_out = if s.turn_telem.completion_tokens > 0 { s.turn_telem.completion_tokens } else { s.total_gen_tok };
let mut actual_cached = s.turn_telem.cached_tokens;
let concurrent_active = c.state_bg
    .active_streams
    .locked()
    .values()
    .filter(|j| !j.inner.lock().map(|g| g.done).unwrap_or(true))
    .count();
let (strata_read_tps, strata_write_tps) = if c.use_strata && !was_cancelled && concurrent_active <= 1 {
    let mut found = (0.0_f64, 0.0_f64);
    // Tek kaynak: doğrudan Strata motorunun /metrics (18500) ucundan tamamlanan son isteği (requests[0]) oku (maks ~300ms kuyruk gecikmesi).
    // Eşzamanlı başka aktif akış varsa veya token sayıları aşırı sapıyorsa başka isteğin metriğiyle ezme.
    for attempt in 0..4 {
        if attempt > 0 {
            tokio::time::sleep(Duration::from_millis(75)).await;
        }
        if let Some(sm) = fetch_strata_metrics_json(&c.state_bg.http, c.state_bg.paths.strata_port, true).await {
            let live_state = sm.pointer("/live/state").and_then(|v| v.as_str()).unwrap_or("");
            if matches!(live_state, "reading" | "generating") && attempt < 3 {
                continue;
            }
            if let Some(last) = sm.get("requests").and_then(|r| r.as_array()).and_then(|a| a.first()) {
                let pt_opt = last.get("prompt_tokens").and_then(|v| v.as_u64()).filter(|&n| n > 0);
                let ot_opt = last.get("output_tokens").and_then(|v| v.as_u64()).filter(|&n| n > 0);
                let pt_mismatch = match (s.turn_telem.prompt_tokens, pt_opt) {
                    (t, Some(m)) if t > 0 => {
                        let diff = t.abs_diff(m);
                        diff > 64 && diff.saturating_mul(2) > t.max(m)
                    }
                    _ => false,
                };
                let ot_mismatch = match (s.turn_telem.completion_tokens, ot_opt) {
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
drop(local_turn_guard);
let final_ctx_len = actual_in.saturating_add(actual_out);
let st_end = c.state_bg.clone();
let sid_end = c.sid_bg.clone();
let _ = tokio::task::spawn_blocking(move || {
    persist_session_context_len(&st_end, &sid_end, final_ctx_len, None);
})
.await;
if strata_write_tps > 0.0 {
    s.turn_telem.decode_tps = strata_write_tps;
}

let ev_usage = json!({
    "type": "token_usage",
    "usage": {
        "input_tokens": actual_in,
        "output_tokens": actual_out,
        "context_length": final_ctx_len,
        "context_limit": c.ctx_size,
        "prompt_tps": strata_read_tps,
        "decode_tps": if c.use_strata { strata_write_tps } else { s.turn_telem.decode_tps },
        "last_message": {
            "cached_input_tokens": actual_cached
        }
    }
});
push(Bytes::from(minus_core::sse_data(&ev_usage)));
    Usage { input: actual_in, output: actual_out }
}

//! Slot durumu: Minus sayaçları.

use super::*;

/// Strata yanıt vermezse Minus'un kendi tur sayaçlarından.
pub(super) fn strata_counter_slots(state: &AppState, llama_up: bool, ctx_size: u64, active_stream_sessions: &[String], bg_jobs_running: usize, bg_recall_seq: u64, bg_jobs_list: &[Value]) -> Json<Value> {
    let lm = state.live_metrics.locked().clone();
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
    Json(json!({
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
    }))
}

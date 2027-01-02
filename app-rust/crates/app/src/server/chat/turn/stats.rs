//! Biten turu izleme ve istatistik kayıtlarına yazar.

use super::*;

pub(super) async fn record(c: &TurnCtx, s: &mut TurnState) {
let stat_rec = TurnStatRecord {
    session_id: c.sid_bg.clone(),
    model: c.request_model.clone(),
    backend: if c.use_strata { "strata".into() } else { "llama.cpp".into() },
    prompt_tokens: if s.turn_telem.prompt_tokens > 0 { s.turn_telem.prompt_tokens } else { c.p_tok },
    cached_tokens: s.turn_telem.cached_tokens,
    completion_tokens: if s.turn_telem.completion_tokens > 0 { s.turn_telem.completion_tokens } else { s.total_gen_tok },
    ttft_ms: s.turn_telem.ttft_ms,
    decode_tps: s.turn_telem.decode_tps,
    cache_hit_pct: s.turn_telem.cache_hit_pct(),
    tool_calls: s.total_tool_calls,
    tool_healed: s.total_tool_healed,
    tool_errors: s.total_tool_errors,
    client: "minus-ui".into(),
};
crate::v4::proxy::global_api_monitor().record(minus_proxy::ApiTraceEntry {
    id: format!("chat_{}", now_ms()),
    ts_ms: now_ms(),
    protocol: "native_chat".into(),
    endpoint: format!("/api/sessions/{}/send", c.sid_bg),
    client: "minus-ui".into(),
    model: c.request_model.clone(),
    status: if s.had_stream_error { 502 } else { 200 },
    prompt_tokens: stat_rec.prompt_tokens,
    cached_tokens: stat_rec.cached_tokens,
    completion_tokens: stat_rec.completion_tokens,
    cache_hit_pct: stat_rec.cache_hit_pct,
    ttft_ms: stat_rec.ttft_ms,
    duration_ms: c.turn_start.elapsed().as_millis() as u64,
    healed_tools: s.total_tool_healed,
    error: if s.had_stream_error {
        Some(s.last_stream_error.take().unwrap_or_else(|| "stream_failed".into()))
    } else {
        None
    },
    replay_payload: None,
});
let stats_dir = c.state_bg.paths.data_dir.clone();
let _ = tokio::task::spawn_blocking(move || {
    if let Err(e) = ProfileStatsStore::new(&stats_dir).record(&stat_rec) {
        eprintln!("[minus] ProfileStatsStore::record hatası: {e}");
    }
})
.await;
{
    let mut lm = c.state_bg.live_metrics.locked();
    lm.active = 0;
    lm.phase = "idle".to_string();
}
}

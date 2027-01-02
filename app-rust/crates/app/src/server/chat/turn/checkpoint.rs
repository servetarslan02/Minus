//! Turun ara ve son durumunu diske yazar.

use super::*;

pub(super) async fn save_running(c: &TurnCtx, s: &TurnState, round: usize, round_prompt_tok: u64) {
let rs = c.run_store.clone();
let rid = c.run_id.clone();
let sid_cp = c.sid_bg.clone();
let mutated_list: Vec<String> = s.turn_mutated_paths
    .iter()
    .take(12)
    .map(|p| p.to_string_lossy().to_string())
    .collect();
let cp_state = json!({
    "model": c.request_model,
    "messages": s.messages.len(),
    "context_len": round_prompt_tok,
    "request": c.run_request,
    "completed_rounds": s.completed_rounds,
    "last_tool": s.last_tool_name,
    "mutated_paths": mutated_list
});
let r_u32 = round as u32;
let _ = tokio::task::spawn_blocking(move || {
    let _ = rs.save_checkpoint(&rid, &sid_cp, r_u32, "running", &cp_state);
})
.await;
}

pub(super) async fn save_final(c: &TurnCtx, s: &TurnState) {
let final_cp_status = if c.job_bg.inner.lock().map(|g| g.cancelled).unwrap_or(false) {
    "interrupted"
} else if s.had_stream_error || (s.sent_stopped && s.full_text.is_empty()) {
    "error"
} else {
    "completed"
};
{
    let rs = c.run_store.clone();
    let rid = c.run_id.clone();
    let sid_cp = c.sid_bg.clone();
    let cp_status = final_cp_status.to_string();
    let mutated_list: Vec<String> = s.turn_mutated_paths
        .iter()
        .take(12)
        .map(|p| p.to_string_lossy().to_string())
        .collect();
    let cp_state = json!({
        "model": c.request_model,
        "messages": s.messages.len(),
        "tool_calls": s.total_tool_calls,
        "request": c.run_request,
        "completed_rounds": s.completed_rounds,
        "last_tool": s.last_tool_name,
        "mutated_paths": mutated_list
    });
    let completed_rounds = s.completed_rounds;
    let _ = tokio::task::spawn_blocking(move || {
        let _ = rs.save_checkpoint(&rid, &sid_cp, completed_rounds, &cp_status, &cp_state);
    })
    .await;
}
}

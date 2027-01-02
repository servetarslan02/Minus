//! Motora bir istek gönderir; araç çalışan turda yazılan metni saklar.

use super::*;
use super::super::stream_round::StreamRoundOutcome;

/// Güncel geçmişle modelden bir yanıt akışı alır.
pub(super) async fn stream_model(c: &TurnCtx, s: &mut TurnState, allow_tools: bool, round: usize, round_prompt_tok: u64, can_retry_overflow: bool) -> StreamRoundOutcome {
    run_stream_round(
        RoundRequest {
            state_bg: &c.state_bg,
            job_bg: &c.job_bg,
            backend_base: &c.backend_base,
            request_model: &c.request_model,
            cloud_provider: c.cloud_provider.as_ref(),
            messages: &s.messages,
            tools_schema: &c.tools_schema,
            allow_tools,
            reasoning_effort_bg: &s.sent_effort,
            thinking_budget: if c.local_auto { auto_thinking_budget(&s.effective_effort) } else { None },
            max_tokens: c.max_tokens_cfg,
            round,
            round_prompt_tok,
            prev_cached_ctx: s.prev_cached_ctx,
            can_retry_overflow,
        },
        TurnProgress {
            full_text: &mut s.full_text,
            full_reasoning: &mut s.full_reasoning,
            total_gen_tok: &mut s.total_gen_tok,
            sent_stopped: &mut s.sent_stopped,
            rep_guard: &mut s.rep_guard,
            turn_telem: &mut s.turn_telem,
            sentence_buf: &mut s.sentence_buf,
            total_tool_healed: &mut s.total_tool_healed,
            total_tool_errors: &mut s.total_tool_errors,
        },
    )
    .await
}

/// Araç çalışmış bir turda yalnızca son bölümün metni ayrıca kaydedilir; ondan önce yazılıp kullanıcının gördüğü
/// metinler araç geçmişiyle birlikte saklanır.
pub(super) async fn keep_text(c: &TurnCtx, history: &mut Vec<Value>, text: &str, review_note: Option<&str>) {
    let push = |b: Bytes| push_sse_event(&c.job_bg, b);
    if text.trim().is_empty() {
        return;
    }
    let mut item = json!({ "role": "assistant", "content": text });
    if let Some(note) = review_note {
        item["self_review"] = self_review::marker(note);
    }
    history.push(item.clone());
    push(Bytes::from_static(b"data: {\"type\":\"agent_choice\",\"content\":\"\\n\\n\"}\n\n"));
    if c.user_msg_persisted_in_db {
        let (db, sid, agent, model) = (c.state_bg.paths.session_db.clone(), c.sid_bg.clone(), c.agent_name.clone(), c.active_model.clone());
        let _ = tokio::task::spawn_blocking(move || append_turn_tool_items(&db, &sid, &agent, &model, &[item])).await;
    }
}

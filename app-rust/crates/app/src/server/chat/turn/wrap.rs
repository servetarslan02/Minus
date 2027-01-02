//! Sınıra takılan turu özetletir, denetimi kapatır ve kalan cümleyi seslendirir.

use super::*;

pub(super) async fn finish(c: &TurnCtx, s: &mut TurnState) {
    let push = |b: Bytes| push_sse_event(&c.job_bg, b);
if let Some(finish_reason) = s.forced_finish.take()
    && !s.had_stream_error
    && !s.sent_stopped
    && !c.job_bg.inner.locked().cancelled
{
    let wrap_prompt = if s.review.is_some() {
        self_review::closing_note(&finish_reason)
    } else {
        format!("[SİSTEM]: {finish_reason}. Yeni araç çağırmadan şu ana kadar yaptıklarını, bulgularını ve kaldıysa kalan adımları kullanıcıya net biçimde özetle.")
    };
    append_user_message_merged(&mut s.messages, &wrap_prompt);
    let wrap_est = compaction::prompt_tokens(&s.messages, c.tools_tok, s.calibration_ratio);
    let wrap_outcome = run_stream_round(
        RoundRequest {
            state_bg: &c.state_bg,
            job_bg: &c.job_bg,
            backend_base: &c.backend_base,
            request_model: &c.request_model,
            cloud_provider: c.cloud_provider.as_ref(),
            messages: &s.messages,
            tools_schema: &c.tools_schema,
            allow_tools: false,
            reasoning_effort_bg: &s.sent_effort,
            thinking_budget: if c.local_auto { auto_thinking_budget(&s.effective_effort) } else { None },
            max_tokens: c.max_tokens_cfg,
            round: c.max_agent_rounds,
            round_prompt_tok: wrap_est,
            prev_cached_ctx: s.prev_cached_ctx,
            can_retry_overflow: false,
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
    .await;
    if !wrap_outcome.round_text.trim().is_empty() {
        s.final_round_text = wrap_outcome.round_text;
    } else if s.review.is_none() {
        let fallback_notice = format!(
            "\n\n[Uyarı: Maksimum {} ajan turu sınırına ulaşıldığı için işlem bu adımda durduruldu. Devam etmek için \"devam et\" yazabilirsin.]", c.max_agent_rounds
        );
        s.full_text.push_str(&fallback_notice);
        s.final_round_text = fallback_notice.clone();
        let ev_t = json!({ "type": "agent_choice", "content": fallback_notice });
        push(Bytes::from(minus_core::sse_data(&ev_t)));
    }
}

if let Some(r) = &s.review {
    let (tool_calls, files_changed) = s.turn_log.since(r.mark);
    let (jobs, trials) = (s.turn_log.jobs_since(r.mark), r.trial_dir.clone());
    let _ = tokio::task::spawn_blocking(move || self_review::clean_up(&jobs, trials.as_deref())).await;
    let event = json!({
        "type": "self_review",
        "phase": "finished",
        "level": r.level.name(),
        "untested_claim": s.turn_log.claim_is_empty(&s.final_round_text),
        "side_effects": s.review_changed,
        "new_files": s.turn_log.new_files_since(r.mark),
        "completed": !s.had_stream_error && !s.final_round_text.trim().is_empty() && !c.job_bg.inner.locked().cancelled,
        "tool_calls": tool_calls,
        "files_changed": files_changed,
        "output_tokens": s.total_gen_tok.saturating_sub(r.tokens_before),
        "duration_ms": r.started.elapsed().as_millis() as u64
    });
    push(Bytes::from(minus_core::sse_data(&event)));
}
if let Some(rem_sentence) = s.sentence_buf.flush() {
    let ev_s = json!({
        "type": "tts_sentence",
        "sentence": rem_sentence
    });
    push(Bytes::from(minus_core::sse_data(&ev_s)));
}
}

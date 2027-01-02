//! Model yanıtının akıbetine karar verir: yeniden dene, bitir ya da araç çalıştır.

use super::*;
use super::super::stream_round::StreamRoundOutcome;

/// Yanıttan sonra turun izleyeceği yol.
pub(super) enum Reply {
    Continue,
    Break,
    Go { text: String, calls: Vec<(String, String, Value, Option<String>)>, live_ctx: u64 },
}

pub(super) async fn judge(c: &TurnCtx, s: &mut TurnState, outcome: StreamRoundOutcome, round_prompt_tok: u64, round_raw_before_call: u64) -> Reply {
    let push = |b: Bytes| push_sse_event(&c.job_bg, b);
if let Some(loop_warn) = outcome.text_loop_warning {
    s.text_loop_nudges = s.text_loop_nudges.saturating_add(1);
    if s.text_loop_nudges <= 3 {
        keep_text(c, &mut s.db_tool_history, &outcome.round_text, None).await;
        if !outcome.round_text.trim().is_empty() {
            s.messages.push(json!({ "role": "assistant", "content": outcome.round_text }));
        }
        append_user_message_merged(&mut s.messages, &format!("[TEKRAR UYARISI]: {loop_warn}"));
        return Reply::Continue;
    } else {
        let msg = json!({ "type": "error", "error": loop_warn });
        push(Bytes::from(minus_core::sse_data(&msg)));
        s.sent_stopped = true;
        s.final_round_text = outcome.round_text;
        return Reply::Break;
    }
}
s.text_loop_nudges = 0;
// Model düşünürken bağlam tavanına (finish_reason == "length") çarpıp boş cevap + 0 araçla durduysa
// sessizce kesilmek yerine otomatik sıkıştırma + yeniden deneme tetikle.
let round_live_ctx_pre = if s.turn_telem.prompt_tokens > 0 {
    s.turn_telem.prompt_tokens.saturating_add(s.turn_telem.completion_tokens.max(s.total_gen_tok))
} else {
    round_prompt_tok.saturating_add(s.total_gen_tok)
};
let length_truncated_empty = outcome.finish_reason.as_deref() == Some("length")
    && outcome.round_text.trim().is_empty()
    && outcome.calls_to_run.is_empty()
    && (c.ctx_size == 0 || round_live_ctx_pre.saturating_mul(100) >= c.ctx_size.saturating_mul(85));
if (outcome.context_overflow || length_truncated_empty) && s.consecutive_overflow_retries < 2 {
    s.consecutive_overflow_retries = s.consecutive_overflow_retries.saturating_add(1);
    // Gerçek token yoğunluğu tahminden yüksek olduğu için kalibrasyon katsayısını güvenlik payıyla büyüt.
    s.calibration_ratio = (s.calibration_ratio * 1.25).clamp(1.15, 2.20);
    if length_truncated_empty {
        s.total_gen_tok = 0;
    }
    s.force_compact = Some(if outcome.context_overflow { "overflow_retry" } else { "length_exhausted_retry" });
    return Reply::Continue;
}
// Başarılı round tamamlandı; sonraki araç turlarında taşma olursa kurtarma yeniden çalışabilsin.
s.consecutive_overflow_retries = 0;
// Gerçek Strata/llama prompt token sayısına göre sonraki turları kalibre et
if s.turn_telem.prompt_tokens > 0 {
    s.last_real_prompt_tok = s.turn_telem.prompt_tokens;
    s.last_raw_est_with_tools = round_raw_before_call;
    let measured_ratio = (s.turn_telem.prompt_tokens as f64) / (round_raw_before_call as f64);
    if measured_ratio.is_finite() && measured_ratio > 0.2 {
        s.calibration_ratio = measured_ratio.clamp(0.75, 2.20);
    }
}
let round_live_ctx = if s.turn_telem.prompt_tokens > 0 {
    s.turn_telem.prompt_tokens.saturating_add(s.turn_telem.completion_tokens.max(s.total_gen_tok))
} else {
    round_prompt_tok.saturating_add(s.total_gen_tok)
};
if round_live_ctx > 0 {
    s.last_persisted_ctx = round_live_ctx;
    if s.turn_telem.prompt_tokens > 0 {
        s.prev_cached_ctx = round_live_ctx;
    }
    let state_m = c.state_bg.clone();
    let sid_m = c.sid_bg.clone();
    let calibration = s.calibration_ratio;
    tokio::task::spawn_blocking(move || {
        persist_session_context_len(&state_m, &sid_m, round_live_ctx, Some(calibration));
    });
}
if matches!(&outcome.error, Some(stream_round::StreamError::Failed(m)) if m == stream_round::NO_VISION_ERROR)
    && tool_runner::go_on_without_images(&c.request_model, &mut s.messages)
{
    return Reply::Continue;
}
if outcome.should_break {
    if !outcome.round_text.is_empty() {
        s.final_round_text = outcome.round_text.clone();
    }
    if let Some(error) = outcome.error {
        s.had_stream_error = true;
        s.last_stream_error = Some(error.into_message());
    }
    return Reply::Break;
}
    Reply::Go { text: outcome.round_text, calls: outcome.calls_to_run, live_ctx: round_live_ctx }
}

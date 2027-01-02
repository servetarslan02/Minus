//! İstek bağlama sığmıyorsa eski sonuçları budar ya da özetler.

use super::*;

/// Gönderilecek geçmişin belirteç tahminini döner; kullanıcı özetlemeyi durdurduysa `None`.
pub(super) async fn fit_context(c: &TurnCtx, s: &mut TurnState) -> Option<(u64, u64)> {
    let push = |b: Bytes| push_sse_event(&c.job_bg, b);
let raw_est_tok = estimate_messages_tokens(&s.messages).saturating_add(c.tools_tok);
let mut round_prompt_tok = ((raw_est_tok as f64) * s.calibration_ratio).round().max(1.0) as u64;
// Bir önceki turda motordan gelen gerçek prompt token sayısını taban (floor) al + yeni mesaj farkını ekle;
// böylece tahmin sapması veya araç şeması yüzünden gerçek bağlam doluluğu asla düşük hesaplanmaz.
if s.last_real_prompt_tok > 0 && s.last_raw_est_with_tools > 0 {
    let delta_raw = raw_est_tok.saturating_sub(s.last_raw_est_with_tools);
    let delta_cal = ((delta_raw as f64) * s.calibration_ratio).round().max(0.0) as u64;
    round_prompt_tok = round_prompt_tok.max(s.last_real_prompt_tok.saturating_add(delta_cal));
}
if s.force_compact.is_none()
    && c.ctx_size > 0
    && round_prompt_tok >= c.compaction_trigger
    && let Some((pruned, split)) = compaction::prune(&s.messages, s.calibration_ratio, c.ctx_size)
{
    let before_tok = round_prompt_tok;
    let persisted = compaction::persist(&c.state_bg, &c.sid_bg, s.messages[split..].to_vec(), None).await;
    s.messages = pruned;
    round_prompt_tok = compaction::prompt_tokens(&s.messages, c.tools_tok, s.calibration_ratio);
    // Ölçülen son istem uzunluğu budanmış metne ait değil.
    s.turn_telem.prompt_tokens = 0;
    s.turn_telem.completion_tokens = 0;
    s.last_real_prompt_tok = 0;
    s.last_raw_est_with_tools = 0;
    s.last_persisted_ctx = round_prompt_tok;
    s.progress.reset_seen();
    s.rep_guard.reset_calls();
    minus_agent::context::record_compaction_metric("auto", "prune", before_tok.saturating_sub(round_prompt_tok));
    let event = json!({ "type": "context_pruned", "before_tokens": before_tok, "after_tokens": round_prompt_tok, "persisted": persisted });
    push(Bytes::from(minus_core::sse_data(&event)));
}
let compact_reason = s.force_compact.take().or((c.ctx_size > 0 && round_prompt_tok >= c.compaction_trigger).then_some("auto"));
if let Some(reason) = compact_reason {
    let forced = reason != "auto";
    let window = if c.ctx_size > 0 { c.ctx_size } else { round_prompt_tok.max(8192) };
    let before_tok = round_prompt_tok;
    let (mut source, mut persisted) = (None, false);
    if let Some(split) = compaction::auto_split(&s.messages, s.calibration_ratio, window) {
        let event = json!({ "type": "context_compacting", "before_tokens": before_tok });
        push(Bytes::from(minus_core::sse_data(&event)));
        let input = CompactionInput {
            state: &c.state_bg,
            backend: &c.backend,
            tools: &c.tools_schema,
            effort: &s.sent_effort,
            ctx_size: window,
            calibration: s.calibration_ratio,
            sid: &c.sid_bg,
            job: Some(&*c.job_bg),
        };
        // Özet yalnızca kullanıcı durdurunca boş döner; tur, geçmişe dokunmadan döngü başında kapanır.
        let done = input.run(&s.messages, split).await?;
        persisted = compaction::persist(&c.state_bg, &c.sid_bg, s.messages[done.split..].to_vec(), Some(done.block)).await;
        s.messages = done.messages;
        source = Some(done.source);
        round_prompt_tok = compaction::prompt_tokens(&s.messages, c.tools_tok, s.calibration_ratio);
    }
    // Özet yetmediyse ya da özetlenecek eski mesaj yoksa en büyük parçalar kesilir.
    let (limit_pct, target_pct) = if forced { (70, 70) } else { (95, 80) };
    if round_prompt_tok.saturating_mul(100) >= window.saturating_mul(limit_pct) {
        let target = ((window * target_pct / 100) as f64 / s.calibration_ratio) as u64;
        if hard_clamp_context(&mut s.messages, target.saturating_sub(c.tools_tok).max(2048)) > 0 {
            source = source.or(Some("clamp"));
            round_prompt_tok = compaction::prompt_tokens(&s.messages, c.tools_tok, s.calibration_ratio);
        }
    }
    if let Some(source) = source {
        s.turn_telem.prompt_tokens = 0;
        s.turn_telem.completion_tokens = 0;
        s.last_real_prompt_tok = 0;
        s.last_raw_est_with_tools = 0;
        s.last_persisted_ctx = round_prompt_tok;
        // Özetlenen sonuçlar artık görünmüyor; aynı dosyayı yeniden okumak tekrar sayılmaz.
        s.progress.reset_seen();
        s.rep_guard.reset_calls();
        minus_agent::context::record_compaction_metric(reason, source, before_tok.saturating_sub(round_prompt_tok));
        let event = json!({
            "type": "context_compacted",
            "source": source,
            "reason": reason,
            "before_tokens": before_tok,
            "after_tokens": round_prompt_tok,
            "persisted": persisted
        });
        push(Bytes::from(minus_core::sse_data(&event)));
    }
}
let round_raw_before_call = estimate_messages_tokens(&s.messages).saturating_add(c.tools_tok).max(1);
    Some((round_prompt_tok, round_raw_before_call))
}

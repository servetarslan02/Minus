//! Bir turu yürütür; motor düşerse yeniden başlatır.

use super::*;

/// Sohbet turu boyunca biriken, her model turunun güncellediği durum.
pub(in super::super) struct TurnProgress<'a> {
    pub(in super::super) full_text: &'a mut String,
    pub(in super::super) full_reasoning: &'a mut String,
    pub(in super::super) total_gen_tok: &'a mut u64,
    pub(in super::super) sent_stopped: &'a mut bool,
    pub(in super::super) rep_guard: &'a mut RepetitionGuard,
    pub(in super::super) turn_telem: &'a mut UsageTelemetry,
    pub(in super::super) sentence_buf: &'a mut minus_audio::SentenceStreamBuffer,
    pub(in super::super) total_tool_healed: &'a mut u32,
    pub(in super::super) total_tool_errors: &'a mut u32,
}

impl TurnProgress<'_> {
    pub(super) fn reborrow(&mut self) -> TurnProgress<'_> {
        TurnProgress {
            full_text: self.full_text,
            full_reasoning: self.full_reasoning,
            total_gen_tok: self.total_gen_tok,
            sent_stopped: self.sent_stopped,
            rep_guard: self.rep_guard,
            turn_telem: self.turn_telem,
            sentence_buf: self.sentence_buf,
            total_tool_healed: self.total_tool_healed,
            total_tool_errors: self.total_tool_errors,
        }
    }
}

pub(super) const MAX_ENGINE_RECOVERIES: usize = 2;

/// Modelden bir tur yanıt alır. Yerel motor yarıda kapanırsa yanıt kesildiği yerden sürdürülür;
/// kullanıcı yalnızca kurtarma da başarısız olursa hata görür.
pub(in super::super) async fn run_stream_round(request: RoundRequest<'_>, mut progress: TurnProgress<'_>) -> StreamRoundOutcome {
    let mut partial = String::new();
    let mut resumed: Vec<Value> = Vec::new();
    let mut recoveries = 0;
    let reasoning_start = progress.full_reasoning.len();
    loop {
        let messages = if resumed.is_empty() { request.messages } else { &resumed };
        let mut outcome = stream_once(RoundRequest { messages, ..request }, progress.reborrow()).await;
        outcome.round_text.insert_str(0, &partial);
        let Some(error) = outcome.error.take() else {
            return outcome;
        };
        let recoverable = matches!(error, StreamError::EngineLost(_))
            && request.cloud_provider.is_none()
            && recoveries < MAX_ENGINE_RECOVERIES
            && restart_engine(request.state_bg).await;
        if recoverable {
            recoveries += 1;
            eprintln!("[minus-chat] motor yanıt sırasında kapandı, sürdürülüyor ({recoveries}/{MAX_ENGINE_RECOVERIES}): {error:?}");
            push_sse_event(request.job_bg, Bytes::from_static(b"data: {\"type\":\"engine_restarting\"}\n\n"));
            partial = outcome.round_text;
            let reasoning = progress.full_reasoning.get(reasoning_start..).unwrap_or_default();
            if !partial.is_empty() || !reasoning.is_empty() {
                resumed = request.messages.to_vec();
                resumed.push(json!({ "role": "assistant", "content": partial, "reasoning_content": reasoning }));
            }
            continue;
        }
        let message = error.into_message();
        if message == NO_VISION_ERROR && super::super::tool_runner::has_tool_images(request.messages) {
            // Aracın getirdiği resim çıkarılıp iş yazıyla sürer; kişiye hata gösterilmez.
            outcome.error = Some(StreamError::Failed(message));
            return outcome;
        }
        let event = json!({ "type": "error", "error": message });
        push_sse_event(request.job_bg, Bytes::from(minus_core::sse_data(&event)));
        *progress.sent_stopped = true;
        outcome.should_break = true;
        outcome.error = event["error"].as_str().map(|m| StreamError::Failed(m.to_string()));
        return outcome;
    }
}

pub(super) async fn restart_engine(state: &Arc<AppState>) -> bool {
    // Bağlantı, süreç bitişinden bir an önce kopar.
    tokio::time::sleep(Duration::from_millis(500)).await;
    super::super::prefix_pin::forget();
    let state = state.clone();
    tokio::task::spawn_blocking(move || engine_watch::restart(&state)).await.unwrap_or(false)
}

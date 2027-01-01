use super::*;

const STREAM_CHUNK_IDLE_TIMEOUT_SECS: u64 = 90;

pub(super) async fn wait_job_cancelled(job: &StreamJob) {
    loop {
        let notified = job.notify.notified();
        tokio::pin!(notified);
        notified.as_mut().enable();
        if job.inner.lock().unwrap_or_else(|e| e.into_inner()).cancelled {
            return;
        }
        notified.await;
    }
}

#[derive(Default)]
pub(super) struct StreamRoundOutcome {
    pub(super) round_text: String,
    pub(super) calls_to_run: Vec<(String, String, Value, Option<String>)>,
    pub(super) should_break: bool,
    pub(super) context_overflow: bool,
    pub(super) error: Option<StreamError>,
    pub(super) finish_reason: Option<String>,
    pub(super) text_loop_warning: Option<String>,
}

#[derive(Debug)]
pub(super) enum StreamError {
    /// Motor yanıtın ortasında kapandı ya da bağlantı koptu; aynı istek yeniden denenebilir.
    EngineLost(String),
    Failed(String),
}

impl StreamError {
    fn from_engine(message: String) -> Self {
        if engine_is_down(&message) {
            Self::EngineLost(message)
        } else {
            Self::Failed(message)
        }
    }

    pub(super) fn into_message(self) -> String {
        match self {
            Self::EngineLost(detail) => {
                format!("Model motoruna ulaşılamıyor. Ayrıntı: {}", truncate_utf8_chars(&detail, 300))
            }
            Self::Failed(message) => message,
        }
    }
}

/// Akıştaki hata iletisi. OpenAI uyumlu sunucular `data: {"error": …}`, bazıları `event: error` gönderir.
pub(super) fn sse_error(event: Option<&str>, data: &str) -> Option<String> {
    let parsed: Option<Value> = serde_json::from_str(data).ok();
    let error = parsed.as_ref().and_then(|v| v.get("error")).filter(|e| !e.is_null());
    if error.is_none() && event != Some("error") {
        return None;
    }
    let message = error
        .and_then(|e| e.get("message").unwrap_or(e).as_str())
        .or_else(|| parsed.as_ref()?.get("message")?.as_str());
    Some(message.unwrap_or(data).to_string())
}

pub(super) const NO_VISION_ERROR: &str = "Açık olan model görsel okuyamıyor. Görsel desteği açık bir modelle deneyin.";

/// Motorun isteği geri çevirme nedeni; ham JSON yerine içindeki ileti gösterilir.
fn refusal_text(code: u16, body: &str) -> String {
    let message = sse_error(None, body).unwrap_or_else(|| body.to_string());
    let lower = message.to_lowercase();
    if lower.contains("without the vision") || lower.contains("image input is not supported") {
        return NO_VISION_ERROR.into();
    }
    format!("HTTP {code}: {message}")
}

struct LiveMetricsGuard<'a>(&'a Arc<AppState>);

impl Drop for LiveMetricsGuard<'_> {
    fn drop(&mut self) {
        if let Ok(mut lm) = self.0.live_metrics.lock() {
            lm.active = 0;
            lm.phase = "idle".to_string();
        }
    }
}

const MAX_ACCUMULATED_TEXT_BYTES: usize = 2 * 1024 * 1024;
const MAX_TOOL_CALLS_PER_ROUND: usize = 64;
const MAX_TOOL_ARGS_BYTES: usize = 512 * 1024;

fn push_bounded_str(dst: &mut String, chunk: &str, max_bytes: usize) {
    if dst.len() >= max_bytes || chunk.is_empty() {
        return;
    }
    let rem = max_bytes - dst.len();
    if chunk.len() <= rem {
        dst.push_str(chunk);
    } else {
        let mut end = rem;
        while end > 0 && !chunk.is_char_boundary(end) {
            end -= 1;
        }
        dst.push_str(&chunk[..end]);
    }
}

/// Bir model turunun değişmeyen girdileri.
#[derive(Clone, Copy)]
pub(super) struct RoundRequest<'a> {
    pub(super) state_bg: &'a Arc<AppState>,
    pub(super) job_bg: &'a Arc<StreamJob>,
    pub(super) backend_base: &'a str,
    pub(super) request_model: &'a str,
    pub(super) cloud_provider: Option<&'a minus_agent::cloud::CloudProviderConfig>,
    pub(super) messages: &'a [Value],
    pub(super) tools_schema: &'a Value,
    /// `false` ise araç tanımları istemde kalır (önbellek bozulmaz) ama model araç çağıramaz.
    pub(super) allow_tools: bool,
    pub(super) reasoning_effort_bg: &'a str,
    /// En çok bu kadar belirteç düşünülür; istem metnini değiştirmez.
    pub(super) thinking_budget: Option<u64>,
    pub(super) max_tokens: Option<u64>,
    pub(super) round: usize,
    pub(super) round_prompt_tok: u64,
    pub(super) prev_cached_ctx: u64,
    pub(super) can_retry_overflow: bool,
}

/// Sohbet turu boyunca biriken, her model turunun güncellediği durum.
pub(super) struct TurnProgress<'a> {
    pub(super) full_text: &'a mut String,
    pub(super) full_reasoning: &'a mut String,
    pub(super) total_gen_tok: &'a mut u64,
    pub(super) sent_stopped: &'a mut bool,
    pub(super) rep_guard: &'a mut RepetitionGuard,
    pub(super) turn_telem: &'a mut UsageTelemetry,
    pub(super) sentence_buf: &'a mut minus_audio::SentenceStreamBuffer,
    pub(super) total_tool_healed: &'a mut u32,
    pub(super) total_tool_errors: &'a mut u32,
}

impl TurnProgress<'_> {
    fn reborrow(&mut self) -> TurnProgress<'_> {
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

const MAX_ENGINE_RECOVERIES: usize = 2;

/// Modelden bir tur yanıt alır. Yerel motor yarıda kapanırsa yanıt kesildiği yerden sürdürülür;
/// kullanıcı yalnızca kurtarma da başarısız olursa hata görür.
pub(super) async fn run_stream_round(request: RoundRequest<'_>, mut progress: TurnProgress<'_>) -> StreamRoundOutcome {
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
        if message == NO_VISION_ERROR && super::tool_runner::has_tool_images(request.messages) {
            // Aracın getirdiği resim çıkarılıp iş yazıyla sürer; kişiye hata gösterilmez.
            outcome.error = Some(StreamError::Failed(message));
            return outcome;
        }
        let event = json!({ "type": "error", "error": message });
        push_sse_event(request.job_bg, Bytes::from(format!("data: {event}\n\n")));
        *progress.sent_stopped = true;
        outcome.should_break = true;
        outcome.error = event["error"].as_str().map(|m| StreamError::Failed(m.to_string()));
        return outcome;
    }
}

async fn restart_engine(state: &Arc<AppState>) -> bool {
    // Bağlantı, süreç bitişinden bir an önce kopar.
    tokio::time::sleep(Duration::from_millis(500)).await;
    super::prefix_pin::forget();
    let state = state.clone();
    tokio::task::spawn_blocking(move || engine_watch::restart(&state)).await.unwrap_or(false)
}

/// Sohbet isteğinin gövdesi. Önek ısıtması da aynı gövdeyi gönderir ki motor aynı metni görsün.
pub(super) fn chat_payload(model: &str, messages: &[Value], tools: &Value, effort: &str) -> Value {
    let thinking = effort != "off";
    json!({
        "model": model,
        "messages": messages,
        "stream": true,
        "stream_options": { "include_usage": true },
        "cache_prompt": true,
        "tools": tools,
        "tool_choice": "auto",
        "reasoning_effort": if thinking { effort } else { "none" },
        "chat_template_kwargs": {
            "enable_thinking": thinking,
            "preserve_thinking": thinking,
            "reasoning_effort": effort
        }
    })
}

/// Modelin Strata profilindeki örnekleme ayarlarını isteğe yazar.
pub(super) fn apply_model_sampling(payload: &mut Value, model: &str) {
    const KEYS: [&str; 9] = [
        "temperature", "top_p", "top_k", "min_p", "repetition_penalty", "presence_penalty", "frequency_penalty", "penalty_last_n", "seed",
    ];
    let config = minus_agent::find_strata_config_for_model(model);
    let Some(sampling) = config.as_ref().and_then(|c| c["sampling"].as_object()) else {
        return;
    };
    for key in KEYS {
        if let Some(value) = sampling.get(key).filter(|v| key != "penalty_last_n" || v.as_u64() != Some(0)) {
            payload[key] = value.clone();
        }
    }
}

async fn stream_once(request: RoundRequest<'_>, progress: TurnProgress<'_>) -> StreamRoundOutcome {
    let RoundRequest { state_bg, job_bg, backend_base, request_model, cloud_provider, messages, tools_schema, allow_tools, reasoning_effort_bg, thinking_budget, max_tokens, round, round_prompt_tok, prev_cached_ctx, can_retry_overflow } = request;
    let TurnProgress { full_text, full_reasoning, total_gen_tok, sent_stopped, rep_guard, turn_telem, sentence_buf, total_tool_healed, total_tool_errors } = progress;
    let push = |b: Bytes| push_sse_event(job_bg, b);
    let mut context_overflow = false;
                let mut llama_payload = chat_payload(request_model, messages, tools_schema, reasoning_effort_bg);
                if !allow_tools {
                    llama_payload["tool_choice"] = json!("none");
                }
                let is_strata = cloud_provider.is_none() && is_strata_url(backend_base);
                let pin = if is_strata { super::prefix_pin::request_pin(&mut llama_payload, tools_schema) } else { None };
                let pin_requested = llama_payload.get("strata_prefix").is_some();
                // Son mesaj yarım kalmış bir yanıtsa model yeni tura başlamaz, son harften sürdürür.
                if cloud_provider.is_none() && messages.last().is_some_and(|m| m["role"] == "assistant") {
                    llama_payload["continue_final_message"] = json!(true);
                    llama_payload["add_generation_prompt"] = json!(false);
                }
                if let Some(mt) = max_tokens.filter(|&v| v > 0)
                    && let Some(obj) = llama_payload.as_object_mut()
                {
                    obj.insert("max_tokens".to_string(), json!(mt));
                }
                if let Some(budget) = thinking_budget {
                    llama_payload["thinking_budget_tokens"] = json!(budget);
                }
                if is_strata {
                    apply_model_sampling(&mut llama_payload, request_model);
                }
                let req_start = std::time::Instant::now();
                let est_total_prompt_tok = round_prompt_tok.max(1);
                let uncached_prompt_tok = if prev_cached_ctx > 0 {
                    est_total_prompt_tok.saturating_sub(prev_cached_ctx).max(256)
                } else {
                    est_total_prompt_tok
                };
                let mut first_tok_at: Option<std::time::Instant> = None;
                let mut last_decode_ms: f64 = 0.0;
                let mut gen_chars: usize = 0;
                let mut gen_chunks: u64 = 0;
                let mut last_gen_tok_est: u64 = 0;
                {
                    let mut lm = state_bg.live_metrics.lock().unwrap_or_else(|e| e.into_inner());
                    lm.active = 1;
                    lm.phase = "reading".to_string();
                    lm.prompt_tokens = est_total_prompt_tok;
                    lm.output_tokens = 0;
                }
                let _live_metrics_guard = LiveMetricsGuard(state_bg);

                let mut round_text = String::new();
                let mut tag_hold = minus_agent::ToolTagHold::default();
                let mut think_splitter = ThinkingStreamSplitter::new(None);
                let mut tc_acc: std::collections::BTreeMap<usize, (String, String, String)> =
                    std::collections::BTreeMap::new();
                let mut current_sse_event: Option<String> = None;
                let mut stream_error: Option<StreamError> = None;
                let mut saw_done_or_finish = false;
                let mut text_loop_warning: Option<String> = None;
                let mut last_finish_reason: Option<String> = None;

                let stream_outcome: Result<minus_agent::cloud::ChatByteStream, (u16, String)> = tokio::select! {
                    biased;
                    _ = wait_job_cancelled(job_bg) => {
                        push(Bytes::from_static(
                            b"data: {\"type\":\"stream_stopped\",\"reason\":\"user_cancelled\"}\n\n",
                        ));
                        *sent_stopped = true;
                        return StreamRoundOutcome {
                            round_text,
                            calls_to_run: Vec::new(),
                            should_break: true,
                            context_overflow: false,
                            error: None,
                            finish_reason: last_finish_reason,
                            text_loop_warning: None,
                        };
                    }
                    res = async {
                        if let Some(cfg) = cloud_provider {
                            minus_agent::cloud::send_cloud_chat_stream(&state_bg.http, cfg, &llama_payload)
                                .await
                                .map_err(|e| (e.status.unwrap_or(502), e.message))
                        } else {
                            let wait_start = std::time::Instant::now();
                            let mut last_ka = std::time::Instant::now();
                            loop {
                                match send_llama_chat_stream(&state_bg.http, backend_base, &llama_payload).await {
                                    Ok(resp) if resp.status().is_success() => {
                                        let s: minus_agent::cloud::ChatByteStream = Box::pin(resp.bytes_stream());
                                        break Ok(s);
                                    }
                                    Ok(resp) => {
                                        let code = resp.status().as_u16();
                                        let txt = resp.text().await.unwrap_or_default();
                                        if is_model_loading_error(code, &txt)
                                            && wait_start.elapsed() < Duration::from_secs(180)
                                        {
                                            if last_ka.elapsed() >= Duration::from_secs(4) {
                                                push(Bytes::from_static(b": keepalive\n\n"));
                                                last_ka = std::time::Instant::now();
                                            }
                                            tokio::time::sleep(Duration::from_millis(800)).await;
                                            continue;
                                        }
                                        break Err((code, txt));
                                    }
                                    Err(e) => {
                                        if is_local_model_booting(state_bg)
                                            && wait_start.elapsed() < Duration::from_secs(180)
                                        {
                                            if last_ka.elapsed() >= Duration::from_secs(4) {
                                                push(Bytes::from_static(b": keepalive\n\n"));
                                                last_ka = std::time::Instant::now();
                                            }
                                            tokio::time::sleep(Duration::from_millis(800)).await;
                                            continue;
                                        }
                                        break Err((502, e));
                                    }
                                }
                            }
                        }
                    } => res
                };

                match stream_outcome {
                    Ok(mut stream) => {
                        let mut raw_buf: Vec<u8> = Vec::new();
                        let mut ended = false;
                        loop {
                            if job_bg.inner.lock().unwrap_or_else(|e| e.into_inner()).cancelled {
                                push(Bytes::from_static(
                                    b"data: {\"type\":\"stream_stopped\",\"reason\":\"user_cancelled\"}\n\n",
                                ));
                                *sent_stopped = true;
                                break;
                            }
                            let next_item = tokio::select! {
                                biased;
                                _ = wait_job_cancelled(job_bg) => None,
                                item = tokio::time::timeout(
                                    Duration::from_secs(STREAM_CHUNK_IDLE_TIMEOUT_SECS),
                                    async { if ended { None } else { stream.next().await } },
                                ) => Some(item),
                            };
                            let Some(timed) = next_item else {
                                if job_bg.inner.lock().unwrap_or_else(|e| e.into_inner()).cancelled {
                                    push(Bytes::from_static(
                                        b"data: {\"type\":\"stream_stopped\",\"reason\":\"user_cancelled\"}\n\n",
                                    ));
                                    *sent_stopped = true;
                                }
                                break;
                            };
                            let item = match timed {
                                Ok(Some(it)) => it,
                                // Son satırın sonunda satır sonu olmayabilir; o da ötekiler gibi işlenir.
                                Ok(None) if !raw_buf.is_empty() => {
                                    ended = true;
                                    Ok(Bytes::from_static(b"\n"))
                                }
                                Ok(None) => {
                                    if !saw_done_or_finish
                                        && stream_error.is_none()
                                        && !job_bg.inner.lock().unwrap_or_else(|e| e.into_inner()).cancelled
                                        && text_loop_warning.is_none()
                                    {
                                        stream_error = Some(StreamError::EngineLost("akış bitiş işareti gelmeden kapandı".into()));
                                    }
                                    break;
                                }
                                Err(_) => {
                                    stream_error = Some(StreamError::Failed(format!(
                                        "Model {STREAM_CHUNK_IDLE_TIMEOUT_SECS} sn boyunca yanıt vermedi."
                                    )));
                                    break;
                                }
                            };
                            match item {
                                Ok(chunk) => {
                                    const MAX_SSE_LINE_BYTES: usize = 4 * 1024 * 1024;
                                    raw_buf.extend_from_slice(&chunk);
                                    if raw_buf.len() > MAX_SSE_LINE_BYTES {
                                        raw_buf.clear();
                                        stream_error = Some(StreamError::Failed("Modelden gelen tek satır 4 MB sınırını aştı.".into()));
                                        break;
                                    }
                                    while let Some(nl) = raw_buf.iter().position(|&b| b == b'\n') {
                                        let line_bytes: Vec<u8> = raw_buf.drain(..=nl).collect();
                                        let line = String::from_utf8_lossy(&line_bytes).trim().to_string();
                                        if line.is_empty() {
                                            current_sse_event = None;
                                            continue;
                                        }
                                        if let Some(ev_name) = line.strip_prefix("event:") {
                                            current_sse_event = Some(ev_name.trim().to_ascii_lowercase());
                                            continue;
                                        }
                                        if let Some(data_str) = line.strip_prefix("data:") {
                                            let trimmed = data_str.trim();
                                            if let Some(message) = sse_error(current_sse_event.as_deref(), trimmed) {
                                                stream_error = Some(StreamError::from_engine(message));
                                                break;
                                            }
                                            if trimmed == "[DONE]" {
                                                saw_done_or_finish = true;
                                                continue;
                                            }
                                            if let Ok(v) = serde_json::from_str::<Value>(trimmed) {
                                                turn_telem.ingest_chunk(&v);
                                                if let Some(fr) = v
                                                    .pointer("/choices/0/finish_reason")
                                                    .and_then(|x| x.as_str())
                                                    .filter(|s| !s.is_empty())
                                                {
                                                    saw_done_or_finish = true;
                                                    last_finish_reason = Some(fr.to_string());
                                                }
                                                let rc_opt = v
                                                    .pointer("/choices/0/delta/reasoning_content")
                                                    .or_else(|| v.pointer("/choices/0/delta/reasoning"))
                                                    .and_then(|c| c.as_str())
                                                    .filter(|s| !s.is_empty());
                                                let ct_opt = v
                                                    .pointer("/choices/0/delta/content")
                                                    .and_then(|c| c.as_str())
                                                    .filter(|s| !s.is_empty());
                                                let tc_arr = v
                                                    .pointer("/choices/0/delta/tool_calls")
                                                    .and_then(|x| x.as_array());
                                                if rc_opt.is_some() || ct_opt.is_some() || tc_arr.is_some() {
                                                    let added_chars = rc_opt.map_or(0, |s| s.chars().count())
                                                        + ct_opt.map_or(0, |s| s.chars().count())
                                                        + tc_arr.map_or(0, |arr| {
                                                            arr.iter()
                                                                .filter_map(|t| t.pointer("/function/arguments").and_then(|a| a.as_str()))
                                                                .map(|s| s.chars().count())
                                                                .sum::<usize>()
                                                        });
                                                    gen_chars = gen_chars.saturating_add(added_chars);
                                                    gen_chunks = gen_chunks.saturating_add(1);
                                                    let new_tok_est = gen_chunks.max(gen_chars.div_ceil(4) as u64).max(1);
                                                    last_gen_tok_est = new_tok_est;

                                                    let now_i = std::time::Instant::now();
                                                    let mut lm = state_bg.live_metrics.lock().unwrap_or_else(|e| e.into_inner());
                                                    if first_tok_at.is_none() {
                                                        first_tok_at = Some(now_i);
                                                        lm.phase = "writing".to_string();
                                                        let p_ms = now_i.duration_since(req_start).as_secs_f64() * 1000.0;
                                                        lm.prompt_ms += p_ms;
                                                        // Strata kendi gerçek promptTps değerini /api/monitor üzerinden verir;
                                                        // burada uydurma (uncached / p_ms) bölmesi yapma.
                                                        let use_strata = cloud_provider.is_none()
                                                            && backend_base.contains(&format!(":{}", state_bg.paths.strata_port));
                                                        if !use_strata && p_ms >= 200.0 && uncached_prompt_tok > 0 {
                                                            let raw_p = (uncached_prompt_tok as f64) / (p_ms / 1000.0);
                                                            if raw_p > 0.0 && raw_p < 3000.0 {
                                                                lm.prompt_tps = raw_p;
                                                            }
                                                        }
                                                    }
                                                    let first = *first_tok_at.get_or_insert(now_i);
                                                    let d_ms = now_i.duration_since(first).as_secs_f64() * 1000.0;
                                                    let delta_ms = (d_ms - last_decode_ms).max(0.0);
                                                    last_decode_ms = d_ms;
                                                    lm.output_tokens = new_tok_est;
                                                    if turn_telem.prompt_tokens > 0 {
                                                        lm.prompt_tokens = turn_telem.prompt_tokens;
                                                    }
                                                    lm.decode_ms += delta_ms;
                                                    if d_ms >= 350.0 {
                                                        let raw_g = (new_tok_est as f64) / (d_ms / 1000.0);
                                                        if raw_g < 1000.0 {
                                                            lm.decode_tps = raw_g;
                                                        }
                                                    }
                                                }
                                                if let Some(rc) = rc_opt {
                                                    push_bounded_str(full_reasoning, rc, MAX_ACCUMULATED_TEXT_BYTES);
                                                    let ev = json!({
                                                        "type": "agent_choice_reasoning",
                                                        "content": rc
                                                    });
                                                    push(Bytes::from(format!("data: {ev}\n\n")));
                                                }
                                                if let Some(delta) = ct_opt {
                                                    let (th_delta, ans_delta) = think_splitter.push(delta);
                                                    if !th_delta.is_empty() {
                                                        push_bounded_str(full_reasoning, &th_delta, MAX_ACCUMULATED_TEXT_BYTES);
                                                        let ev = json!({
                                                            "type": "agent_choice_reasoning",
                                                            "content": th_delta
                                                        });
                                                        push(Bytes::from(format!("data: {ev}\n\n")));
                                                    }
                                                    push_bounded_str(&mut round_text, &ans_delta, MAX_ACCUMULATED_TEXT_BYTES);
                                                    let ans_delta = tag_hold.push(&ans_delta);
                                                    if !ans_delta.is_empty() {
                                                        push_bounded_str(full_text, &ans_delta, MAX_ACCUMULATED_TEXT_BYTES);
                                                        let ev = json!({
                                                            "type": "agent_choice",
                                                            "content": ans_delta
                                                        });
                                                        push(Bytes::from(format!("data: {ev}\n\n")));
                                                        for s in sentence_buf.push(&ans_delta) {
                                                            if let Err(loop_err) = rep_guard.check_text_loop(&s) {
                                                                rep_guard.clear_text_lines();
                                                                text_loop_warning = Some(loop_err);
                                                                break;
                                                            }
                                                            let ev_s = json!({
                                                                "type": "tts_sentence",
                                                                "sentence": s
                                                            });
                                                            push(Bytes::from(format!("data: {ev_s}\n\n")));
                                                        }
                                                        if text_loop_warning.is_some() {
                                                            break;
                                                        }
                                                    }
                                                }
                                                if let Some(arr) = tc_arr {
                                                    for (arr_pos, item) in arr.iter().enumerate() {
                                                        let id_opt = item.get("id").and_then(|x| x.as_str()).filter(|s| !s.is_empty());
                                                        let idx = match item.get("index").and_then(|x| x.as_u64()) {
                                                            Some(i) => i as usize,
                                                            None => {
                                                                if let Some(id) = id_opt {
                                                                    tc_acc
                                                                        .iter()
                                                                        .find(|(_, (eid, _, _))| eid == id)
                                                                        .map(|(&k, _)| k)
                                                                        .unwrap_or_else(|| tc_acc.len())
                                                                } else {
                                                                    tc_acc.keys().next_back().copied().unwrap_or(arr_pos)
                                                                }
                                                            }
                                                        };
                                                        if !tc_acc.contains_key(&idx) && tc_acc.len() >= MAX_TOOL_CALLS_PER_ROUND {
                                                            continue;
                                                        }
                                                        let entry = tc_acc.entry(idx).or_insert_with(|| (String::new(), String::new(), String::new()));
                                                        if let Some(id) = id_opt {
                                                            entry.0 = id.to_string();
                                                        }
                                                        let nm_delta = item.pointer("/function/name").and_then(|x| x.as_str()).filter(|s| !s.is_empty());
                                                        if let Some(nm) = nm_delta
                                                            && entry.1 != nm
                                                        {
                                                            push_bounded_str(&mut entry.1, nm, 256);
                                                        }
                                                        let ag_delta = item.pointer("/function/arguments").and_then(|x| x.as_str()).unwrap_or("");
                                                        if !ag_delta.is_empty() {
                                                            push_bounded_str(&mut entry.2, ag_delta, MAX_TOOL_ARGS_BYTES);
                                                        }
                                                        if nm_delta.is_some() || !ag_delta.is_empty() {
                                                            let partial_id = if entry.0.is_empty() {
                                                                format!("call_{}_{}", round, idx)
                                                            } else {
                                                                entry.0.clone()
                                                            };
                                                            let ev_partial = json!({
                                                                "type": "partial_tool_call",
                                                                "tool_call": {
                                                                    "id": partial_id,
                                                                    "type": "function",
                                                                    "function": {
                                                                        "name": entry.1,
                                                                        "arguments": ag_delta
                                                                    }
                                                                }
                                                            });
                                                            push(Bytes::from(format!("data: {ev_partial}\n\n")));
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                    if text_loop_warning.is_some() || stream_error.is_some() {
                                        break;
                                    }
                                }
                                Err(e) => {
                                    stream_error = Some(StreamError::EngineLost(e.to_string()));
                                    break;
                                }
                            }
                        }
                    }
                    Err((code, txt)) => {
                        if code != 502 && can_retry_overflow && is_context_overflow_error(code, &txt) {
                            context_overflow = true;
                        } else {
                            stream_error = Some(match code {
                                502 => StreamError::EngineLost(txt),
                                _ => StreamError::from_engine(refusal_text(code, &txt)),
                            });
                        }
                    }
                }
                *total_gen_tok = total_gen_tok.saturating_add(last_gen_tok_est);
                if text_loop_warning.is_some() || context_overflow || *sent_stopped || stream_error.is_some() {
                    let (fl_r, fl_c) = think_splitter.flush();
                    if !fl_r.is_empty() {
                        push_bounded_str(full_reasoning, &fl_r, MAX_ACCUMULATED_TEXT_BYTES);
                    }
                    if !fl_c.is_empty() {
                        push_bounded_str(&mut round_text, &fl_c, MAX_ACCUMULATED_TEXT_BYTES);
                        push_bounded_str(full_text, &fl_c, MAX_ACCUMULATED_TEXT_BYTES);
                    }
                }
                if let Some(warn) = text_loop_warning {
                    return StreamRoundOutcome { round_text, finish_reason: last_finish_reason, text_loop_warning: Some(warn), ..Default::default() };
                }
                if context_overflow {
                    return StreamRoundOutcome { round_text, context_overflow: true, finish_reason: last_finish_reason, ..Default::default() };
                }
                if *sent_stopped || stream_error.is_some() {
                    // Gösterilmemiş yarım araç çağrısı metni yanıtın parçası değildir.
                    round_text.truncate(round_text.len().saturating_sub(tag_hold.held_len()));
                    return StreamRoundOutcome {
                        round_text,
                        should_break: true,
                        error: stream_error,
                        finish_reason: last_finish_reason,
                        ..Default::default()
                    };
                }

                // Native delta.tool_calls (relaxed_json onarımıyla) veya span-izole çok formatlı fallback
                let (fl_r, fl_c) = think_splitter.flush();
                if !fl_r.is_empty() {
                    push_bounded_str(full_reasoning, &fl_r, MAX_ACCUMULATED_TEXT_BYTES);
                    let ev = json!({
                        "type": "agent_choice_reasoning",
                        "content": fl_r
                    });
                    push(Bytes::from(format!("data: {ev}\n\n")));
                }
                push_bounded_str(&mut round_text, &fl_c, MAX_ACCUMULATED_TEXT_BYTES);
                // Model aynı turda hem yapısal hem metin biçiminde çağrı verebilir; metin olanlar da çalışır.
                let shown = round_text.len().saturating_sub(tag_hold.held_len() + fl_c.len());
                let (text_calls, clean_text) = minus_agent::split_text_tool_calls(&round_text);
                let head = round_text.get(..shown).unwrap_or_default();
                let fl_c = clean_text.strip_prefix(head).map_or(fl_c, str::to_string);
                round_text = clean_text;
                if !fl_c.trim().is_empty() {
                    push_bounded_str(full_text, &fl_c, MAX_ACCUMULATED_TEXT_BYTES);
                    let ev = json!({
                        "type": "agent_choice",
                        "content": fl_c
                    });
                    push(Bytes::from(format!("data: {ev}\n\n")));
                    for s in sentence_buf.push(&fl_c) {
                        if let Err(loop_err) = rep_guard.check_text_loop(&s) {
                            rep_guard.clear_text_lines();
                            return StreamRoundOutcome {
                                round_text,
                                calls_to_run: Vec::new(),
                                should_break: false,
                                context_overflow: false,
                                error: None,
                                finish_reason: last_finish_reason,
                                text_loop_warning: Some(loop_err),
                            };
                        }
                        let ev_s = json!({
                            "type": "tts_sentence",
                            "sentence": s
                        });
                        push(Bytes::from(format!("data: {ev_s}\n\n")));
                    }
                }
                let mut calls_to_run: Vec<(String, String, Value, Option<String>)> = Vec::new();
                // Uzunluk sınırında biten yanıtın son çağrısı eksik olabilir: onarılan değil, yalnızca tam gelen çalışır.
                let length_cut = last_finish_reason.as_deref() == Some("length");
                let last_call = tc_acc.keys().next_back().copied();
                for (idx, (id, nm, arg_str)) in tc_acc {
                    let call_id = if id.is_empty() {
                        format!("call_{}_{}", round, idx)
                    } else {
                        id
                    };
                    let healed_args = heal_tool_arguments(&arg_str).and_then(|(v, healed)| {
                        let cut = length_cut && healed && Some(idx) == last_call;
                        if cut { Err("yanıt uzunluk sınırında kesildi, çağrı çalıştırılmadı; içeriği daha küçük parçalara böl".to_string()) } else { Ok((v, healed)) }
                    });
                    match healed_args {
                        Ok((v, healed)) => {
                            if healed {
                                *total_tool_healed += 1;
                            }
                            calls_to_run.push((call_id, nm, v, None));
                        }
                        Err(e) => {
                            *total_tool_errors += 1;
                            let err_msg = format!(
                                "Hata: Araç argümanları geçerli JSON değil ({nm}): {e}. Ham veri: {}",
                                truncate_utf8_chars(&arg_str, 400)
                            );
                            calls_to_run.push((call_id, nm, json!({}), Some(err_msg)));
                        }
                    }
                }
                let has_native = !calls_to_run.is_empty();
                let mut from_text = Vec::new();
                for (idx, tc) in text_calls.into_iter().enumerate() {
                    // `call:ad{...}` düz yazıda da geçebilir; yapısal çağrı varken yalnızca etiketli biçim sayılır.
                    let ambiguous = has_native && tc.format == "gemma_call";
                    if ambiguous || calls_to_run.iter().any(|(_, n, a, _)| *n == tc.name && *a == tc.arguments) {
                        continue;
                    }
                    if tc.healed {
                        *total_tool_healed += 1;
                    }
                    let error = tc.error.or_else(|| (length_cut && tc.open).then(|| "yanıt uzunluk sınırında kesildi, çağrı çalıştırılmadı; içeriği daha küçük parçalara böl".to_string()));
                    if error.is_some() {
                        *total_tool_errors += 1;
                    }
                    from_text.push((format!("call_{round}_t{idx}"), tc.name, tc.arguments, error.map(|e| format!("Hata: {e}"))));
                }
                // Metin, yapısal çağrılardan önce üretilir; yürütme sırası da öyle.
                calls_to_run.splice(0..0, from_text);
                // KV-Cache-Safe call_expert_tool gateway unwrap
                // Unwrap BEFORE repetition guard so distinct inner tools aren't conflated.
                for entry in calls_to_run.iter_mut() {
                    if entry.1 == "call_expert_tool" && entry.3.is_none() {
                        match unwrap_expert_call(&entry.2) {
                            Ok((name, args, healed)) => {
                                if healed {
                                    *total_tool_healed += 1;
                                }
                                entry.1 = name;
                                entry.2 = args;
                            }
                            Err(e) => {
                                *total_tool_errors += 1;
                                entry.3 = Some(e);
                            }
                        }
                    }
                    if entry.3.is_none()
                        && let Some(copied) = minus_agent::context::copied_mark_error(&entry.2) {
                            *total_tool_errors += 1;
                            entry.3 = Some(copied);
                        }
                    if entry.3.is_none()
                        && let Err(loop_err) = rep_guard.check_tool_call(&entry.1, &entry.2) {
                            *total_tool_errors += 1;
                            entry.3 = Some(loop_err);
                        }
                }
    if let Some(hash) = pin.filter(|_| turn_telem.prompt_tokens > 0) {
        let prefix = super::prefix_pin::prefix_tokens(messages, tools_schema, turn_telem.prompt_tokens);
        super::prefix_pin::confirm(hash, pin_requested, turn_telem.cached_tokens, prefix);
    }
    StreamRoundOutcome {
        round_text,
        calls_to_run,
        should_break: false,
        context_overflow: false,
        error: None,
        finish_reason: last_finish_reason,
        text_loop_warning: None,
    }
}

/// `call_expert_tool` çağrısını gerçek araca açar: `server` verilmişse o MCP sunucusunun aracı (`call_mcp`),
/// verilmemişse uzman araç. Üçüncü değer, argüman JSON'unun onarılıp onarılmadığıdır.
fn unwrap_expert_call(call: &Value) -> Result<(String, Value, bool), String> {
    let field = |k: &str| call.get(k).and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty());
    let server = field("server");
    let Some(tool) = field("tool") else {
        return Err("Error: call_expert_tool requires 'tool'. MCP: call_expert_tool(server, tool, args); expert: call_expert_tool(tool, args).".to_string());
    };
    if tool == "call_expert_tool" {
        return Err("Error: call_expert_tool cannot recursively invoke itself.".to_string());
    }
    let (args, healed) = match call.get("args") {
        Some(Value::String(s)) => heal_tool_arguments(s.trim())
            .map_err(|e| format!("Error: call_expert_tool 'args' is not valid JSON: {e}"))?,
        Some(v) if v.is_object() => (v.clone(), false),
        // Model parametreleri `args` yerine üst düzeye yazdıysa topla.
        _ => {
            let top = call.as_object().into_iter().flatten();
            let rest = top.filter(|(k, _)| !matches!(k.as_str(), "tool" | "args" | "server"));
            (Value::Object(rest.map(|(k, v)| (k.clone(), v.clone())).collect()), false)
        }
    };
    let args = if args.is_object() { args } else { json!({}) };
    Ok(match (server, tool) {
        // Çekirdek denetim araçları da `tool` + `args` alır; model onları sunucu sanırsa doğrudan kendilerine gider.
        (Some(core @ ("browser_control" | "desktop_control")), tool) => {
            let (tool, args) = if tool == core {
                (args.get("tool").cloned().unwrap_or(Value::Null), args.get("args").cloned().unwrap_or_else(|| json!({})))
            } else {
                (json!(tool), args)
            };
            (core.to_string(), json!({ "tool": tool, "args": args }), healed)
        }
        // Sculta'nın tek yolu kendi köprüsüdür: aynı süreç, aynı sahne, sohbetin klasörü.
        (Some("sculta"), tool) if !matches!(tool, "list_mcp" | "call_mcp") => {
            ("call_sculta".to_string(), if tool == "call_sculta" { args } else { json!({ "tool": tool, "args": args }) }, healed)
        }
        (Some(server), "list_mcp") => ("list_mcp".to_string(), json!({ "server": server }), healed),
        (Some(_), "call_mcp") => {
            return Err("Error: with 'server', set 'tool' to the MCP tool's own name: call_expert_tool(server=\"playwright\", tool=\"browser_navigate\", args={url: \"...\"}).".to_string());
        }
        (Some(server), tool) => ("call_mcp".to_string(), json!({ "server": server, "tool": tool, "args": args }), healed),
        (None, tool) => (tool.to_string(), args, healed),
    })
}

/// Yerel motor (llama-server / Strata) henüz ağırlıkları VRAM'e yüklerken dönen geçici 503/loading hatalarını tanır.
/// Strata'nın "motor öldü" bildirimleri: akış içinde ya da 503 yanıtında gelir, beklemekle geçmez.
fn engine_is_down(text: &str) -> bool {
    let low = text.to_ascii_lowercase();
    [
        "engine stopped",
        "engine ended",
        "engine exited",
        "engine restarted while",
        "engine is not running",
        "engine is unavailable",
        "engine could not be started",
        "engine did not start",
        "gpu reported a fatal error",
    ]
    .iter()
    .any(|phrase| low.contains(phrase))
}

pub(super) fn is_model_loading_error(code: u16, txt: &str) -> bool {
    if engine_is_down(txt) {
        return false;
    }
    if code == 503 {
        return true;
    }
    let low = txt.to_ascii_lowercase();
    low.contains("loading model")
        || low.contains("model is loading")
        || low.contains("model loading")
        || low.contains("unavailable_error")
}

#[cfg(test)]
mod stream_round_tests {
    use super::{refusal_text, sse_error, StreamError, is_model_loading_error, unwrap_expert_call};
    use serde_json::json;

    #[test]
    fn a_refused_request_shows_the_reason_not_raw_json() {
        let body = |m: &str| json!({ "error": { "type": "invalid_request_error", "message": m } }).to_string();
        assert!(refusal_text(400, &body("this server was started without the vision encoder")).contains("görsel okuyamıyor"));
        assert_eq!(refusal_text(400, &body("bad tool")), "HTTP 400: bad tool");
        assert_eq!(refusal_text(500, "düz metin"), "HTTP 500: düz metin");
    }

    #[test]
    fn expert_gateway_routes_servers_and_experts_with_one_nesting_level() {
        let ok = |v| unwrap_expert_call(&v).map(|(n, a, _)| (n, a)).unwrap();
        let mcp = json!({"server": "playwright", "tool": "browser_navigate", "args": {"url": "http://x"}});
        assert_eq!(ok(json!({"server": "playwright", "tool": "browser_navigate", "args": {"url": "http://x"}})), ("call_mcp".into(), mcp.clone()));
        assert_eq!(ok(json!({"server": "playwright", "tool": "browser_navigate", "url": "http://x"})), ("call_mcp".into(), mcp));
        assert_eq!(ok(json!({"tool": "note_read", "args": "{\"name\": \"a\"}"})), ("note_read".into(), json!({"name": "a"})));
        let eval = ("call_sculta".to_string(), json!({"tool": "eval", "args": {"code": "box(1,1,1)"}}));
        assert_eq!(ok(json!({"server": "sculta", "tool": "eval", "args": {"code": "box(1,1,1)"}})), eval);
        assert_eq!(ok(json!({"server": "sculta", "tool": "call_sculta", "args": eval.1})), eval);
        assert_eq!(ok(json!({"server": "unity", "tool": "list_mcp"})), ("list_mcp".into(), json!({"server": "unity"})));
        let nav = json!({"tool": "browser_navigate", "args": {"url": "http://x"}});
        assert_eq!(ok(json!({"server": "browser_control", "tool": "browser_navigate", "args": {"url": "http://x"}})), ("browser_control".into(), nav.clone()));
        assert_eq!(ok(json!({"server": "browser_control", "tool": "browser_control", "args": nav.clone()})), ("browser_control".into(), nav));
        assert!(unwrap_expert_call(&json!({"args": {"url": "x"}})).is_err());
        assert!(unwrap_expert_call(&json!({"server": "x", "tool": "call_mcp", "args": {}})).unwrap_err().contains("own name"));
        assert!(unwrap_expert_call(&json!({"tool": "call_expert_tool"})).is_err());
    }

    #[test]
    fn stream_errors_are_recognised_in_both_wire_formats() {
        let died = r#"{"error":{"type":"server_error","message":"the engine stopped unexpectedly (process exited)"}}"#;
        let message = sse_error(None, died).unwrap();
        assert!(matches!(StreamError::from_engine(message), StreamError::EngineLost(_)));
        assert_eq!(sse_error(None, r#"{"error":"kota doldu"}"#).as_deref(), Some("kota doldu"));
        assert_eq!(sse_error(Some("error"), r#"{"message":"x"}"#).as_deref(), Some("x"));
        assert_eq!(sse_error(Some("error"), "ham metin").as_deref(), Some("ham metin"));
        assert_eq!(sse_error(None, r#"{"choices":[],"error":null}"#), None);
        assert!(matches!(StreamError::from_engine("kota doldu".into()), StreamError::Failed(_)));
    }

    #[test]
    fn cloud_stream_error_preserves_typed_http_status_for_overflow_retry() {
        let err = minus_agent::cloud::CloudStreamError::new(
            Some(400),
            "Anthropic HTTP 400: prompt is too long",
        );
        assert_eq!(err.status, Some(400));
        assert!(minus_agent::context::is_context_overflow_error(
            err.status.unwrap_or(502),
            &err.message
        ));
        let net_err = minus_agent::cloud::CloudStreamError::new(None, "connection refused");
        assert_eq!(net_err.status.unwrap_or(502), 502);
    }

    #[test]
    fn model_loading_error_detects_503_and_loading_messages() {
        assert!(is_model_loading_error(503, r#"{"error":{"code":503,"message":"Loading model","type":"unavailable_error"}}"#));
        assert!(is_model_loading_error(503, "Service Unavailable"));
        assert!(is_model_loading_error(500, "Model is loading, please wait"));
        assert!(!is_model_loading_error(400, "context_length_exceeded"));
        assert!(!is_model_loading_error(401, "unauthorized"));
        let gave_up = "The engine stopped 4 times in 10 minutes, so it is not started again for now";
        assert!(!is_model_loading_error(503, gave_up));
        assert!(matches!(StreamError::from_engine(gave_up.into()), StreamError::EngineLost(_)));
    }
}

//! Akışı okuyup metni ve araç çağrılarını toplar.

use minus_core::tool_names as tool;

use super::*;

mod request;
use request::*;
mod lines;
use lines::*;
mod calls;
use calls::*;

pub(super) const STREAM_CHUNK_IDLE_TIMEOUT_SECS: u64 = 90;

#[derive(Default)]
pub(in super::super) struct StreamRoundOutcome {
    pub(in super::super) round_text: String,
    pub(in super::super) calls_to_run: Vec<(String, String, Value, Option<String>)>,
    pub(in super::super) should_break: bool,
    pub(in super::super) context_overflow: bool,
    pub(in super::super) error: Option<StreamError>,
    pub(in super::super) finish_reason: Option<String>,
    pub(in super::super) text_loop_warning: Option<String>,
}

pub(super) struct LiveMetricsGuard<'a>(&'a Arc<AppState>);

impl Drop for LiveMetricsGuard<'_> {
    fn drop(&mut self) {
        if let Ok(mut lm) = self.0.live_metrics.lock() {
            lm.active = 0;
            lm.phase = "idle".to_string();
        }
    }
}

pub(super) const MAX_ACCUMULATED_TEXT_BYTES: usize = 2 * 1024 * 1024;

pub(super) const MAX_TOOL_CALLS_PER_ROUND: usize = 64;

pub(super) fn push_bounded_str(dst: &mut String, chunk: &str, max_bytes: usize) {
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

pub(super) async fn stream_once(request: RoundRequest<'_>, progress: TurnProgress<'_>) -> StreamRoundOutcome {
    let RoundRequest { state_bg, job_bg, backend_base, request_model, cloud_provider, messages, tools_schema, allow_tools, reasoning_effort_bg, thinking_budget, max_tokens, round, round_prompt_tok, prev_cached_ctx, can_retry_overflow } = request;
    let TurnProgress { full_text, full_reasoning, total_gen_tok, sent_stopped, rep_guard, turn_telem, sentence_buf, total_tool_healed, total_tool_errors } = progress;
    let mut context_overflow = false;
                let (llama_payload, pin, pin_requested) = build_payload(backend_base, request_model, cloud_provider, messages, tools_schema, allow_tools, reasoning_effort_bg, thinking_budget, max_tokens);
                let req_start = std::time::Instant::now();
                let est_total_prompt_tok = round_prompt_tok.max(1);
                let uncached_prompt_tok = if prev_cached_ctx > 0 {
                    est_total_prompt_tok.saturating_sub(prev_cached_ctx).max(256)
                } else {
                    est_total_prompt_tok
                };
                let mut acc = start_round(state_bg, est_total_prompt_tok);
                let _live_metrics_guard = LiveMetricsGuard(state_bg);
                let clock = RequestClock { state_bg, backend_base, cloud_provider, req_start, uncached_prompt_tok };
                let mut sink = Sink { full_text: &mut *full_text, full_reasoning: &mut *full_reasoning, rep_guard: &mut *rep_guard, sentence_buf: &mut *sentence_buf };
                let stream_outcome: Result<minus_agent::cloud::ChatByteStream, (u16, String)> = tokio::select! {
                    biased;
                    _ = wait_job_cancelled(job_bg) => {
                        push_stopped(job_bg);
                        *sent_stopped = true;
                        return StreamRoundOutcome {
                            round_text: acc.round_text,
                            calls_to_run: Vec::new(),
                            should_break: true,
                            context_overflow: false,
                            error: None,
                            finish_reason: acc.last_finish_reason,
                            text_loop_warning: None,
                        };
                    }
                    res = open_stream(state_bg, job_bg, backend_base, cloud_provider, &llama_payload) => res
                };

                match stream_outcome {
                    Ok(stream) => drain_stream(stream, &mut acc, job_bg, &clock, &mut sink, turn_telem, round, sent_stopped).await,
                    Err((code, txt)) => {
                        if code != 502 && can_retry_overflow && is_context_overflow_error(code, &txt) {
                            context_overflow = true;
                        } else {
                            acc.stream_error = Some(match code {
                                502 => StreamError::EngineLost(txt),
                                _ => StreamError::from_engine(refusal_text(code, &txt)),
                            });
                        }
                    }
                }
                *total_gen_tok = total_gen_tok.saturating_add(acc.last_gen_tok_est);
                if let Some(outcome) = ended_early(&mut acc, context_overflow, *sent_stopped, full_text, full_reasoning) {
                    return outcome;
                }

    let Collected { round_text, finish_reason: last_finish_reason, calls_to_run } = match collect_calls(job_bg, round, acc.round_text, acc.last_finish_reason, acc.tag_hold, acc.think_splitter, acc.tc_acc, full_text, full_reasoning, rep_guard, sentence_buf, total_tool_healed, total_tool_errors) {
        Ok(collected) => collected,
        Err(outcome) => return *outcome,
    };
    if let Some(hash) = pin.filter(|_| turn_telem.prompt_tokens > 0) {
        let prefix = super::super::prefix_pin::prefix_tokens(messages, tools_schema, turn_telem.prompt_tokens);
        super::super::prefix_pin::confirm(hash, pin_requested, turn_telem.cached_tokens, prefix);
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

/// Canlı ölçüm sıfırlanır, akış birikimi boş başlar.
fn start_round(state_bg: &Arc<AppState>, prompt_tokens: u64) -> StreamAcc {
    {
        let mut lm = state_bg.live_metrics.locked();
        lm.active = 1;
        lm.phase = "reading".to_string();
        lm.prompt_tokens = prompt_tokens;
        lm.output_tokens = 0;
    }
    
    StreamAcc {
        round_text: String::new(),
        tag_hold: Default::default(),
        think_splitter: ThinkingStreamSplitter::new(None),
        tc_acc: Default::default(),
        current_sse_event: None,
        stream_error: None,
        saw_done_or_finish: false,
        text_loop_warning: None,
        last_finish_reason: None,
        first_tok_at: None,
        last_decode_ms: 0.0,
        gen_chars: 0,
        gen_chunks: 0,
        last_gen_tok_est: 0,
    }
}

/// Durdurulan, taşan, döngüye giren ya da hata veren tur; tamamlanan akışta `None`.
fn ended_early(acc: &mut StreamAcc, context_overflow: bool, sent_stopped: bool, full_text: &mut String, full_reasoning: &mut String) -> Option<StreamRoundOutcome> {
    if acc.text_loop_warning.is_some() || context_overflow || sent_stopped || acc.stream_error.is_some() {
        let (fl_r, fl_c) = acc.think_splitter.flush();
        if !fl_r.is_empty() {
            push_bounded_str(full_reasoning, &fl_r, MAX_ACCUMULATED_TEXT_BYTES);
        }
        if !fl_c.is_empty() {
            push_bounded_str(&mut acc.round_text, &fl_c, MAX_ACCUMULATED_TEXT_BYTES);
            push_bounded_str(full_text, &fl_c, MAX_ACCUMULATED_TEXT_BYTES);
        }
    }
    if let Some(warn) = acc.text_loop_warning.take() {
        return Some(StreamRoundOutcome { round_text: std::mem::take(&mut acc.round_text), finish_reason: acc.last_finish_reason.take(), text_loop_warning: Some(warn), ..Default::default() });
    }
    if context_overflow {
        return Some(StreamRoundOutcome { round_text: std::mem::take(&mut acc.round_text), context_overflow: true, finish_reason: acc.last_finish_reason.take(), ..Default::default() });
    }
    if sent_stopped || acc.stream_error.is_some() {
        // Gösterilmemiş yarım araç çağrısı metni yanıtın parçası değildir.
        acc.round_text.truncate(acc.round_text.len().saturating_sub(acc.tag_hold.held_len()));
        return Some(StreamRoundOutcome {
            round_text: std::mem::take(&mut acc.round_text),
            should_break: true,
            error: acc.stream_error.take(),
            finish_reason: acc.last_finish_reason.take(),
            ..Default::default()
        });
    }
    None
}

/// Motora gidecek isteği hazırlar: (gövde, önek sabitleme anahtarı, sabitleme istendi mi).
#[allow(clippy::too_many_arguments)]
fn build_payload(
    backend_base: &str,
    request_model: &str,
    cloud_provider: Option<&minus_agent::cloud::CloudProviderConfig>,
    messages: &[Value],
    tools_schema: &Value,
    allow_tools: bool,
    reasoning_effort_bg: &str,
    thinking_budget: Option<u64>,
    max_tokens: Option<u64>,
) -> (Value, Option<u64>, bool) {
    let mut llama_payload = chat_payload(request_model, messages, tools_schema, reasoning_effort_bg);
    if !allow_tools {
        llama_payload["tool_choice"] = json!("none");
    }
    let is_strata = cloud_provider.is_none() && is_strata_url(backend_base);
    let pin = if is_strata { super::super::prefix_pin::request_pin(&mut llama_payload, tools_schema) } else { None };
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
    (llama_payload, pin, pin_requested)
}

/// Akışı sonuna, durdurmaya ya da hataya kadar satır satır okur.
#[allow(clippy::too_many_arguments)]
async fn drain_stream(
    mut stream: minus_agent::cloud::ChatByteStream,
    acc: &mut StreamAcc,
    job_bg: &Arc<StreamJob>,
    clock: &RequestClock<'_>,
    sink: &mut Sink<'_>,
    turn_telem: &mut UsageTelemetry,
    round: usize,
    sent_stopped: &mut bool,
) {
    let mut raw_buf: Vec<u8> = Vec::new();
    let mut ended = false;
    loop {
        if job_bg.inner.locked().cancelled {
            push_stopped(job_bg);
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
            if job_bg.inner.locked().cancelled {
                push_stopped(job_bg);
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
                if !acc.saw_done_or_finish
                    && acc.stream_error.is_none()
                    && !job_bg.inner.locked().cancelled
                    && acc.text_loop_warning.is_none()
                {
                    acc.stream_error = Some(StreamError::EngineLost("akış bitiş işareti gelmeden kapandı".into()));
                }
                break;
            }
            Err(_) => {
                acc.stream_error = Some(StreamError::Failed(format!(
                    "Model {STREAM_CHUNK_IDLE_TIMEOUT_SECS} sn boyunca yanıt vermedi."
                )));
                break;
            }
        };
        match item {
            Ok(chunk) => {
                raw_buf.extend_from_slice(&chunk);
                if raw_buf.len() > minus_core::limits::MAX_SSE_LINE_BYTES {
                    raw_buf.clear();
                    acc.stream_error = Some(StreamError::Failed("Modelden gelen tek satır 4 MB sınırını aştı.".into()));
                    break;
                }
                while let Some(nl) = raw_buf.iter().position(|&b| b == b'\n') {
                    let line_bytes: Vec<u8> = raw_buf.drain(..=nl).collect();
                    let line = String::from_utf8_lossy(&line_bytes).trim().to_string();
                    read_line(acc, job_bg, clock, sink, turn_telem, round, &line);
                    // Motor hata bildirdiyse ya da metin döngüye girdiyse kalan satırlar işlenmez.
                    if acc.stream_error.is_some() || acc.text_loop_warning.is_some() {
                        break;
                    }
                }
                if acc.text_loop_warning.is_some() || acc.stream_error.is_some() {
                    break;
                }
            }
            Err(e) => {
                acc.stream_error = Some(StreamError::EngineLost(e.to_string()));
                break;
            }
        }
    }
}

/// `call_expert_tool` çağrısını gerçek araca açar: `server` verilmişse o MCP sunucusunun aracı (`call_mcp`),
/// verilmemişse uzman araç. Üçüncü değer, argüman JSON'unun onarılıp onarılmadığıdır.
pub(super) fn unwrap_expert_call(call: &Value) -> Result<(String, Value, bool), String> {
    let field = |k: &str| call.get(k).and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty());
    let tool = field("tool");
    // Model uzman aracın adını sunucu da sanabiliyor (`server="list_mcp"`): o ad sunucu değildir.
    let server = field("server").filter(|s| !matches!(*s, "list_mcp" | "call_mcp" | "call_sculta"));
    let Some(tool) = tool else {
        return Err("Error: call_expert_tool requires 'tool'. MCP: call_expert_tool(server, tool, args); expert: call_expert_tool(tool, args).".to_string());
    };
    if tool == tool::CALL_EXPERT_TOOL {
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
        (Some(core @ (tool::BROWSER_CONTROL | tool::DESKTOP_CONTROL)), tool) => {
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

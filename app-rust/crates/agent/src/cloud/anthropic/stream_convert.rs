//! Anthropic SSE akışını OpenAI `/v1/chat/completions` SSE parçalarına çevirir.

use super::*;

struct State {
    upstream: ChatByteStream,
    buf: Vec<u8>,
    tool_idx_by_block: std::collections::HashMap<usize, usize>,
    next_tool_idx: usize,
    input_tokens: Option<u64>,
    cached_tokens: Option<u64>,
    done_sent: bool,
    message_stop_seen: bool,
    eof_flushed: bool,
}

fn to_line(chunk: &Value) -> Bytes {
    Bytes::from(minus_core::sse_data(chunk))
}

fn process_sse_line(line_bytes: &[u8], st: &mut State) -> Option<Bytes> {
    let line = String::from_utf8_lossy(line_bytes).trim().to_string();
    let data = line.strip_prefix("data:")?.trim();
    let ev = serde_json::from_str::<Value>(data).ok()?;
    match ev.get("type").and_then(|v| v.as_str()).unwrap_or("") {
        "message_start" => {
            if let Some(inp) = ev.pointer("/message/usage/input_tokens").and_then(|v| v.as_u64()) {
                st.input_tokens = Some(inp);
            }
            if let Some(cached) = ev.pointer("/message/usage/cache_read_input_tokens").and_then(|v| v.as_u64()) {
                st.cached_tokens = Some(cached);
            }
            None
        }
        "content_block_start" => block_start(&ev, st),
        "content_block_delta" => block_delta(&ev, st),
        "message_delta" => message_delta(&ev, st),
        "error" => Some(error_event(&ev)),
        // Uzun düşünmede tek işaret budur; iletilmezse sohbet modeli yanıt vermiyor sayıp keser.
        "ping" => Some(Bytes::from_static(b": ping\n\n")),
        "message_stop" => {
            st.message_stop_seen = true;
            st.done_sent = true;
            Some(Bytes::from_static(b"data: [DONE]\n\n"))
        }
        _ => None,
    }
}

/// Yeni bir araç çağrısı bloğu.
fn block_start(ev: &Value, st: &mut State) -> Option<Bytes> {
let idx = ev.get("index").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
if ev.pointer("/content_block/type").and_then(|v| v.as_str()) == Some("tool_use") {
    let tc_idx = st.next_tool_idx;
    st.next_tool_idx += 1;
    st.tool_idx_by_block.insert(idx, tc_idx);
    let id = ev.pointer("/content_block/id").and_then(|v| v.as_str()).unwrap_or("tc_0");
    let name = ev.pointer("/content_block/name").and_then(|v| v.as_str()).unwrap_or("");
    let chunk = json!({
        "choices": [{
            "index": 0,
            "delta": {
                "tool_calls": [{
                    "index": tc_idx,
                    "id": id,
                    "type": "function",
                    "function": { "name": name, "arguments": "" }
                }]
            }
        }]
    });
    Some(to_line(&chunk))
} else {
    None
}
}

/// Metin, düşünme ya da araç argümanı parçası.
fn block_delta(ev: &Value, st: &State) -> Option<Bytes> {
let idx = ev.get("index").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
let dtype = ev.pointer("/delta/type").and_then(|v| v.as_str()).unwrap_or("");
if dtype == "text_delta" {
    let txt = ev.pointer("/delta/text").and_then(|v| v.as_str()).unwrap_or("");
    let chunk = json!({ "choices": [{ "index": 0, "delta": { "content": txt } }] });
    Some(to_line(&chunk))
} else if dtype == "thinking_delta" {
    let txt = ev.pointer("/delta/thinking").and_then(|v| v.as_str()).unwrap_or("");
    let chunk = json!({ "choices": [{ "index": 0, "delta": { "reasoning_content": txt } }] });
    Some(to_line(&chunk))
} else if dtype == "input_json_delta" {
    let &tc_idx = st.tool_idx_by_block.get(&idx)?;
    let part = ev.pointer("/delta/partial_json").and_then(|v| v.as_str()).unwrap_or("");
    let chunk = json!({
        "choices": [{
            "index": 0,
            "delta": {
                "tool_calls": [{
                    "index": tc_idx,
                    "function": { "arguments": part }
                }]
            }
        }]
    });
    Some(to_line(&chunk))
} else {
    None
}
}

/// Bitiş nedeni ve belirteç sayıları.
fn message_delta(ev: &Value, st: &State) -> Option<Bytes> {
let stop_reason = ev
    .pointer("/delta/stop_reason")
    .and_then(|v| v.as_str())
    .unwrap_or("");
let finish_reason = match stop_reason {
    "tool_use" => Some("tool_calls"),
    "max_tokens" => Some("length"),
    "end_turn" | "stop_sequence" => Some("stop"),
    other if !other.is_empty() => Some(other),
    _ => None,
};
let output_tokens = ev.pointer("/usage/output_tokens").and_then(|v| v.as_u64());
if finish_reason.is_some() || output_tokens.is_some() || st.input_tokens.is_some() {
    let mut chunk = json!({
        "choices": [{
            "index": 0,
            "delta": {},
            "finish_reason": finish_reason
        }]
    });
    if output_tokens.is_some() || st.input_tokens.is_some() {
        let mut usage = serde_json::Map::new();
        if let Some(inp) = st.input_tokens {
            usage.insert("prompt_tokens".into(), json!(inp));
        }
        if let Some(out) = output_tokens {
            usage.insert("completion_tokens".into(), json!(out));
        }
        let total = st.input_tokens.unwrap_or(0).saturating_add(output_tokens.unwrap_or(0));
        usage.insert("total_tokens".into(), json!(total));
        if let Some(cached) = st.cached_tokens {
            usage.insert(
                "prompt_tokens_details".into(),
                json!({ "cached_tokens": cached }),
            );
        }
        chunk["usage"] = Value::Object(usage);
    }
    Some(to_line(&chunk))
} else {
    None
}
}

fn error_event(ev: &Value) -> Bytes {
let raw_msg = ev
    .pointer("/error/message")
    .and_then(|v| v.as_str())
    .or_else(|| ev.get("message").and_then(|v| v.as_str()))
    .unwrap_or("Anthropic stream error");
let msg = redact_error_secrets(raw_msg, "");
let etype = ev
    .pointer("/error/type")
    .and_then(|v| v.as_str())
    .unwrap_or("api_error");
let chunk = json!({
    "error": {
        "message": msg,
        "type": etype
    }
});
to_line(&chunk)
}

/// Akış hatası, OpenAI biçiminde.
fn stream_failure(message: &str, kind: &str) -> Bytes {
    to_line(&json!({ "error": { "message": message, "type": kind } }))
}

pub(in super::super) fn anthropic_sse_to_openai_stream(upstream: ChatByteStream) -> ChatByteStream {
    let st = State {
        upstream,
        buf: Vec::new(),
        tool_idx_by_block: std::collections::HashMap::new(),
        next_tool_idx: 0,
        input_tokens: None,
        cached_tokens: None,
        done_sent: false,
        message_stop_seen: false,
        eof_flushed: false,
    };

    Box::pin(stream::unfold(st, |mut st| async move {
        loop {
            while let Some(nl) = st.buf.iter().position(|&b| b == b'\n') {
                let line_bytes: Vec<u8> = st.buf.drain(..=nl).collect();
                if let Some(out) = process_sse_line(&line_bytes, &mut st) {
                    return Some((Ok(out), st));
                }
            }
            if st.done_sent {
                return None;
            }
            if st.eof_flushed {
                if !st.message_stop_seen {
                    st.message_stop_seen = true;
                    return Some((Ok(stream_failure("Anthropic akışı message_stop olmadan kesildi", "stream_truncated")), st));
                }
                st.done_sent = true;
                return Some((Ok(Bytes::from_static(b"data: [DONE]\n\n")), st));
            }
            match tokio::time::timeout(REPLY_TIMEOUT, st.upstream.next()).await {
                Ok(Some(Ok(bytes))) => {
                    if st.buf.len().saturating_add(bytes.len()) > minus_core::limits::MAX_SSE_LINE_BYTES {
                        st.buf.clear();
                        st.done_sent = true;
                        return Some((Ok(stream_failure("Anthropic SSE satır tamponu 4 MB üst sınırını aştı", "stream_buffer_overflow")), st));
                    }
                    st.buf.extend_from_slice(&bytes);
                }
                Ok(Some(Err(e))) => {
                    st.done_sent = true;
                    return Some((Err(e), st));
                }
                Ok(None) => {
                    st.eof_flushed = true;
                    if !st.buf.is_empty() {
                        let rem = std::mem::take(&mut st.buf);
                        if let Some(out) = process_sse_line(&rem, &mut st) {
                            return Some((Ok(out), st));
                        }
                    }
                }
                Err(_) => {
                    st.done_sent = true;
                    return Some((Ok(stream_failure("Anthropic SSE akışı boşta kalma zaman aşımına uğradı", "stream_idle_timeout")), st));
                }
            }
        }
    }))
}

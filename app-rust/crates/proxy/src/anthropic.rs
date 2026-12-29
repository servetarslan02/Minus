//! Anthropic Messages API (`/v1/messages`) <-> OpenAI dönüşümü + tool healing.

use minus_agent::heal_tool_arguments;
use minus_core::now_ms;
use serde_json::{json, Value};

pub(crate) fn is_safe_proxy_image_url(url: &str) -> bool {
    let u = url.trim();
    let low = u.to_ascii_lowercase();
    if low.starts_with("data:image/") {
        return true;
    }
    let rest = if let Some(r) = low.strip_prefix("https://") {
        r
    } else if let Some(r) = low.strip_prefix("http://") {
        r
    } else {
        return false;
    };
    let host = rest
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .rsplit('@')
        .next()
        .unwrap_or("");
    let host_no_port = if host.starts_with('[') {
        host.split(']').next().unwrap_or("").trim_start_matches('[')
    } else {
        host.split(':').next().unwrap_or("")
    };
    !(host_no_port.is_empty()
        || host_no_port == "localhost"
        || host_no_port.ends_with(".localhost")
        || host_no_port == "::1"
        || host_no_port == "0.0.0.0"
        || host_no_port.starts_with("127.")
        || host_no_port.starts_with("169.254."))
}

pub fn anthropic_to_openai_request(req: &Value, default_model: &str) -> Value {
    let model = req
        .get("model")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(default_model);
    let mut messages: Vec<Value> = Vec::new();

    if let Some(sys) = req.get("system") {
        let sys_text = if let Some(s) = sys.as_str() {
            s.to_string()
        } else if let Some(arr) = sys.as_array() {
            arr.iter()
                .filter_map(|b| b.get("text").and_then(|t| t.as_str()))
                .collect::<Vec<_>>()
                .join("\n\n")
        } else {
            String::new()
        };
        if !sys_text.is_empty() {
            messages.push(json!({ "role": "system", "content": sys_text }));
        }
    }

    if let Some(arr) = req.get("messages").and_then(|v| v.as_array()) {
        for m in arr {
            let role = m.get("role").and_then(|v| v.as_str()).unwrap_or("user");
            match m.get("content") {
                Some(Value::String(s)) => messages.push(json!({ "role": role, "content": s })),
                Some(Value::Array(blocks)) => {
                    let mut text_parts = Vec::new();
                    let mut image_parts = Vec::new();
                    let mut tool_calls = Vec::new();
                    let mut tool_results = Vec::new();
                    for b in blocks {
                        match b.get("type").and_then(|v| v.as_str()) {
                            Some("text") => {
                                if let Some(t) = b.get("text").and_then(|v| v.as_str()) {
                                    text_parts.push(t.to_string());
                                }
                            }
                            Some("image") => {
                                if let Some(src) = b.get("source") {
                                    let stype = src.get("type").and_then(|v| v.as_str()).unwrap_or("");
                                    if stype == "base64" {
                                        let media = src
                                            .get("media_type")
                                            .and_then(|v| v.as_str())
                                            .unwrap_or("image/png");
                                        if let Some(data) = src.get("data").and_then(|v| v.as_str()) {
                                            image_parts.push(json!({
                                                "type": "image_url",
                                                "image_url": { "url": format!("data:{media};base64,{data}") }
                                            }));
                                        }
                                    } else if stype == "url"
                                        && let Some(u) = src.get("url").and_then(|v| v.as_str())
                                        && is_safe_proxy_image_url(u)
                                    {
                                        image_parts.push(json!({
                                            "type": "image_url",
                                            "image_url": { "url": u }
                                        }));
                                    }
                                }
                            }
                            Some("tool_use") => {
                                let id = b.get("id").and_then(|v| v.as_str()).unwrap_or("call_0");
                                let name = b.get("name").and_then(|v| v.as_str()).unwrap_or("");
                                let input = b.get("input").cloned().unwrap_or_else(|| json!({}));
                                tool_calls.push(json!({
                                    "id": id,
                                    "type": "function",
                                    "function": {
                                        "name": name,
                                        "arguments": serde_json::to_string(&input).unwrap_or_else(|_| "{}".into())
                                    }
                                }));
                            }
                            Some("tool_result") => {
                                let id = b.get("tool_use_id").and_then(|v| v.as_str()).unwrap_or("call_0");
                                let is_err = b.get("is_error").and_then(|v| v.as_bool()).unwrap_or(false);
                                let mut c = match b.get("content") {
                                    Some(Value::String(s)) => s.clone(),
                                    Some(Value::Array(items)) => {
                                        let joined = items
                                            .iter()
                                            .filter_map(|it| it.get("text").and_then(|t| t.as_str()))
                                            .collect::<Vec<_>>()
                                            .join("\n");
                                        if joined.is_empty() {
                                            Value::Array(items.clone()).to_string()
                                        } else {
                                            joined
                                        }
                                    }
                                    Some(v) => v.to_string(),
                                    None => String::new(),
                                };
                                if is_err && !c.starts_with("[tool_error]") {
                                    c = format!("[tool_error] {c}");
                                }
                                tool_results.push(json!({ "role": "tool", "tool_call_id": id, "content": c }));
                            }
                            _ => {}
                        }
                    }
                    // OpenAI protokolü gereği `tool` mesajları, takip eden `user` metninden önce gelmelidir.
                    messages.extend(tool_results);
                    if !text_parts.is_empty() || !image_parts.is_empty() || !tool_calls.is_empty() {
                        let content_val = if !image_parts.is_empty() {
                            let mut parts: Vec<Value> = Vec::with_capacity(image_parts.len() + 1);
                            if !text_parts.is_empty() {
                                parts.push(json!({ "type": "text", "text": text_parts.join("\n") }));
                            }
                            parts.extend(image_parts);
                            Value::Array(parts)
                        } else if text_parts.is_empty() {
                            Value::Null
                        } else {
                            json!(text_parts.join("\n"))
                        };
                        let mut msg = json!({
                            "role": role,
                            "content": content_val
                        });
                        if !tool_calls.is_empty() {
                            msg["tool_calls"] = Value::Array(tool_calls);
                        }
                        messages.push(msg);
                    }
                }
                _ => {}
            }
        }
    }

    let mut out = json!({
        "model": model,
        "messages": messages,
        "stream": req.get("stream").and_then(|v| v.as_bool()).unwrap_or(false),
    });
    if let Some(mt) = req.get("max_tokens").and_then(|v| v.as_u64()) {
        out["max_tokens"] = json!(mt);
    }
    if let Some(temp) = req.get("temperature").and_then(|v| v.as_f64()) {
        out["temperature"] = json!(temp);
    }
    if let Some(tp) = req.get("top_p").and_then(|v| v.as_f64()) {
        out["top_p"] = json!(tp);
    }
    if let Some(stops) = req.get("stop_sequences").and_then(|v| v.as_array())
        && !stops.is_empty()
    {
        out["stop"] = Value::Array(stops.clone());
    }
    if let Some(tools) = req.get("tools").and_then(|v| v.as_array()) {
        let mapped: Vec<Value> = tools
            .iter()
            .map(|t| {
                json!({
                    "type": "function",
                    "function": {
                        "name": t.get("name").and_then(|v| v.as_str()).unwrap_or(""),
                        "description": t.get("description").and_then(|v| v.as_str()).unwrap_or(""),
                        "parameters": t.get("input_schema").cloned().unwrap_or_else(|| json!({"type":"object","properties":{}}))
                    }
                })
            })
            .collect();
        if !mapped.is_empty() {
            out["tools"] = Value::Array(mapped);
        }
    }
    if let Some(tc) = req.get("tool_choice")
        && let Some(tc_type) = tc.get("type").and_then(|v| v.as_str())
    {
        match tc_type {
            "auto" => out["tool_choice"] = json!("auto"),
            "any" => out["tool_choice"] = json!("required"),
            "none" => out["tool_choice"] = json!("none"),
            "tool" => {
                if let Some(name) = tc.get("name").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
                    out["tool_choice"] = json!({ "type": "function", "function": { "name": name } });
                }
            }
            _ => {}
        }
    }
    out
}

pub fn openai_to_anthropic_response(resp: &Value, model: &str) -> (Value, u32) {
    let msg = resp.pointer("/choices/0/message").cloned().unwrap_or(json!({}));
    let mut blocks: Vec<Value> = Vec::new();
    let mut healed_count = 0u32;

    if let Some(rc) = msg
        .get("reasoning_content")
        .or_else(|| msg.get("reasoning"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
    {
        blocks.push(json!({ "type": "thinking", "thinking": rc }));
    }
    if let Some(ct) = msg.get("content").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
        blocks.push(json!({ "type": "text", "text": ct }));
    }

    let mut has_tools = false;
    if let Some(tcs) = msg.get("tool_calls").and_then(|v| v.as_array()) {
        for (i, tc) in tcs.iter().enumerate() {
            has_tools = true;
            let id = tc
                .get("id")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
                .unwrap_or_else(|| format!("toolu_{}_{}", now_ms(), i));
            let name = tc.pointer("/function/name").and_then(|v| v.as_str()).unwrap_or("");
            let raw_args = tc.pointer("/function/arguments").and_then(|v| v.as_str()).unwrap_or("{}");
            let input = match heal_tool_arguments(raw_args) {
                Ok((val, healed)) => {
                    if healed {
                        healed_count += 1;
                    }
                    val
                }
                Err(_) => json!({ "_raw": raw_args }),
            };
            blocks.push(json!({ "type": "tool_use", "id": id, "name": name, "input": input }));
        }
    }

    let in_tok = resp.pointer("/usage/prompt_tokens").and_then(|v| v.as_u64()).unwrap_or(0);
    let out_tok = resp.pointer("/usage/completion_tokens").and_then(|v| v.as_u64()).unwrap_or(0);
    let cached_tok = resp
        .pointer("/usage/prompt_tokens_details/cached_tokens")
        .and_then(|v| v.as_u64())
        .unwrap_or(0);

    let finish_reason = resp
        .pointer("/choices/0/finish_reason")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let stop_reason = if has_tools {
        "tool_use"
    } else if finish_reason == "length" {
        "max_tokens"
    } else {
        "end_turn"
    };

    let out = json!({
        "id": format!("msg_{}", now_ms()),
        "type": "message",
        "role": "assistant",
        "model": model,
        "content": blocks,
        "stop_reason": stop_reason,
        "stop_sequence": Value::Null,
        "usage": {
            "input_tokens": in_tok,
            "output_tokens": out_tok,
            "cache_read_input_tokens": cached_tok
        }
    });
    (out, healed_count)
}

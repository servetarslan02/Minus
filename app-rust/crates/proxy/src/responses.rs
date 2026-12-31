//! OpenAI Responses API (`/v1/responses` — Codex CLI) <-> Chat Completions dönüşümü.

use minus_agent::heal_tool_arguments;
use minus_core::now_ms;
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};

static RESP_CALL_SEQ: AtomicU64 = AtomicU64::new(1);

fn next_resp_call_id() -> String {
    format!("call_{}_{}", now_ms(), RESP_CALL_SEQ.fetch_add(1, Ordering::Relaxed))
}

pub fn responses_to_chat_request(req: &Value, default_model: &str) -> Value {
    let model = req
        .get("model")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(default_model);
    let mut messages: Vec<Value> = Vec::new();

    if let Some(inst) = req.get("instructions").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
        messages.push(json!({ "role": "system", "content": inst }));
    }

    match req.get("input") {
        Some(Value::String(s)) => messages.push(json!({ "role": "user", "content": s })),
        Some(Value::Array(items)) => {
            let mut pending_call_ids: VecDeque<String> = VecDeque::new();
            for item in items {
                let itype = item.get("type").and_then(|v| v.as_str()).unwrap_or("message");
                match itype {
                    "function_call" => {
                        let call_id = item
                            .get("call_id")
                            .and_then(|v| v.as_str())
                            .map(str::trim)
                            .filter(|s| !s.is_empty() && !s.chars().any(|c| c.is_control()))
                            .map(str::to_string)
                            .unwrap_or_else(next_resp_call_id);
                        pending_call_ids.push_back(call_id.clone());
                        let name = item.get("name").and_then(|v| v.as_str()).unwrap_or("");
                        let args = match item.get("arguments") {
                            Some(Value::String(s)) => s.clone(),
                            Some(v) if !v.is_null() => serde_json::to_string(v).unwrap_or_else(|_| "{}".into()),
                            _ => "{}".to_string(),
                        };
                        let tc = json!({
                            "id": call_id,
                            "type": "function",
                            "function": { "name": name, "arguments": args }
                        });
                        // Ardışık function_call öğelerini tek bir assistant mesajında birleştir (HTTP 400 önler)
                        let merged = if let Some(last) = messages.last_mut()
                            && last.get("role").and_then(|v| v.as_str()) == Some("assistant")
                            && let Some(arr) = last.get_mut("tool_calls").and_then(|v| v.as_array_mut())
                        {
                            arr.push(tc.clone());
                            true
                        } else {
                            false
                        };
                        if !merged {
                            messages.push(json!({
                                "role": "assistant",
                                "content": Value::Null,
                                "tool_calls": [tc]
                            }));
                        }
                    }
                    "function_call_output" => {
                        let explicit_id = item
                            .get("call_id")
                            .and_then(|v| v.as_str())
                            .map(str::trim)
                            .filter(|s| !s.is_empty() && !s.chars().any(|c| c.is_control()));
                        let call_id = if let Some(eid) = explicit_id {
                            if let Some(pos) = pending_call_ids.iter().position(|p| p == eid) {
                                pending_call_ids.remove(pos);
                            }
                            eid.to_string()
                        } else {
                            pending_call_ids.pop_front().unwrap_or_else(next_resp_call_id)
                        };
                        let mut extra_images: Vec<Value> = Vec::new();
                        let output = match item.get("output") {
                            Some(Value::String(s)) => s.clone(),
                            Some(Value::Array(parts)) => {
                                let mut texts = Vec::new();
                                for p in parts {
                                    let ptype = p.get("type").and_then(|v| v.as_str()).unwrap_or("");
                                    if ptype == "input_image" {
                                        if let Some(u) = p
                                            .get("image_url")
                                            .and_then(|v| v.as_str().or_else(|| v.get("url").and_then(|x| x.as_str())))
                                            && crate::anthropic::is_safe_proxy_image_url(u)
                                        {
                                            extra_images.push(json!({
                                                "type": "image_url",
                                                "image_url": { "url": u }
                                            }));
                                            texts.push("[Görsel eklendi]".to_string());
                                        }
                                    } else if let Some(t) = p.get("text").and_then(|t| t.as_str()) {
                                        texts.push(t.to_string());
                                    }
                                }
                                if texts.is_empty() {
                                    Value::Array(parts.clone()).to_string()
                                } else {
                                    texts.join("\n")
                                }
                            }
                            Some(v) if !v.is_null() => v.to_string(),
                            _ => String::new(),
                        };
                        messages.push(json!({ "role": "tool", "tool_call_id": call_id, "content": output }));
                        if !extra_images.is_empty() {
                            messages.push(json!({ "role": "user", "content": extra_images }));
                        }
                    }
                    _ => {
                        let role = item.get("role").and_then(|v| v.as_str()).unwrap_or("user");
                        match item.get("content") {
                            Some(Value::String(s)) if !s.is_empty() => {
                                messages.push(json!({ "role": role, "content": s }));
                            }
                            Some(Value::Array(parts)) => {
                                let mut text_parts: Vec<String> = Vec::new();
                                let mut image_parts: Vec<Value> = Vec::new();
                                for p in parts {
                                    let ptype = p.get("type").and_then(|v| v.as_str()).unwrap_or("");
                                    if ptype == "input_image" {
                                        if let Some(u) = p
                                            .get("image_url")
                                            .and_then(|v| v.as_str().or_else(|| v.get("url").and_then(|x| x.as_str())))
                                            && crate::anthropic::is_safe_proxy_image_url(u)
                                        {
                                            image_parts.push(json!({
                                                "type": "image_url",
                                                "image_url": { "url": u }
                                            }));
                                        }
                                    } else if let Some(t) = p.get("text").and_then(|v| v.as_str()) {
                                        text_parts.push(t.to_string());
                                    }
                                }
                                if !image_parts.is_empty() {
                                    let mut content_arr = Vec::with_capacity(image_parts.len() + 1);
                                    if !text_parts.is_empty() {
                                        content_arr.push(json!({ "type": "text", "text": text_parts.join("\n") }));
                                    }
                                    content_arr.extend(image_parts);
                                    messages.push(json!({ "role": role, "content": content_arr }));
                                } else if !text_parts.is_empty() {
                                    messages.push(json!({ "role": role, "content": text_parts.join("\n") }));
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
        _ => {}
    }

    let is_stream = req.get("stream").and_then(|v| v.as_bool()).unwrap_or(false);
    let mut out = json!({
        "model": model,
        "messages": messages,
        "stream": is_stream,
    });
    if is_stream {
        out["stream_options"] = json!({ "include_usage": true });
    }
    if let Some(mt) = req.get("max_output_tokens").and_then(|v| v.as_u64()) {
        out["max_tokens"] = json!(mt);
    }
    if let Some(temp) = req.get("temperature").and_then(|v| v.as_f64()) {
        out["temperature"] = json!(temp);
    }
    if let Some(tp) = req.get("top_p").and_then(|v| v.as_f64()) {
        out["top_p"] = json!(tp);
    }
    if let Some(tools) = req.get("tools").and_then(|v| v.as_array()) {
        let mapped: Vec<Value> = tools
            .iter()
            .filter_map(|t| {
                let name = t.get("name").or_else(|| t.pointer("/function/name")).and_then(|v| v.as_str())?;
                Some(json!({
                    "type": "function",
                    "function": {
                        "name": name,
                        "description": t.get("description").or_else(|| t.pointer("/function/description")).and_then(|v| v.as_str()).unwrap_or(""),
                        "parameters": t.get("parameters").or_else(|| t.pointer("/function/parameters")).cloned().unwrap_or_else(|| json!({"type":"object","properties":{}}))
                    }
                }))
            })
            .collect();
        if !mapped.is_empty() {
            out["tools"] = Value::Array(mapped);
        }
    }
    if let Some(tc) = req.get("tool_choice") {
        if let Some(s) = tc.as_str() {
            if matches!(s, "auto" | "required" | "none") {
                out["tool_choice"] = json!(s);
            }
        } else if tc.get("type").and_then(|v| v.as_str()) == Some("function")
            && let Some(name) = tc.get("name").or_else(|| tc.pointer("/function/name")).and_then(|v| v.as_str())
            && !name.is_empty()
        {
            out["tool_choice"] = json!({ "type": "function", "function": { "name": name } });
        }
    }
    out
}

pub fn chat_to_responses_output(resp: &Value, model: &str) -> (Value, u32) {
    let msg = resp.pointer("/choices/0/message").cloned().unwrap_or(json!({}));
    let mut output: Vec<Value> = Vec::new();
    let mut healed_count = 0u32;

    if let Some(rc) = msg
        .get("reasoning_content")
        .or_else(|| msg.get("reasoning"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
    {
        output.push(json!({
            "id": format!("rs_{}_{}", now_ms(), RESP_CALL_SEQ.fetch_add(1, Ordering::Relaxed)),
            "type": "reasoning",
            "status": "completed",
            "summary": [{ "type": "summary_text", "text": rc }]
        }));
    }
    if let Some(ct) = msg.get("content").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
        output.push(json!({
            "id": format!("msg_{}_{}", now_ms(), RESP_CALL_SEQ.fetch_add(1, Ordering::Relaxed)),
            "type": "message",
            "status": "completed",
            "role": "assistant",
            "content": [{ "type": "output_text", "text": ct }]
        }));
    }
    if let Some(tcs) = msg.get("tool_calls").and_then(|v| v.as_array()) {
        for (i, tc) in tcs.iter().enumerate() {
            let call_id = tc
                .get("id")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
                .unwrap_or_else(|| {
                    format!(
                        "fc_{}_{}_{}",
                        now_ms(),
                        RESP_CALL_SEQ.fetch_add(1, Ordering::Relaxed),
                        i
                    )
                });
            let name = tc.pointer("/function/name").and_then(|v| v.as_str()).unwrap_or("");
            let args_str = match tc.pointer("/function/arguments") {
                Some(Value::String(raw_args)) => match heal_tool_arguments(raw_args) {
                    Ok((val, healed)) => {
                        if healed {
                            healed_count += 1;
                        }
                        serde_json::to_string(&val).unwrap_or_else(|_| "{}".into())
                    }
                    Err(e) => {
                        eprintln!("[minus-proxy] responses heal_tool_arguments hatası ({name}): {e}");
                        raw_args.clone()
                    }
                },
                Some(v) if !v.is_null() => serde_json::to_string(v).unwrap_or_else(|_| "{}".into()),
                _ => "{}".to_string(),
            };
            output.push(json!({
                "id": call_id,
                "type": "function_call",
                "call_id": call_id,
                "name": name,
                "arguments": args_str,
                "status": "completed"
            }));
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
    let (status, incomplete_details) = if finish_reason == "length" {
        ("incomplete", json!({ "reason": "max_output_tokens" }))
    } else if finish_reason == "content_filter" {
        ("incomplete", json!({ "reason": "content_filter" }))
    } else {
        ("completed", Value::Null)
    };
    let out = json!({
        "id": format!("resp_{}_{}", now_ms(), RESP_CALL_SEQ.fetch_add(1, Ordering::Relaxed)),
        "object": "response",
        "status": status,
        "incomplete_details": incomplete_details,
        "model": model,
        "output": output,
        "usage": {
            "input_tokens": in_tok,
            "output_tokens": out_tok,
            "total_tokens": in_tok + out_tok,
            "input_tokens_details": { "cached_tokens": cached_tok }
        }
    });
    (out, healed_count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn responses_call_ids_use_monotonic_counter_and_pair_outputs() {
        let req = json!({
            "model": "qwen4",
            "input": [
                { "type": "function_call", "name": "a", "arguments": "{}" },
                { "type": "function_call", "call_id": "", "name": "b", "arguments": "{}" },
                { "type": "function_call_output", "output": "ok_a" },
                { "type": "function_call_output", "call_id": "", "output": "ok_b" }
            ]
        });
        let chat = responses_to_chat_request(&req, "qwen4");
        let msgs = chat["messages"].as_array().unwrap();
        let tcs = msgs[0]["tool_calls"].as_array().unwrap();
        let id1 = tcs[0]["id"].as_str().unwrap();
        let id2 = tcs[1]["id"].as_str().unwrap();
        assert_ne!(id1, "call_0");
        assert_ne!(id2, "call_0");
        assert_ne!(id1, id2);
        assert_eq!(msgs[1]["tool_call_id"].as_str().unwrap(), id1);
        assert_eq!(msgs[2]["tool_call_id"].as_str().unwrap(), id2);
    }

    #[test]
    fn p11_responses_preserves_object_arguments_finish_reason_stream_options_and_unique_ids() {
        let req = json!({
            "model": "qwen4",
            "stream": true,
            "input": [
                { "type": "function_call", "call_id": "c1", "name": "read", "arguments": { "path": "a.rs" } },
                {
                    "type": "function_call_output",
                    "call_id": "c1",
                    "output": [
                        { "type": "input_text", "text": "ok" },
                        { "type": "input_image", "image_url": "data:image/png;base64,iVBORw0KGgo=" }
                    ]
                }
            ]
        });
        let chat = responses_to_chat_request(&req, "qwen4");
        assert_eq!(chat["stream_options"]["include_usage"], json!(true));
        let args_s = chat["messages"][0]["tool_calls"][0]["function"]["arguments"].as_str().unwrap();
        assert!(args_s.contains("a.rs"), "nesne arguments korunmalı: {args_s}");
        assert_eq!(chat["messages"].as_array().unwrap().len(), 3, "görsel mesajı eklenmeli");

        let chat_resp = json!({
            "choices": [{
                "finish_reason": "length",
                "message": {
                    "content": "kesildi",
                    "tool_calls": [{
                        "function": { "name": "write", "arguments": { "k": "v" } }
                    }]
                }
            }]
        });
        let (r1, _) = chat_to_responses_output(&chat_resp, "qwen4");
        let (r2, _) = chat_to_responses_output(&chat_resp, "qwen4");
        assert_eq!(r1["status"], json!("incomplete"));
        assert_eq!(r1["incomplete_details"]["reason"], json!("max_output_tokens"));
        assert_ne!(r1["id"], r2["id"], "ardışık yanıt ID'leri çakışmamalı");
        let fc_args = r1["output"][1]["arguments"].as_str().unwrap();
        assert!(fc_args.contains("\"k\":\"v\""), "nesne arguments korunmalı: {fc_args}");
    }
}

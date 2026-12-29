//! OpenAI Responses API (`/v1/responses` — Codex CLI) <-> Chat Completions dönüşümü.

use minus_agent::heal_tool_arguments;
use minus_core::now_ms;
use serde_json::{json, Value};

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
            for item in items {
                let itype = item.get("type").and_then(|v| v.as_str()).unwrap_or("message");
                match itype {
                    "function_call" => {
                        let call_id = item.get("call_id").and_then(|v| v.as_str()).unwrap_or("call_0");
                        let name = item.get("name").and_then(|v| v.as_str()).unwrap_or("");
                        let args = item.get("arguments").and_then(|v| v.as_str()).unwrap_or("{}");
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
                        let call_id = item.get("call_id").and_then(|v| v.as_str()).unwrap_or("call_0");
                        let output = match item.get("output") {
                            Some(Value::String(s)) => s.clone(),
                            Some(Value::Array(parts)) => {
                                let joined = parts
                                    .iter()
                                    .filter_map(|p| p.get("text").and_then(|t| t.as_str()))
                                    .collect::<Vec<_>>()
                                    .join("\n");
                                if joined.is_empty() {
                                    Value::Array(parts.clone()).to_string()
                                } else {
                                    joined
                                }
                            }
                            Some(v) if !v.is_null() => v.to_string(),
                            _ => String::new(),
                        };
                        messages.push(json!({ "role": "tool", "tool_call_id": call_id, "content": output }));
                    }
                    _ => {
                        let role = item.get("role").and_then(|v| v.as_str()).unwrap_or("user");
                        let content = match item.get("content") {
                            Some(Value::String(s)) => s.clone(),
                            Some(Value::Array(parts)) => parts
                                .iter()
                                .filter_map(|p| p.get("text").and_then(|t| t.as_str()))
                                .collect::<Vec<_>>()
                                .join("\n"),
                            _ => String::new(),
                        };
                        if !content.is_empty() {
                            messages.push(json!({ "role": role, "content": content }));
                        }
                    }
                }
            }
        }
        _ => {}
    }

    let mut out = json!({
        "model": model,
        "messages": messages,
        "stream": req.get("stream").and_then(|v| v.as_bool()).unwrap_or(false),
    });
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
            "id": format!("rs_{}", now_ms()),
            "type": "reasoning",
            "status": "completed",
            "summary": [{ "type": "summary_text", "text": rc }]
        }));
    }
    if let Some(ct) = msg.get("content").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
        output.push(json!({
            "id": format!("msg_{}", now_ms()),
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
                .unwrap_or_else(|| format!("fc_{}_{}", now_ms(), i));
            let name = tc.pointer("/function/name").and_then(|v| v.as_str()).unwrap_or("");
            let raw_args = tc.pointer("/function/arguments").and_then(|v| v.as_str()).unwrap_or("{}");
            let args_str = match heal_tool_arguments(raw_args) {
                Ok((val, healed)) => {
                    if healed {
                        healed_count += 1;
                    }
                    serde_json::to_string(&val).unwrap_or_else(|_| "{}".into())
                }
                Err(_) => raw_args.to_string(),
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
    let out = json!({
        "id": format!("resp_{}", now_ms()),
        "object": "response",
        "status": "completed",
        "model": model,
        "output": output,
        "usage": { "input_tokens": in_tok, "output_tokens": out_tok, "total_tokens": in_tok + out_tok }
    });
    (out, healed_count)
}

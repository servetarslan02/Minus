//! Anthropic biçimine ve biçiminden çeviri.

use super::*;

mod messages;
mod stream_convert;
pub(super) use stream_convert::anthropic_sse_to_openai_stream;
use messages::*;
mod tool_defs;
use tool_defs::*;

/// Anthropic boş ya da yalnızca boşluktan oluşan metni reddeder.
pub(super) const EMPTY_TEXT: &str = "…";

/// OpenAI Chat Completions isteğini Anthropic `/v1/messages` biçimine dönüştürür.
pub fn openai_to_anthropic_payload(payload: &Value) -> Value {
    let model = payload
        .get("model")
        .and_then(|v| v.as_str())
        .unwrap_or_else(|| default_model_for("anthropic"));
    let stream = payload.get("stream").and_then(|v| v.as_bool()).unwrap_or(false);
    let effort = payload
        .pointer("/chat_template_kwargs/reasoning_effort")
        .or_else(|| payload.get("reasoning_effort"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let uses_budget = claude_takes_thinking_budget(model);
    // Bütçeli modeller düşünme bölümünü araç sonucuyla birlikte geri ister. Geçmişte saklanmadığı için araç turları
    // düşünmeden sürer; aksi halde ilk araçtan sonraki istek 400 alır.
    let in_tool_loop = payload.pointer("/messages").and_then(Value::as_array).and_then(|m| m.last()).is_some_and(|m| m["role"] == "tool");
    let thinking_budget: Option<u64> = match effort.as_str() {
        _ if !uses_budget || in_tool_loop => None,
        "low" => Some(1024),
        "medium" => Some(2048),
        "high" => Some(4096),
        "xhigh" => Some(8192),
        _ => None,
    };
    let mut max_tokens = payload
        .get("max_tokens")
        .and_then(|v| v.as_u64())
        .unwrap_or(if uses_budget { 8192 } else { 32_000 });
    if let Some(b) = thinking_budget
        && max_tokens <= b {
            max_tokens = b + 4096;
        }

    let (sys_parts, anth_msgs) = convert_messages(payload);
    let mut req = json!({
        "model": model,
        "max_tokens": max_tokens,
        "stream": stream,
        "messages": anth_msgs
    });
    if let Some(budget) = thinking_budget {
        req["thinking"] = json!({ "type": "enabled", "budget_tokens": budget });
    }
    if !uses_budget {
        let level = match effort.as_str() {
            "off" | "none" => Some("low"),
            // "xhigh" Opus 4.7 ile geldi.
            "xhigh" if model.contains("-4-6") => Some("high"),
            "low" | "medium" | "high" | "xhigh" => Some(effort.as_str()),
            _ => None,
        };
        if let Some(level) = level {
            req["output_config"] = json!({ "effort": level });
            if !matches!(effort.as_str(), "off" | "none") {
                req["thinking"] = json!({ "type": "adaptive", "display": "summarized" });
            }
        }
    }
    if !sys_parts.is_empty() {
        req["system"] = json!(sys_parts.join("\n\n"));
    }
    convert_tools(&mut req, payload);
    req
}

pub(super) fn extract_text_value(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(arr)) => arr
            .iter()
            .filter_map(|x| x.get("text").and_then(|t| t.as_str()))
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

/// Anthropic'in tek parça yanıtı; araç çağrıları ve bitiş nedeni de taşınır.
pub(super) fn anthropic_reply_to_openai(val: &Value) -> Value {
    let text = val
        .get("content")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|b| b.get("text").and_then(|t| t.as_str()))
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default();
    let calls: Vec<Value> = val["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|b| b["type"] == "tool_use")
        .map(|b| json!({ "id": b["id"], "type": "function", "function": { "name": b["name"], "arguments": b["input"].to_string() } }))
        .collect();
    let finish = match val["stop_reason"].as_str() {
        Some("max_tokens") => "length",
        Some("tool_use") => "tool_calls",
        _ => "stop",
    };
    let mut out = json!({ "choices": [{ "message": { "role": "assistant", "content": text }, "finish_reason": finish }] });
    if !calls.is_empty() {
        out["choices"][0]["message"]["tool_calls"] = json!(calls);
    }
    if let Some(u) = val.get("usage") {
        let prompt_tokens = u.get("input_tokens").and_then(|v| v.as_u64()).unwrap_or(0);
        let completion_tokens = u.get("output_tokens").and_then(|v| v.as_u64()).unwrap_or(0);
        out["usage"] = json!({
            "prompt_tokens": prompt_tokens,
            "completion_tokens": completion_tokens,
            "total_tokens": prompt_tokens.saturating_add(completion_tokens)
        });
    }
    out
}

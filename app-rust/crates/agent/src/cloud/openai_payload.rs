//! OpenAI uyumlu istek gövdesini modele göre düzeltir.

use super::*;

/// OpenAI'nin düşünen modelleri (o serisi, GPT-5 ve sonrası) `max_tokens` ile örnekleme ayarlarını reddeder.
pub(super) fn is_openai_reasoning_model(model: &str) -> bool {
    let generation = |rest: &str| rest.chars().take_while(char::is_ascii_digit).collect::<String>().parse::<u32>().ok();
    model.strip_prefix("gpt-").and_then(generation).is_some_and(|n| n >= 5) || model.strip_prefix('o').and_then(generation).is_some()
}

/// Sabit düşünme bütçesi isteyen eski Claude modelleri. Yenileri bütçeyi reddeder, yalnızca efor alır.
pub(super) fn claude_takes_thinking_budget(model: &str) -> bool {
    ["claude-3", "-4-0", "-4-1", "-4-5", "-4-2025"].iter().any(|old| model.contains(old))
}

/// Bulut OpenAI uyumlu uçlar için yerel llama.cpp alanlarını (`cache_prompt`, `chat_template_kwargs`) temizler,
/// destekleyen modellerde `reasoning_effort` aktarır ve Gemini 3.x için eksik `thought_signature` alanlarını tamamlar.
pub fn sanitize_openai_cloud_payload(payload: &Value, provider: &str) -> Value {
    let effort = payload
        .pointer("/chat_template_kwargs/reasoning_effort")
        .or_else(|| payload.get("reasoning_effort"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let model_low = payload
        .get("model")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let mut out = payload.clone();
    if let Some(obj) = out.as_object_mut() {
        obj.remove("cache_prompt");
        obj.remove("chat_template_kwargs");
        if obj.get("tools").and_then(Value::as_array).is_some_and(Vec::is_empty) {
            obj.remove("tools");
            obj.remove("tool_choice");
        }
        let openai_reasoning = provider.eq_ignore_ascii_case("openai") && is_openai_reasoning_model(&model_low);
        if openai_reasoning {
            if let Some(limit) = obj.remove("max_tokens") {
                obj.insert("max_completion_tokens".into(), limit);
            }
            for key in ["temperature", "top_p", "presence_penalty", "frequency_penalty"] {
                obj.remove(key);
            }
        }
        let is_streaming = obj.get("stream").and_then(|v| v.as_bool()).unwrap_or(false);
        let supports_stream_options = is_streaming
            && !provider.eq_ignore_ascii_case("gemini")
            && !provider.eq_ignore_ascii_case("anthropic")
            && !provider.eq_ignore_ascii_case("cloudflare");
        if !supports_stream_options {
            obj.remove("stream_options");
        }
        obj.remove("reasoning_effort");
        let mapped_effort = match effort.as_str() {
            "low" => Some("low"),
            "medium" => Some("medium"),
            "high" => Some("high"),
            "xhigh" => Some("high"),
            _ => None,
        };
        if let Some(eff) = mapped_effort.filter(|_| provider.eq_ignore_ascii_case("gemini") || openai_reasoning) {
            obj.insert("reasoning_effort".to_string(), json!(eff));
        }
        if provider.eq_ignore_ascii_case("gemini")
            && let Some(msgs) = obj.get_mut("messages").and_then(|v| v.as_array_mut()) {
                for m in msgs {
                    if m.get("role").and_then(|v| v.as_str()) == Some("assistant")
                        && let Some(tcs) = m.get_mut("tool_calls").and_then(|v| v.as_array_mut()) {
                            for tc in tcs {
                                let has_sig = tc
                                    .pointer("/extra_content/google/thought_signature")
                                    .and_then(|v| v.as_str())
                                    .map(|s| !s.is_empty())
                                    .unwrap_or(false);
                                if !has_sig {
                                    tc["extra_content"] = json!({
                                        "google": { "thought_signature": "skip_thought_signature_validator" }
                                    });
                                }
                            }
                        }
                }
            }
    }
    out
}

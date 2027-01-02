//! İletilerin token sayısını tahmin eder.

use super::*;

pub const DEFAULT_IMAGE_TOKENS: usize = 1024;

pub const LOW_DETAIL_IMAGE_TOKENS: usize = 256;

pub(super) fn estimate_single_message_tokens_with_image_budget(m: &Value, default_image_tokens: usize) -> usize {
    // Her mesajın chat şablonu başlık/kapanış maliyeti (~4 token)
    let mut t: usize = 4;
    if let Some(name) = m.get("name").and_then(|v| v.as_str()) {
        t += estimate_tokens(name);
    }
    if let Some(tc_id) = m.get("tool_call_id").and_then(|v| v.as_str()) {
        t += estimate_tokens(tc_id);
    }
    t += match m.get("content") {
        Some(Value::String(s)) => estimate_tokens(s),
        Some(Value::Array(arr)) => arr
            .iter()
            .map(|part| {
                if let Some(txt) = part.get("text").and_then(|v| v.as_str()) {
                    estimate_tokens(txt)
                } else if part.get("image_url").is_some()
                    || part.get("type").and_then(|v| v.as_str()) == Some("image")
                {
                    let detail = part
                        .pointer("/image_url/detail")
                        .or_else(|| part.get("detail"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    if detail.eq_ignore_ascii_case("low") {
                        LOW_DETAIL_IMAGE_TOKENS
                    } else {
                        default_image_tokens
                    }
                } else if part.get("input_audio").is_some()
                    || part.get("audio").is_some()
                    || part.get("type").and_then(|v| v.as_str()) == Some("input_audio")
                {
                    part.pointer("/input_audio/data")
                        .and_then(|v| v.as_str())
                        .map(|d| (d.len() / 128).clamp(256, 4096))
                        .unwrap_or(512)
                } else {
                    0
                }
            })
            .sum(),
        _ => 0,
    };
    if m.get("audio").is_some_and(|v| !v.is_null()) {
        t += 512;
    }
    if let Some(rc) = m.get("reasoning_content").and_then(|v| v.as_str()) {
        t += estimate_tokens(rc);
    }
    if let Some(tcs) = m.get("tool_calls") {
        t += estimate_tokens(&tcs.to_string());
    }
    t
}

/// Mesaj dizisinin tahmini toplam token sayısı (yapılandırılabilir görsel bütçesi ile).
pub fn estimate_messages_tokens_with_image_budget(
    messages: &[Value],
    default_image_tokens: usize,
) -> u64 {
    messages
        .iter()
        .map(|m| estimate_single_message_tokens_with_image_budget(m, default_image_tokens))
        .sum::<usize>() as u64
}

/// Mesaj dizisinin tahmini toplam token sayısı (string + multimodal array + reasoning + tool_calls + şablon çerçevesi).
pub fn estimate_messages_tokens(messages: &[Value]) -> u64 {
    estimate_messages_tokens_with_image_budget(messages, DEFAULT_IMAGE_TOKENS)
}

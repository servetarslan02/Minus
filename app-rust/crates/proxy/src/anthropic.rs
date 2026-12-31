//! Anthropic Messages API (`/v1/messages`) <-> OpenAI dönüşümü + tool healing.

use minus_agent::heal_tool_arguments;
use minus_core::now_ms;
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};

static ANTHROPIC_CALL_SEQ: AtomicU64 = AtomicU64::new(1);

fn next_call_id() -> String {
    format!("call_{}_{}", now_ms(), ANTHROPIC_CALL_SEQ.fetch_add(1, Ordering::Relaxed))
}

const MAX_PROXY_DATA_IMAGE_BYTES: usize = 16 * 1024 * 1024;

pub(crate) fn is_allowed_image_mime(media_type: &str) -> bool {
    matches!(
        media_type.trim().to_ascii_lowercase().as_str(),
        "image/png" | "image/jpeg" | "image/jpg" | "image/webp" | "image/gif"
    )
}

pub(crate) fn is_safe_proxy_image_url(url: &str) -> bool {
    let u = url.trim();
    if u.is_empty() || u.contains('\\') || u.chars().any(|c| c.is_control()) {
        return false;
    }
    let low = u.to_ascii_lowercase();
    if let Some(rest) = low.strip_prefix("data:") {
        if u.len() > MAX_PROXY_DATA_IMAGE_BYTES {
            return false;
        }
        let Some((meta, b64)) = rest.split_once(',') else {
            return false;
        };
        if b64.is_empty() {
            return false;
        }
        let Some(mime) = meta.strip_suffix(";base64") else {
            return false;
        };
        return is_allowed_image_mime(mime);
    }
    let Ok(parsed) = reqwest::Url::parse(u) else {
        return false;
    };
    if !matches!(parsed.scheme(), "http" | "https") {
        return false;
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return false;
    }
    let Some(host_raw) = parsed.host_str() else {
        return false;
    };
    let host = host_raw.trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty()
        || host == "localhost"
        || host.ends_with(".localhost")
        || host == "metadata.google.internal"
        || host.ends_with(".metadata.google.internal")
        || host.ends_with(".local")
        || host.ends_with(".internal")
    {
        return false;
    }
    // Ondalık / hex / sekizlik IPv4 gösterimlerini engelle (ör. 2130706433, 0x7f000001)
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    if !bare.contains(':') && bare.split('.').all(|p| !p.is_empty() && (p.chars().all(|c| c.is_ascii_digit()) || p.starts_with("0x"))) {
        let Ok(v4) = bare.parse::<std::net::Ipv4Addr>() else {
            return false;
        };
        return !is_blocked_proxy_ipv4(v4);
    }
    if let Ok(ip) = bare.parse::<std::net::IpAddr>() {
        return match ip {
            std::net::IpAddr::V4(v4) => !is_blocked_proxy_ipv4(v4),
            std::net::IpAddr::V6(v6) => {
                if let Some(v4) = v6.to_ipv4_mapped() {
                    !is_blocked_proxy_ipv4(v4)
                } else {
                    let seg = v6.segments();
                    let is_ula = (seg[0] & 0xfe00) == 0xfc00;
                    let is_ll = (seg[0] & 0xffc0) == 0xfe80;
                    let is_nat64 = seg[0] == 0x0064 && seg[1] == 0xff9b;
                    let is_6to4 = seg[0] == 0x2002;
                    let is_teredo = seg[0] == 0x2001 && seg[1] == 0x0000;
                    let is_docs = seg[0] == 0x2001 && seg[1] == 0x0db8;
                    let is_v4_compat = seg[0] == 0 && seg[1] == 0 && seg[2] == 0 && seg[3] == 0 && seg[4] == 0 && seg[5] == 0;
                    !(v6.is_loopback()
                        || v6.is_unspecified()
                        || v6.is_multicast()
                        || is_ula
                        || is_ll
                        || is_nat64
                        || is_6to4
                        || is_teredo
                        || is_docs
                        || is_v4_compat)
                }
            }
        };
    }
    true
}

fn is_blocked_proxy_ipv4(v4: std::net::Ipv4Addr) -> bool {
    let o = v4.octets();
    v4.is_loopback()
        || v4.is_private()
        || v4.is_link_local()
        || v4.is_unspecified()
        || v4.is_broadcast()
        || v4.is_multicast()
        || (o[0] == 100 && (64..=127).contains(&o[1]))
        || (o[0] == 192 && o[1] == 0 && o[2] == 0)
        || (o[0] == 198 && (o[1] == 18 || o[1] == 19))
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
        let mut pending_tool_use_ids: VecDeque<String> = VecDeque::new();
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
                                        if is_allowed_image_mime(media)
                                            && let Some(data) = src.get("data").and_then(|v| v.as_str())
                                            && !data.is_empty()
                                            && data.len() <= MAX_PROXY_DATA_IMAGE_BYTES
                                        {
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
                                let id = b
                                    .get("id")
                                    .and_then(|v| v.as_str())
                                    .map(str::trim)
                                    .filter(|s| !s.is_empty() && !s.chars().any(|c| c.is_control()))
                                    .map(str::to_string)
                                    .unwrap_or_else(next_call_id);
                                pending_tool_use_ids.push_back(id.clone());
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
                            Some("thinking") => {
                                if let Some(th) = b.get("thinking").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
                                    text_parts.push(format!("<think>{th}</think>"));
                                }
                            }
                            Some("document") => {
                                let title = b.get("title").and_then(|v| v.as_str()).unwrap_or("belge");
                                if let Some(src) = b.get("source") {
                                    if let Some(txt) = src.get("data").and_then(|v| v.as_str()).filter(|_| {
                                        src.get("type").and_then(|v| v.as_str()) == Some("text")
                                    }) {
                                        text_parts.push(format!("[Belge: {title}]\n{txt}"));
                                    } else {
                                        let media = src.get("media_type").and_then(|v| v.as_str()).unwrap_or("application/octet-stream");
                                        text_parts.push(format!("[Belge eki: {title} ({media})]"));
                                    }
                                }
                            }
                            Some("tool_result") => {
                                let explicit_id = b
                                    .get("tool_use_id")
                                    .and_then(|v| v.as_str())
                                    .map(str::trim)
                                    .filter(|s| !s.is_empty() && !s.chars().any(|c| c.is_control()));
                                let id = if let Some(eid) = explicit_id {
                                    if let Some(pos) = pending_tool_use_ids.iter().position(|p| p == eid) {
                                        pending_tool_use_ids.remove(pos);
                                    }
                                    eid.to_string()
                                } else {
                                    pending_tool_use_ids.pop_front().unwrap_or_else(next_call_id)
                                };
                                let is_err = b.get("is_error").and_then(|v| v.as_bool()).unwrap_or(false);
                                let mut c = match b.get("content") {
                                    Some(Value::String(s)) => s.clone(),
                                    Some(Value::Array(items)) => {
                                        let mut texts = Vec::new();
                                        for it in items {
                                            match it.get("type").and_then(|t| t.as_str()) {
                                                Some("image") => {
                                                    if let Some(src) = it.get("source") {
                                                        let stype = src.get("type").and_then(|v| v.as_str()).unwrap_or("");
                                                        if stype == "base64" {
                                                            let media = src.get("media_type").and_then(|v| v.as_str()).unwrap_or("image/png");
                                                            if is_allowed_image_mime(media)
                                                                && let Some(data) = src.get("data").and_then(|v| v.as_str())
                                                                && !data.is_empty()
                                                                && data.len() <= MAX_PROXY_DATA_IMAGE_BYTES
                                                            {
                                                                image_parts.push(json!({
                                                                    "type": "image_url",
                                                                    "image_url": { "url": format!("data:{media};base64,{data}") }
                                                                }));
                                                                texts.push(format!("[Görsel eklendi: {media}]"));
                                                            }
                                                        } else if stype == "url"
                                                            && let Some(u) = src.get("url").and_then(|v| v.as_str())
                                                            && is_safe_proxy_image_url(u)
                                                        {
                                                            image_parts.push(json!({
                                                                "type": "image_url",
                                                                "image_url": { "url": u }
                                                            }));
                                                            texts.push("[Görsel eklendi]".to_string());
                                                        }
                                                    }
                                                }
                                                _ => {
                                                    if let Some(t) = it.get("text").and_then(|t| t.as_str()) {
                                                        texts.push(t.to_string());
                                                    }
                                                }
                                            }
                                        }
                                        if texts.is_empty() {
                                            Value::Array(items.clone()).to_string()
                                        } else {
                                            texts.join("\n")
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

    let is_stream = req.get("stream").and_then(|v| v.as_bool()).unwrap_or(false);
    let mut out = json!({
        "model": model,
        "messages": messages,
        "stream": is_stream,
    });
    if is_stream {
        out["stream_options"] = json!({ "include_usage": true });
    }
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
                .unwrap_or_else(|| {
                    format!(
                        "toolu_{}_{}_{}",
                        now_ms(),
                        ANTHROPIC_CALL_SEQ.fetch_add(1, Ordering::Relaxed),
                        i
                    )
                });
            let name = tc.pointer("/function/name").and_then(|v| v.as_str()).unwrap_or("");
            let input = match tc.pointer("/function/arguments") {
                Some(Value::String(raw_args)) => match heal_tool_arguments(raw_args) {
                    Ok((val, healed)) => {
                        if healed {
                            healed_count += 1;
                        }
                        val
                    }
                    Err(e) => {
                        eprintln!("[minus-proxy] anthropic heal_tool_arguments hatası ({name}): {e}");
                        json!({ "_raw": raw_args })
                    }
                },
                Some(v) if v.is_object() => v.clone(),
                _ => json!({}),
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
        "id": format!("msg_{}_{}", now_ms(), ANTHROPIC_CALL_SEQ.fetch_add(1, Ordering::Relaxed)),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn p11_anthropic_preserves_thinking_document_tool_images_stream_options_and_caps_sse_buffers() {
        let req = json!({
            "model": "claude-sonnet",
            "stream": true,
            "messages": [
                {
                    "role": "assistant",
                    "content": [
                        { "type": "thinking", "thinking": "adim 1" },
                        { "type": "tool_use", "id": "tu_1", "name": "snap", "input": {} }
                    ]
                },
                {
                    "role": "user",
                    "content": [
                        {
                            "type": "tool_result",
                            "tool_use_id": "tu_1",
                            "content": [
                                { "type": "text", "text": "ekran alindi" },
                                { "type": "image", "source": { "type": "base64", "media_type": "image/png", "data": "iVBORw0KGgo=" } }
                            ]
                        },
                        {
                            "type": "document",
                            "title": "not.txt",
                            "source": { "type": "text", "data": "belge icerigi" }
                        }
                    ]
                }
            ]
        });
        let oa = anthropic_to_openai_request(&req, "default");
        assert_eq!(oa["stream_options"]["include_usage"], json!(true));
        let msgs = oa["messages"].as_array().unwrap();
        assert!(msgs[0]["content"].as_str().unwrap().contains("<think>adim 1</think>"));
        assert_eq!(msgs[1]["role"], json!("tool"));
        assert!(msgs[1]["content"].as_str().unwrap().contains("ekran alindi"));
        let user_content = msgs[2]["content"].as_array().unwrap();
        assert!(user_content.iter().any(|p| p["type"] == json!("image_url")));
        assert!(user_content.iter().any(|p| p["text"].as_str().unwrap_or("").contains("belge icerigi")));

        // Atomik msg_ ID benzersizliği
        let sample_resp = json!({ "choices": [{ "message": { "content": "ok" } }] });
        let (r1, _) = openai_to_anthropic_response(&sample_resp, "m");
        let (r2, _) = openai_to_anthropic_response(&sample_resp, "m");
        assert_ne!(r1["id"], r2["id"]);

        // P11-3: SSE tool_buffers ve tool_calls 512 KiB / 64 giriş tavanı
        let mut anth_sse = crate::sse::AnthropicSseState::new("m".into());
        let big_chunk = "a".repeat(300 * 1024);
        for _ in 0..3 {
            anth_sse.push_openai_chunk(&json!({
                "choices": [{ "delta": { "tool_calls": [{ "index": 0, "id": "t0", "function": { "name": "f", "arguments": big_chunk } }] } }]
            }));
        }
        assert!(anth_sse.tool_buffers[&0].2.len() <= 512 * 1024);
        for idx in 1..80usize {
            anth_sse.push_openai_chunk(&json!({
                "choices": [{ "delta": { "tool_calls": [{ "index": idx, "id": format!("t{idx}"), "function": { "name": "f", "arguments": "{}" } }] } }]
            }));
        }
        assert!(anth_sse.tool_buffers.len() <= 64);

        let mut resp_sse = crate::sse::ResponsesSseState::new("m".into());
        for _ in 0..3 {
            resp_sse.push_openai_chunk(&json!({
                "choices": [{ "delta": { "tool_calls": [{ "index": 0, "id": "r0", "function": { "name": "f", "arguments": big_chunk } }] } }]
            }));
        }
        assert!(resp_sse.tool_calls[&0].2.len() <= 512 * 1024);
    }

    #[test]
    fn proxy_image_url_blocks_rfc1918_cgnat_ipv6_mapped_and_svg() {
        assert!(!is_safe_proxy_image_url("http://10.0.0.1/x.png"));
        assert!(!is_safe_proxy_image_url("http://192.168.1.1/x.png"));
        assert!(!is_safe_proxy_image_url("http://172.16.0.1/x.png"));
        assert!(!is_safe_proxy_image_url("http://100.64.0.1/x.png"));
        assert!(!is_safe_proxy_image_url("http://[::ffff:127.0.0.1]/x.png"));
        assert!(!is_safe_proxy_image_url("http://[fc00::1]/x.png"));
        assert!(!is_safe_proxy_image_url("http://[fe80::1]/x.png"));
        assert!(!is_safe_proxy_image_url("http://2130706433/x.png"));
        assert!(!is_safe_proxy_image_url("http://0x7f000001/x.png"));
        assert!(!is_safe_proxy_image_url("http://localhost./x.png"));
        assert!(!is_safe_proxy_image_url("http://127.0.0.1\\@evil.com/x.png"));
        assert!(!is_safe_proxy_image_url("http://user@example.com/x.png"));
        assert!(!is_safe_proxy_image_url("data:image/svg+xml;base64,PHN2Zz4="));
        assert!(!is_safe_proxy_image_url("data:image/png,notbase64"));
        assert!(is_safe_proxy_image_url("https://example.com/a.png"));
        assert!(is_safe_proxy_image_url("data:image/png;base64,AAAA"));
        assert!(is_safe_proxy_image_url("data:image/webp;base64,UklGR"));
        // Ek IPv6 özel aralıklar (NAT64, 6to4, Teredo, docs, v4-compatible)
        assert!(!is_safe_proxy_image_url("http://[64:ff9b::127.0.0.1]/x.png"));
        assert!(!is_safe_proxy_image_url("http://[2002:7f00:0001::]/x.png"));
        assert!(!is_safe_proxy_image_url("http://[2001:0000::1]/x.png"));
        assert!(!is_safe_proxy_image_url("http://[2001:db8::1]/x.png"));
        assert!(!is_safe_proxy_image_url("http://[::127.0.0.1]/x.png"));
    }

    #[test]
    fn anthropic_and_responses_converters_strip_ssrf_svg_and_oversized_base64() {
        let huge_b64 = "A".repeat(MAX_PROXY_DATA_IMAGE_BYTES + 16);
        let anth_req = json!({
            "model": "qwen4",
            "messages": [{
                "role": "user",
                "content": [
                    { "type": "text", "text": "selam" },
                    { "type": "image", "source": { "type": "url", "url": "http://10.0.0.1/a.png" } },
                    { "type": "image", "source": { "type": "url", "url": "http://[::ffff:127.0.0.1]/b.png" } },
                    { "type": "image", "source": { "type": "url", "url": "http://[64:ff9b::127.0.0.1]/c.png" } },
                    { "type": "image", "source": { "type": "base64", "media_type": "image/svg+xml", "data": "PHN2Zz4=" } },
                    { "type": "image", "source": { "type": "base64", "media_type": "image/png", "data": huge_b64 } },
                    { "type": "image", "source": { "type": "url", "url": "https://example.com/ok.png" } }
                ]
            }]
        });
        let oai = anthropic_to_openai_request(&anth_req, "qwen4");
        let parts = oai["messages"][0]["content"].as_array().unwrap();
        let imgs: Vec<&str> = parts
            .iter()
            .filter_map(|p| p.pointer("/image_url/url").and_then(|v| v.as_str()))
            .collect();
        assert_eq!(imgs, vec!["https://example.com/ok.png"], "Yalnızca güvenli görsel kalmalı: {imgs:?}");

        let resp_req = json!({
            "model": "qwen4",
            "input": [{
                "type": "message",
                "role": "user",
                "content": [
                    { "type": "input_text", "text": "kontrol" },
                    { "type": "input_image", "image_url": "http://192.168.1.1/x.png" },
                    { "type": "input_image", "image_url": "data:image/svg+xml;base64,PHN2Zz4=" },
                    { "type": "input_image", "image_url": "https://example.com/good.png" }
                ]
            }]
        });
        let chat = crate::responses::responses_to_chat_request(&resp_req, "qwen4");
        let rparts = chat["messages"][0]["content"].as_array().unwrap();
        let rimgs: Vec<&str> = rparts
            .iter()
            .filter_map(|p| p.pointer("/image_url/url").and_then(|v| v.as_str()))
            .collect();
        assert_eq!(rimgs, vec!["https://example.com/good.png"], "Responses yalnızca güvenli görsel bırakmalı: {rimgs:?}");
    }

    #[test]
    fn anthropic_tool_use_result_pairing_avoids_static_call_0_collision() {
        let req = json!({
            "model": "qwen4",
            "messages": [
                {
                    "role": "assistant",
                    "content": [
                        { "type": "tool_use", "name": "t1", "input": {} },
                        { "type": "tool_use", "id": "", "name": "t2", "input": {} }
                    ]
                },
                {
                    "role": "user",
                    "content": [
                        { "type": "tool_result", "content": "res1" },
                        { "type": "tool_result", "tool_use_id": "", "content": "res2" }
                    ]
                }
            ]
        });
        let oai = anthropic_to_openai_request(&req, "qwen4");
        let msgs = oai["messages"].as_array().unwrap();
        let tc = msgs[0]["tool_calls"].as_array().unwrap();
        let id1 = tc[0]["id"].as_str().unwrap();
        let id2 = tc[1]["id"].as_str().unwrap();
        assert_ne!(id1, "call_0");
        assert_ne!(id2, "call_0");
        assert_ne!(id1, id2);
        assert_eq!(msgs[1]["tool_call_id"].as_str().unwrap(), id1);
        assert_eq!(msgs[2]["tool_call_id"].as_str().unwrap(), id2);
    }
}

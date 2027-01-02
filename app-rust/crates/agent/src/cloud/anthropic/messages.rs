//! Mesajların Anthropic biçimine çevrilmesi.

use super::*;

/// OpenAI mesajlarını Anthropic sistem metni ve mesajlarına çevirir.
pub(super) fn convert_messages(payload: &Value) -> (Vec<String>, Vec<Value>) {
    let mut conversion = Conversion::default();
    for m in payload.get("messages").and_then(|v| v.as_array()).into_iter().flatten() {
        match m.get("role").and_then(|v| v.as_str()).unwrap_or("user") {
            "system" => conversion.system(m),
            "tool" => conversion.tool_result(m),
            "assistant" => conversion.assistant(m),
            _ => conversion.user(m),
        }
    }
    let mut messages = conversion.messages;
    if role_of(messages.first()) == Some("assistant") {
        messages.insert(0, json!({ "role": "user", "content": "[bağlam devamı]" }));
    }
    (conversion.system, messages)
}

fn role_of(message: Option<&Value>) -> Option<&str> {
    message.and_then(|m| m.get("role")).and_then(|v| v.as_str())
}

/// Mesajın içeriği blok listesi olarak; düz metin tek bloğa dönüşür.
fn blocks_of(message: &Value) -> Vec<Value> {
    match message.get("content") {
        Some(Value::Array(arr)) => arr.clone(),
        Some(Value::String(s)) if !s.is_empty() => vec![json!({ "type": "text", "text": s })],
        _ => Vec::new(),
    }
}

/// Bir kullanıcı içeriği parçası; desteklenmeyen ya da boş parça atlanır.
fn user_part(part: &Value) -> Option<Value> {
    match part.get("type").and_then(|v| v.as_str()).unwrap_or("") {
        "text" => {
            let t = part.get("text").and_then(|v| v.as_str()).unwrap_or("");
            (!t.trim().is_empty()).then(|| json!({ "type": "text", "text": t }))
        }
        "image_url" => {
            let url = part.pointer("/image_url/url").and_then(|v| v.as_str()).unwrap_or("");
            let (meta, b64) = url.strip_prefix("data:")?.split_once(";base64,")?;
            Some(json!({ "type": "image", "source": { "type": "base64", "media_type": meta, "data": b64 } }))
        }
        _ => None,
    }
}

/// Kullanıcı içeriği; görseller veri adresinden alınır, boş içerik yer tutucuya döner.
fn user_content(content: Option<&Value>) -> Value {
    if let Some(Value::Array(parts)) = content {
        let mut out: Vec<Value> = parts.iter().filter_map(user_part).collect();
        if out.is_empty() {
            out.push(json!({ "type": "text", "text": EMPTY_TEXT }));
        }
        return Value::Array(out);
    }
    let text = extract_text_value(content);
    if text.trim().is_empty() {
        json!(EMPTY_TEXT)
    } else {
        json!(text)
    }
}

/// Çeviri sürerken biriken durum.
#[derive(Default)]
struct Conversion {
    system: Vec<String>,
    messages: Vec<Value>,
    next_call_id: usize,
    pending_tool_use_ids: std::collections::HashSet<String>,
}

impl Conversion {
    fn system(&mut self, m: &Value) {
        let text = extract_text_value(m.get("content"));
        if !text.is_empty() {
            self.system.push(text);
        }
    }

    /// Son mesaj aynı roldeyse bloklar ona eklenir (Anthropic roller dönüşümlü olsun ister).
    fn extend_last(&mut self, role: &str, blocks: Vec<Value>) -> Result<(), Vec<Value>> {
        match self.messages.last_mut() {
            Some(last) if role_of(Some(last)) == Some(role) => {
                let mut merged = blocks_of(last);
                merged.extend(blocks);
                last["content"] = Value::Array(merged);
                Ok(())
            }
            _ => Err(blocks),
        }
    }

    fn tool_result(&mut self, m: &Value) {
        let raw_id = m.get("tool_call_id").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty());
        let content = extract_text_value(m.get("content"));
        let block = match raw_id {
            Some(id) if self.pending_tool_use_ids.contains(id) => {
                json!({ "type": "tool_result", "tool_use_id": id, "content": content })
            }
            _ => json!({ "type": "text", "text": format!("[tool_result ({}): {content}]", raw_id.unwrap_or("unknown")) }),
        };
        if let Err(blocks) = self.extend_last("user", vec![block]) {
            self.messages.push(json!({ "role": "user", "content": blocks }));
        }
    }

    fn tool_use(&mut self, call: &Value) -> Value {
        let given = call.get("id").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty());
        let id = given.map(str::to_string).unwrap_or_else(|| {
            self.next_call_id += 1;
            format!("tc_{}", self.next_call_id)
        });
        let name = call.pointer("/function/name").and_then(|v| v.as_str()).unwrap_or("");
        let input: Value = match call.pointer("/function/arguments") {
            Some(Value::Object(map)) => Value::Object(map.clone()),
            Some(Value::String(s)) => serde_json::from_str::<Value>(s).ok().filter(|v| v.is_object()).unwrap_or_else(|| json!({})),
            _ => json!({}),
        };
        self.pending_tool_use_ids.insert(id.clone());
        json!({ "type": "tool_use", "id": id, "name": name, "input": input })
    }

    fn assistant(&mut self, m: &Value) {
        let follows_assistant = role_of(self.messages.last()) == Some("assistant");
        if !follows_assistant {
            self.pending_tool_use_ids.clear();
        }
        let mut blocks: Vec<Value> = Vec::new();
        let text = extract_text_value(m.get("content"));
        if !text.trim().is_empty() {
            blocks.push(json!({ "type": "text", "text": text }));
        }
        for call in m.get("tool_calls").and_then(|v| v.as_array()).into_iter().flatten() {
            blocks.push(self.tool_use(call));
        }
        if blocks.is_empty() {
            blocks.push(json!({ "type": "text", "text": EMPTY_TEXT }));
        }
        if let Err(blocks) = self.extend_last("assistant", blocks) {
            self.messages.push(json!({ "role": "assistant", "content": blocks }));
        }
    }

    fn user(&mut self, m: &Value) {
        self.pending_tool_use_ids.clear();
        let content = user_content(m.get("content"));
        let Some(last) = self.messages.last_mut().filter(|last| role_of(Some(last)) == Some("user")) else {
            self.messages.push(json!({ "role": "user", "content": content }));
            return;
        };
        let mut merged = blocks_of(last);
        match content {
            Value::Array(parts) => merged.extend(parts),
            Value::String(s) if !s.is_empty() => merged.push(json!({ "type": "text", "text": s })),
            _ => {}
        }
        if merged.is_empty() {
            merged.push(json!({ "type": "text", "text": "" }));
        }
        last["content"] = Value::Array(merged);
    }
}

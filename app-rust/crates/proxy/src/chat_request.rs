//! İki protokolün isteğini motorun sohbet biçimine çeviren ortak kısım: ileti sırası, sistem metni, görseller, düşünme.

use crate::images::image_part;
use serde_json::{json, Value};
use std::{
    collections::VecDeque,
    sync::atomic::{AtomicU64, Ordering},
};

/// İstemcinin gönderdiği belgeyi (PDF gibi) metne çevirir; yapamazsa `None`. Girdi: tür ve base64 içerik.
pub type DocumentReader<'a> = &'a dyn Fn(&str, &str) -> Option<String>;

pub(crate) fn next_id(prefix: &str) -> String {
    static SEQUENCE: AtomicU64 = AtomicU64::new(1);
    format!("{prefix}_{}_{}", minus_core::now_ms(), SEQUENCE.fetch_add(1, Ordering::Relaxed))
}

pub(crate) enum Part {
    Text(String),
    Image(Value),
}

impl Part {
    /// Görsel ya da neden alınmadığı; sessizce kaybolan görsel modeli yanıltır.
    pub(crate) fn image(url: &str) -> Self {
        match image_part(url) {
            Some(image) => Self::Image(image),
            None => Self::Text("[Görsel alınmadı: adresi ya da biçimi desteklenmiyor]".into()),
        }
    }
}

#[derive(Default)]
pub(crate) struct AssistantTurn {
    pub(crate) text: Vec<String>,
    pub(crate) reasoning: Vec<String>,
    pub(crate) calls: Vec<Value>,
}

/// İletileri sırayla toplar. Şablonlar tek ve başta bir sistem iletisi, araç sonucundan hemen sonra gelen çağrı yanıtı bekler.
#[derive(Default)]
pub(crate) struct Conversation {
    messages: Vec<Value>,
    user: Vec<Part>,
    assistant: AssistantTurn,
    /// Araç sonucundaki görseller: `tool` iletisi görsel taşıyamaz, ardından kullanıcı iletisinde gider.
    tool_images: Vec<Part>,
    open_calls: VecDeque<String>,
}

impl Conversation {
    /// Konuşmanın başındaki sistem metinleri tek iletide birleşir. Ortada geleni başa taşımak motorun önbelleğini baştan
    /// düşürür, yerinde bırakmak da birçok şablonda hatadır; bu yüzden yerinde, kullanıcı iletisi içinde verilir.
    pub(crate) fn system(&mut self, text: &str) {
        if text.trim().is_empty() {
            return;
        }
        if self.messages.len() <= 1 && self.user.is_empty() && self.assistant_is_empty() && self.messages.iter().all(|m| m["role"] == "system") {
            match self.messages.first_mut() {
                Some(first) => first["content"] = json!(format!("{}\n\n{text}", first["content"].as_str().unwrap_or(""))),
                None => self.messages.push(json!({ "role": "system", "content": text })),
            }
        } else {
            self.user(vec![Part::Text(format!("<system-reminder>\n{text}\n</system-reminder>"))]);
        }
    }

    pub(crate) fn user(&mut self, parts: Vec<Part>) {
        self.close_assistant();
        self.user.append(&mut self.tool_images);
        self.user.extend(parts);
    }

    /// Art arda gelen asistan öğeleri (düşünce, metin, çağrılar) tek iletidir.
    pub(crate) fn assistant(&mut self, turn: AssistantTurn) {
        self.close_user();
        self.assistant.text.extend(turn.text);
        self.assistant.reasoning.extend(turn.reasoning);
        for call in &turn.calls {
            self.open_calls.push_back(call["id"].as_str().unwrap_or("").to_string());
        }
        self.assistant.calls.extend(turn.calls);
    }

    /// Kimliği yazılmamış sonuç, yanıt bekleyen en eski çağrınındır.
    pub(crate) fn tool_result(&mut self, id: Option<&str>, text: String, images: Vec<Part>) {
        self.close_assistant();
        self.close_user();
        let id = match clean_id(id) {
            Some(id) => {
                self.open_calls.retain(|open| open != id);
                id.to_string()
            }
            None => self.open_calls.pop_front().unwrap_or_else(|| next_id("call")),
        };
        self.messages.push(json!({ "role": "tool", "tool_call_id": id, "content": text }));
        self.tool_images.extend(images);
    }

    fn assistant_is_empty(&self) -> bool {
        self.assistant.text.is_empty() && self.assistant.reasoning.is_empty() && self.assistant.calls.is_empty()
    }

    fn close_assistant(&mut self) {
        if self.assistant_is_empty() {
            return;
        }
        let turn = std::mem::take(&mut self.assistant);
        let mut message = json!({ "role": "assistant", "content": if turn.text.is_empty() { Value::Null } else { json!(turn.text.join("\n")) } });
        if !turn.reasoning.is_empty() {
            message["reasoning_content"] = json!(turn.reasoning.join("\n"));
        }
        if !turn.calls.is_empty() {
            message["tool_calls"] = Value::Array(turn.calls);
        }
        self.messages.push(message);
    }

    fn close_user(&mut self) {
        let parts = std::mem::take(&mut self.user);
        if parts.is_empty() {
            return;
        }
        let content = if parts.iter().any(|p| matches!(p, Part::Image(_))) {
            parts.into_iter().map(|p| match p { Part::Text(text) => json!({ "type": "text", "text": text }), Part::Image(image) => image }).collect()
        } else {
            json!(parts.into_iter().filter_map(|p| if let Part::Text(text) = p { Some(text) } else { None }).collect::<Vec<_>>().join("\n"))
        };
        self.messages.push(json!({ "role": "user", "content": content }));
    }

    pub(crate) fn finish(mut self) -> Vec<Value> {
        self.close_assistant();
        self.user.append(&mut self.tool_images);
        self.close_user();
        self.messages
    }
}

pub(crate) fn clean_id(id: Option<&str>) -> Option<&str> {
    id.map(str::trim).filter(|s| !s.is_empty() && !s.chars().any(char::is_control))
}

pub(crate) fn function_call(id: Option<&str>, name: &str, arguments: String) -> Value {
    let id = clean_id(id).map_or_else(|| next_id("call"), str::to_string);
    json!({ "id": id, "type": "function", "function": { "name": name, "arguments": arguments } })
}

pub(crate) fn function_tool(name: &str, description: &str, parameters: Option<&Value>) -> Value {
    let parameters = parameters.filter(|p| p.is_object()).cloned().unwrap_or_else(|| json!({ "type": "object", "properties": {} }));
    json!({ "type": "function", "function": { "name": name, "description": description, "parameters": parameters } })
}

/// İsteğin gövdesi: model, iletiler ve akış ayarı. Yanıtın yarım bırakılmış başı gönderildiyse model onu sürdürür.
pub(crate) fn chat_body(request: &Value, default_model: &str, conversation: Conversation) -> Value {
    let model = request.get("model").and_then(Value::as_str).filter(|m| !m.is_empty()).unwrap_or(default_model);
    let stream = request.get("stream").and_then(Value::as_bool).unwrap_or(false);
    let messages = conversation.finish();
    let prefilled = messages.last().is_some_and(|m| m["role"] == "assistant" && m.get("tool_calls").is_none());
    let mut body = json!({ "model": model, "messages": messages, "stream": stream });
    if stream {
        body["stream_options"] = json!({ "include_usage": true });
    }
    if prefilled {
        body["continue_final_message"] = json!(true);
        body["add_generation_prompt"] = json!(false);
    }
    for name in ["temperature", "top_p", "top_k"] {
        if let Some(value) = request.get(name).filter(|v| v.is_number()) {
            body[name] = value.clone();
        }
    }
    body
}

/// Sayıyı tam sayı ya da `1024.0` biçiminde kabul eder.
pub(crate) fn whole_number(value: Option<&Value>) -> Option<u64> {
    let value = value?;
    value.as_u64().or_else(|| value.as_f64().filter(|f| *f >= 1.0 && *f < 1e12).map(|f| f as u64))
}

/// İstemcinin düşünme isteği, sohbetin motora gönderdiği ayarların aynısıyla yazılır. İstemci bir şey söylemediyse modelin kendi ayarı geçerlidir.
pub(crate) fn apply_effort(body: &mut Value, effort: &str) {
    let effort = match effort {
        "none" | "off" => "off",
        "minimal" | "low" => "low",
        "medium" => "medium",
        "xhigh" | "max" => "xhigh",
        _ => "high",
    };
    let thinking = effort != "off";
    body["reasoning_effort"] = json!(if thinking { effort } else { "none" });
    body["chat_template_kwargs"] = json!({ "enable_thinking": thinking, "preserve_thinking": thinking, "reasoning_effort": effort });
}

pub(crate) fn json_schema_format(name: Option<&Value>, schema: &Value, strict: Option<&Value>) -> Value {
    json!({
        "type": "json_schema",
        "json_schema": {
            "name": name.and_then(Value::as_str).filter(|n| !n.is_empty()).unwrap_or("output"),
            "schema": schema,
            "strict": strict.and_then(Value::as_bool).unwrap_or(true)
        }
    })
}

/// Modele sunulan araçların adları.
pub fn offered_tools(body: &Value) -> Vec<String> {
    body["tools"].as_array().into_iter().flatten().filter_map(|t| t.pointer("/function/name")?.as_str().map(str::to_string)).collect()
}

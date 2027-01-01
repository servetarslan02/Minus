//! OpenAI Responses API (`/v1/responses`, Codex CLI): isteği motorun sohbet biçimine çevirir, yanıtı akışlı ya da tek parça yazar.

use crate::{
    chat_request::{apply_effort, chat_body, clean_id, function_call, function_tool, json_schema_format, next_id, whole_number, AssistantTurn, Conversation, DocumentReader, Part},
    engine_stream::{Arguments, Delta, EngineStream, Finish, ToolBuffer, Usage},
    error::ProxyError,
    reply::ReplyWriter,
};
use serde_json::{json, Map, Value};
use std::collections::HashMap;

/// Motor yalnızca düz işlev çağrısı bilir; istemcinin özel ve ad alanlı araçları gidişte düzleştirilir, dönüşte geri kurulur.
#[derive(Clone, Debug, Default)]
pub struct ToolMap(HashMap<String, ClientTool>);

#[derive(Clone, Debug)]
enum ClientTool {
    /// Girdisi JSON değil düz metin olan araç (`apply_patch` gibi).
    Freeform,
    Namespaced { namespace: String, name: String },
}

/// Yanıtın içinde istemciye geri yazılan istek alanları.
const ECHOED: &[&str] = &["instructions", "max_output_tokens", "metadata", "parallel_tool_calls", "reasoning", "temperature", "text", "tool_choice", "tools", "top_p"];

pub fn responses_to_chat(request: &Value, default_model: &str, read_document: DocumentReader<'_>) -> Result<(Value, ToolMap), ProxyError> {
    for stored in ["previous_response_id", "conversation", "prompt"] {
        if request.get(stored).is_some_and(|v| !v.is_null()) {
            return Err(ProxyError::bad_request(format!("{stored}: Minus yanıtları sunucuda saklamaz; konuşmanın tamamını 'input' içinde gönderin.")));
        }
    }
    let mut conversation = Conversation::default();
    conversation.system(request.get("instructions").and_then(Value::as_str).unwrap_or(""));
    match request.get("input") {
        Some(Value::String(text)) => conversation.user(vec![Part::Text(text.clone())]),
        Some(Value::Array(items)) => {
            for item in items {
                input_item(&mut conversation, item, read_document)?;
            }
        }
        _ => return Err(ProxyError::bad_request("input: metin ya da dizi olmalı")),
    }

    let mut body = chat_body(request, default_model, conversation);
    if let Some(limit) = whole_number(request.get("max_output_tokens")) {
        body["max_tokens"] = json!(limit);
    }
    if let Some(effort) = request.pointer("/reasoning/effort").and_then(Value::as_str) {
        apply_effort(&mut body, effort);
    }
    let format = request.pointer("/text/format");
    match format.and_then(|f| f.get("type")?.as_str()) {
        Some("json_schema") => {
            let format = &request["text"]["format"];
            body["response_format"] = json_schema_format(format.get("name"), &format["schema"], format.get("strict"));
        }
        Some("json_object") => body["response_format"] = json!({ "type": "json_object" }),
        _ => {}
    }
    let tools = write_tools(request, &mut body)?;
    Ok((body, tools))
}

fn input_item(conversation: &mut Conversation, item: &Value, read_document: DocumentReader<'_>) -> Result<(), ProxyError> {
    let text = |name: &str| item.get(name).and_then(Value::as_str);
    let call = |name: &str, arguments: String| AssistantTurn { calls: vec![function_call(text("call_id").or(text("id")), name, arguments)], ..Default::default() };
    match text("type").unwrap_or("message") {
        "message" => {
            let parts = match item.get("content") {
                Some(Value::String(text)) if !text.is_empty() => vec![Part::Text(text.clone())],
                Some(Value::Array(parts)) => parts.iter().filter_map(|p| content_part(p, read_document)).collect(),
                _ => Vec::new(),
            };
            if parts.is_empty() {
                return Ok(());
            }
            match text("role").unwrap_or("user") {
                "system" | "developer" => conversation.system(&only_text(parts)),
                "assistant" => conversation.assistant(AssistantTurn { text: vec![only_text(parts)], ..Default::default() }),
                _ => conversation.user(parts),
            }
        }
        "reasoning" => {
            let thought: Vec<String> = ["summary", "content"]
                .iter()
                .filter_map(|n| item.get(*n)?.as_array())
                .find(|parts| !parts.is_empty())
                .into_iter()
                .flatten()
                .filter_map(|p| p.get("text")?.as_str().map(str::to_string))
                .collect();
            if !thought.is_empty() {
                conversation.assistant(AssistantTurn { reasoning: thought, ..Default::default() });
            }
        }
        "function_call" => {
            let name = match text("namespace").filter(|n| !n.is_empty()) {
                Some(namespace) => flat_name(namespace, text("name").unwrap_or("")),
                None => text("name").unwrap_or("").to_string(),
            };
            let arguments = match item.get("arguments") {
                Some(Value::String(text)) if !text.trim().is_empty() => text.clone(),
                Some(object @ Value::Object(_)) => object.to_string(),
                _ => "{}".into(),
            };
            conversation.assistant(call(&name, arguments));
        }
        "custom_tool_call" => conversation.assistant(call(text("name").unwrap_or(""), json!({ "input": text("input").unwrap_or("") }).to_string())),
        "local_shell_call" => conversation.assistant(call("local_shell", item.get("action").map_or_else(|| "{}".into(), Value::to_string))),
        "function_call_output" | "custom_tool_call_output" | "local_shell_call_output" => {
            let parts = match item.get("output") {
                Some(Value::String(text)) => vec![Part::Text(text.clone())],
                Some(Value::Array(parts)) => parts.iter().filter_map(|p| content_part(p, read_document)).collect(),
                Some(other) if !other.is_null() => vec![Part::Text(other.to_string())],
                _ => Vec::new(),
            };
            let (mut texts, mut images) = (Vec::new(), Vec::new());
            for part in parts {
                match part {
                    Part::Text(text) => texts.push(text),
                    Part::Image(image) => {
                        texts.push("[Görsel eklendi]".into());
                        images.push(Part::Image(image));
                    }
                }
            }
            conversation.tool_result(text("call_id").or(text("id")), texts.join("\n"), images);
        }
        "item_reference" => return Err(ProxyError::bad_request("item_reference: Minus yanıtları sunucuda saklamaz; öğenin kendisini gönderin.")),
        // OpenAI'ın kendi sunucusunda çalışan araçların izleri; yerel modelin görebileceği bir içerikleri yok.
        _ => {}
    }
    Ok(())
}

fn only_text(parts: Vec<Part>) -> String {
    parts.into_iter().filter_map(|p| if let Part::Text(text) = p { Some(text) } else { None }).collect::<Vec<_>>().join("\n")
}

fn content_part(part: &Value, read_document: DocumentReader<'_>) -> Option<Part> {
    let text = |name: &str| part.get(name).and_then(Value::as_str);
    match text("type").unwrap_or("text") {
        "input_image" => {
            let url = part.get("image_url").and_then(|u| u.as_str().or_else(|| u.get("url")?.as_str()));
            Some(url.map_or_else(|| Part::Text("[Görsel alınmadı: dosya kimliği yerel modelde açılamaz]".into()), Part::image))
        }
        "input_file" => {
            let name = text("filename").unwrap_or("belge");
            let data = text("file_data").unwrap_or("");
            let (media, data) = data.strip_prefix("data:").and_then(|d| d.split_once(";base64,")).unwrap_or(("application/pdf", data));
            Some(Part::Text(match read_document(media, data).filter(|_| !data.is_empty()) {
                Some(content) => format!("[Belge: {name}]\n{content}"),
                None => format!("[Belge eki: {name} ({media}) - metni okunamadı]"),
            }))
        }
        "refusal" => text("refusal").map(|t| Part::Text(t.into())),
        _ => text("text").filter(|t| !t.is_empty()).map(|t| Part::Text(t.into())),
    }
}

fn flat_name(namespace: &str, name: &str) -> String {
    format!("{}__{name}", namespace.trim_end_matches('_'))
}

fn write_tools(request: &Value, body: &mut Value) -> Result<ToolMap, ProxyError> {
    let mut map = ToolMap::default();
    let mut tools: Vec<Value> = Vec::new();
    for tool in request.get("tools").and_then(Value::as_array).into_iter().flatten() {
        add_tool(tool, None, &mut tools, &mut map);
    }
    let choice = request.get("tool_choice");
    let kind = choice.and_then(|c| c.get("type")?.as_str());
    if kind == Some("allowed_tools") {
        let allowed: Vec<&str> = request["tool_choice"]["tools"].as_array().into_iter().flatten().filter_map(|t| t.get("name")?.as_str()).collect();
        tools.retain(|t| t.pointer("/function/name").and_then(Value::as_str).is_some_and(|n| allowed.contains(&n)));
    }
    if let Some(Value::Object(choice)) = choice
        && !matches!(kind, Some("function" | "custom" | "allowed_tools"))
    {
        let name = choice.get("type").and_then(Value::as_str).unwrap_or("?");
        return Err(ProxyError::bad_request(format!("tool_choice: '{name}' OpenAI'ın sunucusunda çalışan bir araç; yerel modelde karşılığı yok.")));
    }
    if !tools.is_empty() {
        body["tools"] = json!(tools);
    }
    let mode = choice.and_then(|c| c.as_str().or_else(|| c.get("mode")?.as_str()));
    if let Some(mode) = mode.filter(|m| matches!(*m, "auto" | "required" | "none")) {
        body["tool_choice"] = json!(mode);
    } else if let Some(name) = choice.and_then(|c| c.get("name").or_else(|| c.pointer("/function/name"))?.as_str()).filter(|n| !n.is_empty()) {
        body["tool_choice"] = json!({ "type": "function", "function": { "name": name } });
    }
    if request.get("parallel_tool_calls").and_then(Value::as_bool) == Some(false) {
        body["parallel_tool_calls"] = json!(false);
    }
    Ok(map)
}

/// OpenAI'ın sunucusunda çalışan araçlar (web araması, görsel üretimi) modele sunulmaz: çağrılsa çalıştıracak kimse yok.
fn add_tool(tool: &Value, namespace: Option<&str>, tools: &mut Vec<Value>, map: &mut ToolMap) {
    let field = |name: &str| tool.get(name).or_else(|| tool.pointer(&format!("/function/{name}")));
    let Some(name) = field("name").and_then(Value::as_str).filter(|n| !n.is_empty()) else { return };
    let description = field("description").and_then(Value::as_str).unwrap_or("");
    match tool.get("type").and_then(Value::as_str).unwrap_or("function") {
        "function" => {
            let flat = namespace.map_or_else(|| name.to_string(), |space| flat_name(space, name));
            tools.push(function_tool(&flat, description, field("parameters")));
            if let Some(namespace) = namespace {
                map.0.insert(flat, ClientTool::Namespaced { namespace: namespace.into(), name: name.into() });
            }
        }
        "custom" => {
            let grammar = tool.pointer("/format/definition").and_then(Value::as_str).map(|d| format!("\n\nThe input must match this grammar:\n{d}")).unwrap_or_default();
            let schema = json!({ "type": "object", "properties": { "input": { "type": "string", "description": "Raw input text for the tool." } }, "required": ["input"] });
            tools.push(function_tool(name, &format!("{description}{grammar}"), Some(&schema)));
            map.0.insert(name.into(), ClientTool::Freeform);
        }
        "namespace" => {
            for inner in tool.get("tools").and_then(Value::as_array).into_iter().flatten() {
                add_tool(inner, Some(name), tools, map);
            }
        }
        _ => {}
    }
}

/// Akışsız yanıt; ikinci değer biçimi onarılan araç çağrısı sayısıdır.
pub fn chat_to_responses(response: &Value, model: &str, request: &Value, tools: ToolMap, offered: Vec<String>) -> (Value, u32) {
    let mut engine = EngineStream::new(offered);
    let (deltas, finish) = engine.whole(response);
    let mut writer = ResponsesReply::new(model, request, tools);
    for delta in deltas {
        writer.delta(delta);
    }
    writer.finish(&finish, engine.usage());
    (writer.response(), writer.healed())
}

#[derive(Clone, Copy, PartialEq)]
enum Open {
    Reasoning,
    Message,
}

struct ToolItem {
    buffer: ToolBuffer,
    /// Yanıttaki sırası; `None` ise henüz duyurulmadı.
    at: Option<usize>,
    done: bool,
}

/// Yanıtı `response.created … response.completed` olaylarına yazar ve aynı anda tek parça yanıtı biriktirir.
pub struct ResponsesReply {
    id: String,
    created_at: i64,
    model: String,
    echoed: Map<String, Value>,
    map: ToolMap,
    sequence: u64,
    started: bool,
    finished: bool,
    output: Vec<Value>,
    open: Option<Open>,
    tools: Vec<ToolItem>,
    healed: u32,
    usage: Option<Usage>,
    status: &'static str,
    reason: Value,
    error: Value,
}

impl ResponsesReply {
    pub fn new(model: &str, request: &Value, map: ToolMap) -> Self {
        let echoed = ECHOED.iter().map(|n| (n.to_string(), request.get(*n).cloned().unwrap_or(Value::Null))).collect();
        Self {
            id: next_id("resp"),
            created_at: minus_core::now_ms() / 1000,
            model: model.to_string(),
            echoed,
            map,
            sequence: 0,
            started: false,
            finished: false,
            output: Vec::new(),
            open: None,
            tools: Vec::new(),
            healed: 0,
            usage: None,
            status: "in_progress",
            reason: Value::Null,
            error: Value::Null,
        }
    }

    pub fn response(&self) -> Value {
        let unfinished: Vec<usize> = self.tools.iter().filter(|t| !t.done).filter_map(|t| t.at).collect();
        let output: Vec<&Value> = self.output.iter().enumerate().filter(|(i, _)| self.status == "in_progress" || !unfinished.contains(i)).map(|(_, o)| o).collect();
        let mut response = json!({
            "id": self.id, "object": "response", "created_at": self.created_at, "status": self.status, "model": self.model,
            "output": output, "error": self.error, "incomplete_details": self.reason, "previous_response_id": null,
            "store": false, "truncation": "disabled",
            "usage": self.usage.map(|u| json!({
                "input_tokens": u.prompt, "input_tokens_details": { "cached_tokens": u.cached },
                "output_tokens": u.completion, "output_tokens_details": { "reasoning_tokens": u.reasoning },
                "total_tokens": u.prompt + u.completion
            }))
        });
        for (name, value) in &self.echoed {
            response[name] = match (name.as_str(), value) {
                ("parallel_tool_calls", Value::Null) => json!(true),
                ("tool_choice", Value::Null) => json!("auto"),
                ("tools", Value::Null) => json!([]),
                _ => value.clone(),
            };
        }
        response
    }

    fn event(&mut self, out: &mut String, kind: &str, mut data: Value) {
        data["type"] = json!(kind);
        data["sequence_number"] = json!(self.sequence);
        self.sequence += 1;
        out.push_str(&format!("event: {kind}\ndata: {data}\n\n"));
    }

    fn add_item(&mut self, item: Value, out: &mut String) -> usize {
        let at = self.output.len();
        self.event(out, "response.output_item.added", json!({ "output_index": at, "item": item }));
        self.output.push(item);
        at
    }

    fn close(&mut self, status: &str, out: &mut String) {
        let Some(kind) = self.open.take() else { return };
        let at = self.output.len() - 1;
        let id = self.output[at]["id"].clone();
        self.output[at]["status"] = json!(status);
        match kind {
            Open::Reasoning => {
                let part = self.output[at]["summary"][0].clone();
                self.event(out, "response.reasoning_summary_text.done", json!({ "item_id": id, "output_index": at, "summary_index": 0, "text": part["text"] }));
                self.event(out, "response.reasoning_summary_part.done", json!({ "item_id": id, "output_index": at, "summary_index": 0, "part": part }));
            }
            Open::Message => {
                let part = self.output[at]["content"][0].clone();
                self.event(out, "response.output_text.done", json!({ "item_id": id, "output_index": at, "content_index": 0, "text": part["text"], "logprobs": [] }));
                self.event(out, "response.content_part.done", json!({ "item_id": id, "output_index": at, "content_index": 0, "part": part }));
            }
        }
        let item = self.output[at].clone();
        self.event(out, "response.output_item.done", json!({ "output_index": at, "item": item }));
    }

    fn write(&mut self, kind: Open, text: &str, out: &mut String) {
        if self.open != Some(kind) {
            self.close("completed", out);
            match kind {
                Open::Reasoning => {
                    let id = next_id("rs");
                    let at = self.add_item(json!({ "id": id, "type": "reasoning", "status": "in_progress", "summary": [], "encrypted_content": null }), out);
                    let part = json!({ "type": "summary_text", "text": "" });
                    self.event(out, "response.reasoning_summary_part.added", json!({ "item_id": id, "output_index": at, "summary_index": 0, "part": part }));
                    self.output[at]["summary"] = json!([part]);
                }
                Open::Message => {
                    let id = next_id("msg");
                    let at = self.add_item(json!({ "id": id, "type": "message", "status": "in_progress", "role": "assistant", "content": [] }), out);
                    let part = json!({ "type": "output_text", "text": "", "annotations": [], "logprobs": [] });
                    self.event(out, "response.content_part.added", json!({ "item_id": id, "output_index": at, "content_index": 0, "part": part }));
                    self.output[at]["content"] = json!([part]);
                }
            }
            self.open = Some(kind);
        }
        let at = self.output.len() - 1;
        let id = self.output[at]["id"].clone();
        let (field, event) = match kind {
            Open::Reasoning => ("summary", json!({ "item_id": id, "output_index": at, "summary_index": 0, "delta": text })),
            Open::Message => ("content", json!({ "item_id": id, "output_index": at, "content_index": 0, "delta": text, "logprobs": [] })),
        };
        self.event(out, if kind == Open::Reasoning { "response.reasoning_summary_text.delta" } else { "response.output_text.delta" }, event);
        if let Some(Value::String(own)) = self.output[at].get_mut(field).and_then(|p| p.get_mut(0)?.get_mut("text")) {
            own.push_str(text);
        }
    }

    fn tool_item(&self, tool: &ToolItem) -> Value {
        let name = &tool.buffer.name;
        let call_id = clean_id(tool.buffer.id.as_deref()).map_or_else(|| next_id("call"), str::to_string);
        match self.map.0.get(name) {
            Some(ClientTool::Freeform) => json!({ "id": next_id("ctc"), "type": "custom_tool_call", "status": "in_progress", "call_id": call_id, "name": name, "input": "" }),
            Some(ClientTool::Namespaced { namespace, name }) => {
                json!({ "id": next_id("fc"), "type": "function_call", "status": "in_progress", "call_id": call_id, "namespace": namespace, "name": name, "arguments": "" })
            }
            None => json!({ "id": next_id("fc"), "type": "function_call", "status": "in_progress", "call_id": call_id, "name": name, "arguments": "" }),
        }
    }

    fn finish_tool(&mut self, index: usize, cut: bool, out: &mut String) -> bool {
        let tool = &self.tools[index];
        let Some(at) = tool.at else { return true };
        let (json, healed) = match tool.buffer.take(cut) {
            Arguments::Ready { json, healed } => (json, healed),
            Arguments::Broken(raw) => (raw, false),
            Arguments::Cut => return false,
        };
        // Ad parça parça geldiyse öğe baştaki parçayla duyurulmuş olabilir; tamamlanan öğe tam adı taşır.
        let named = self.tool_item(tool);
        self.tools[index].done = true;
        self.healed += u32::from(healed);
        let mut item = self.output[at].take();
        for field in ["type", "name", "namespace"] {
            if let Some(value) = named.get(field) {
                item[field] = value.clone();
            }
        }
        item["status"] = json!("completed");
        let id = item["id"].clone();
        if item["type"] == "custom_tool_call" {
            let input = serde_json::from_str::<Value>(&json).ok().and_then(|v| v.get("input")?.as_str().map(str::to_string)).unwrap_or(json);
            self.event(out, "response.custom_tool_call_input.delta", json!({ "item_id": id, "output_index": at, "delta": input }));
            self.event(out, "response.custom_tool_call_input.done", json!({ "item_id": id, "output_index": at, "input": input }));
            if let Some(item) = item.as_object_mut() {
                item.remove("arguments");
            }
            item["input"] = json!(input);
        } else {
            self.event(out, "response.function_call_arguments.done", json!({ "item_id": id, "output_index": at, "name": item["name"], "arguments": json }));
            item["arguments"] = json!(json);
        }
        self.event(out, "response.output_item.done", json!({ "output_index": at, "item": item }));
        self.output[at] = item;
        true
    }
}

impl ReplyWriter for ResponsesReply {
    fn start(&mut self) -> String {
        let mut out = String::new();
        if !self.started {
            self.started = true;
            let response = self.response();
            self.event(&mut out, "response.created", json!({ "response": response }));
            self.event(&mut out, "response.in_progress", json!({ "response": response }));
        }
        out
    }

    fn delta(&mut self, delta: Delta) -> String {
        let mut out = self.start();
        match delta {
            Delta::Reasoning(text) => self.write(Open::Reasoning, &text, &mut out),
            Delta::Text(text) => self.write(Open::Message, &text, &mut out),
            Delta::Tool { call, id, name } => {
                self.close("completed", &mut out);
                while self.tools.len() <= call {
                    self.tools.push(ToolItem { buffer: ToolBuffer::default(), at: None, done: false });
                }
                let buffer = &mut self.tools[call].buffer;
                buffer.name = name;
                buffer.id = id.or(buffer.id.take());
                if self.tools[call].at.is_none() && !self.tools[call].buffer.name.is_empty() {
                    let item = self.tool_item(&self.tools[call]);
                    self.tools[call].at = Some(self.add_item(item, &mut out));
                }
            }
            Delta::ToolArguments { call, text } => {
                let Some(tool) = self.tools.get_mut(call).filter(|t| !t.done) else { return out };
                tool.buffer.push(&text);
                let closed = tool.buffer.is_closed();
                if let Some(at) = tool.at
                    && self.output[at]["type"] == "function_call"
                {
                    let id = self.output[at]["id"].clone();
                    self.event(&mut out, "response.function_call_arguments.delta", json!({ "item_id": id, "output_index": at, "delta": text }));
                }
                if closed {
                    self.finish_tool(call, false, &mut out);
                }
            }
        }
        out
    }

    fn finish(&mut self, finish: &Finish, usage: Usage) -> String {
        if std::mem::replace(&mut self.finished, true) {
            return String::new();
        }
        let mut out = self.start();
        self.usage = Some(usage);
        self.close(if finish.is_cut() { "incomplete" } else { "completed" }, &mut out);
        let mut cut = false;
        for index in 0..self.tools.len() {
            cut |= !self.tools[index].done && !self.finish_tool(index, finish.is_cut(), &mut out);
        }
        let kind = match finish {
            Finish::Failed(error) => {
                self.status = "failed";
                self.error = error.openai_body()["error"].clone();
                "response.failed"
            }
            Finish::Filtered => {
                self.status = "incomplete";
                self.reason = json!({ "reason": "content_filter" });
                "response.incomplete"
            }
            _ if cut || *finish == Finish::Length => {
                self.status = "incomplete";
                self.reason = json!({ "reason": "max_output_tokens" });
                "response.incomplete"
            }
            _ => {
                self.status = "completed";
                "response.completed"
            }
        };
        let response = self.response();
        self.event(&mut out, kind, json!({ "response": response }));
        out
    }

    fn keep_alive(&mut self) -> String {
        let mut out = self.start();
        self.event(&mut out, "keepalive", json!({}));
        out
    }

    fn healed(&self) -> u32 {
        self.healed
    }

    fn tool_calls(&self) -> u32 {
        self.tools.iter().filter(|t| t.done).count() as u32
    }
}

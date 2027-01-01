//! Anthropic Messages API (`/v1/messages`): isteği motorun sohbet biçimine çevirir, yanıtı akışlı ya da tek parça yazar.

use crate::{
    chat_request::{apply_effort, chat_body, clean_id, function_call, function_tool, json_schema_format, next_id, whole_number, AssistantTurn, Conversation, DocumentReader, Part},
    engine_stream::{Arguments, Delta, EngineStream, Finish, ToolBuffer, Usage},
    error::ProxyError,
    reply::ReplyWriter,
};
use serde_json::{json, Value};

/// Claude Code bu satırın içinde her istekte değişen bir özet gönderir; en başta durduğu için motorun önbelleğini düşürür.
const BILLING_LINE: &str = "x-anthropic-billing-header:";

pub fn anthropic_to_chat(request: &Value, default_model: &str, read_document: DocumentReader<'_>) -> Result<Value, ProxyError> {
    let messages = request.get("messages").and_then(Value::as_array).ok_or_else(|| ProxyError::bad_request("messages: dizi olmalı"))?;
    let mut conversation = Conversation::default();
    match request.get("system") {
        Some(Value::String(text)) => conversation.system(text),
        Some(Value::Array(blocks)) => {
            let texts = blocks.iter().filter_map(|b| b.get("text")?.as_str()).filter(|t| !t.starts_with(BILLING_LINE));
            conversation.system(&texts.collect::<Vec<_>>().join("\n\n"));
        }
        _ => {}
    }
    for message in messages {
        let role = message.get("role").and_then(Value::as_str).unwrap_or("user");
        let whole;
        let blocks = match message.get("content") {
            Some(Value::String(text)) => {
                whole = [json!({ "type": "text", "text": text })];
                &whole[..]
            }
            Some(Value::Array(blocks)) => blocks,
            _ => continue,
        };
        match role {
            "system" => conversation.system(&blocks.iter().filter_map(|b| b.get("text")?.as_str()).collect::<Vec<_>>().join("\n\n")),
            "assistant" => conversation.assistant(assistant_turn(blocks)),
            _ => user_turn(&mut conversation, blocks, read_document),
        }
    }

    let mut body = chat_body(request, default_model, conversation);
    if let Some(limit) = whole_number(request.get("max_tokens")) {
        body["max_tokens"] = json!(limit);
    }
    if let Some(stops) = request.get("stop_sequences").and_then(Value::as_array).filter(|s| !s.is_empty()) {
        body["stop"] = json!(stops);
    }
    if let Some(effort) = effort(request) {
        apply_effort(&mut body, effort);
    }
    if let Some(format) = request.pointer("/output_config/format").or_else(|| request.get("output_format")).filter(|f| f["type"] == "json_schema") {
        body["response_format"] = json_schema_format(None, &format["schema"], None);
    }
    write_tools(request, &mut body)?;
    Ok(body)
}

fn effort(request: &Value) -> Option<&str> {
    let thinking = request.get("thinking");
    let kind = thinking.and_then(|t| t.get("type")?.as_str());
    if kind == Some("disabled") {
        return Some("none");
    }
    if let Some(effort) = request.pointer("/output_config/effort").and_then(Value::as_str) {
        return Some(effort);
    }
    match (kind?, thinking.and_then(|t| t.get("budget_tokens")?.as_u64())) {
        (_, Some(0..=4096)) => Some("low"),
        (_, Some(4097..=16384)) => Some("medium"),
        _ => Some("high"),
    }
}

fn assistant_turn(blocks: &[Value]) -> AssistantTurn {
    let mut turn = AssistantTurn::default();
    for block in blocks {
        let text = |name: &str| block.get(name).and_then(Value::as_str).filter(|t| !t.is_empty()).map(str::to_string);
        match block.get("type").and_then(Value::as_str) {
            Some("text") => turn.text.extend(text("text")),
            Some("thinking") => turn.reasoning.extend(text("thinking")),
            Some("tool_use") => {
                let input = block.get("input").filter(|i| i.is_object()).map_or_else(|| "{}".into(), Value::to_string);
                turn.calls.push(function_call(block.get("id").and_then(Value::as_str), block["name"].as_str().unwrap_or(""), input));
            }
            _ => {}
        }
    }
    turn
}

fn user_turn(conversation: &mut Conversation, blocks: &[Value], read_document: DocumentReader<'_>) {
    // Sohbet biçiminde araç sonucu, aynı iletideki kullanıcı metninden önce gelmelidir.
    let (results, rest): (Vec<&Value>, Vec<&Value>) = blocks.iter().partition(|b| b["type"] == "tool_result");
    for result in results {
        let content = match result.get("content") {
            Some(Value::String(text)) => vec![Part::Text(text.clone())],
            Some(Value::Array(items)) => items.iter().flat_map(|i| content_part(i, read_document)).collect(),
            _ => Vec::new(),
        };
        let (mut texts, mut images) = (Vec::new(), Vec::new());
        for part in content {
            match part {
                Part::Text(text) => texts.push(text),
                Part::Image(image) => {
                    texts.push("[Görsel eklendi]".into());
                    images.push(Part::Image(image));
                }
            }
        }
        let mut text = texts.join("\n");
        if result.get("is_error").and_then(Value::as_bool) == Some(true) && !text.starts_with("[tool_error]") {
            text.insert_str(0, "[tool_error] ");
        }
        conversation.tool_result(result.get("tool_use_id").and_then(Value::as_str), text, images);
    }
    let parts: Vec<Part> = rest.into_iter().flat_map(|b| content_part(b, read_document)).collect();
    if !parts.is_empty() {
        conversation.user(parts);
    }
}

/// Kullanıcı iletisinde ya da araç sonucunda bulunabilen içerik. Okunamayan içerik adıyla belirtilir, ham hâliyle modele dökülmez.
fn content_part(block: &Value, read_document: DocumentReader<'_>) -> Vec<Part> {
    let source = block.get("source");
    let field = |name: &str| source.and_then(|s| s.get(name)?.as_str());
    match block.get("type").and_then(Value::as_str) {
        Some("text") => block.get("text").and_then(Value::as_str).filter(|t| !t.is_empty()).map(|t| Part::Text(t.into())).into_iter().collect(),
        Some("image") => vec![match field("type") {
            Some("base64") => Part::image(&format!("data:{};base64,{}", field("media_type").unwrap_or("image/png"), field("data").unwrap_or(""))),
            _ => Part::image(field("url").unwrap_or("")),
        }],
        Some("document") => {
            let title = block.get("title").and_then(Value::as_str).filter(|t| !t.is_empty()).unwrap_or("belge");
            let media = field("media_type").unwrap_or("text/plain");
            match field("type") {
                Some("text") => vec![Part::Text(format!("[Belge: {title}]\n{}", field("data").unwrap_or("")))],
                Some("content") => {
                    let mut parts = vec![Part::Text(format!("[Belge: {title}]"))];
                    match source.and_then(|s| s.get("content")) {
                        Some(Value::String(text)) => parts.push(Part::Text(text.clone())),
                        Some(Value::Array(items)) => parts.extend(items.iter().filter(|i| i["type"] != "document").flat_map(|i| content_part(i, read_document))),
                        _ => {}
                    }
                    parts
                }
                Some("base64") => vec![Part::Text(match read_document(media, field("data").unwrap_or("")) {
                    Some(text) => format!("[Belge: {title}]\n{text}"),
                    None => format!("[Belge eki: {title} ({media}) - metni okunamadı]"),
                })],
                _ => vec![Part::Text(format!("[Belge eki: {title} - içeriği alınmadı]"))],
            }
        }
        Some("search_result") => {
            let texts = block["content"].as_array().into_iter().flatten().filter_map(|c| c.get("text")?.as_str()).collect::<Vec<_>>().join("\n");
            vec![Part::Text(format!("[Arama sonucu: {} - {}]\n{texts}", block["title"].as_str().unwrap_or(""), block["source"].as_str().unwrap_or("")))]
        }
        Some("tool_reference") => vec![Part::Text(format!("[Araç: {}]", block["tool_name"].as_str().unwrap_or("")))],
        Some(other) => vec![Part::Text(format!("[Desteklenmeyen içerik: {other}]"))],
        None => Vec::new(),
    }
}

/// Anthropic'in kendi sunucusunda çalışan araçlar; burada karşılıkları yok. Modele boş bir araç gibi sunulursa model
/// çağırır, istemci de tanımadığı bir çağrı alır.
fn runs_on_anthropic(kind: &str) -> bool {
    ["web_search", "web_fetch", "code_execution", "tool_search", "mcp_toolset", "advisor"].iter().any(|p| kind.starts_with(p))
}

fn write_tools(request: &Value, body: &mut Value) -> Result<(), ProxyError> {
    let mut missing: Vec<&str> = Vec::new();
    let mut tools: Vec<Value> = Vec::new();
    for tool in request.get("tools").and_then(Value::as_array).into_iter().flatten() {
        let kind = tool.get("type").and_then(Value::as_str).unwrap_or("custom");
        let Some(name) = tool.get("name").and_then(Value::as_str).filter(|n| !n.is_empty()) else { continue };
        if runs_on_anthropic(kind) {
            missing.push(name);
            continue;
        }
        let description = tool.get("description").and_then(Value::as_str).unwrap_or("");
        let built_in = client_tool(kind);
        let (description, schema) = match (&built_in, tool.get("input_schema")) {
            (Some((text, schema)), None) => (if description.is_empty() { *text } else { description }, Some(schema)),
            (_, schema) => (description, schema),
        };
        tools.push(function_tool(name, description, schema));
    }
    let choice = request.get("tool_choice");
    let wanted = choice.and_then(|c| c.get("name")?.as_str());
    if let Some(name) = missing.iter().find(|m| Some(**m) == wanted || (tools.is_empty() && choice.is_some_and(|c| c["type"] == "any"))).or(missing.first().filter(|_| tools.is_empty())) {
        return Err(ProxyError::bad_request(format!("'{name}' Anthropic'in sunucusunda çalışan bir araç; yerel modelde karşılığı yok.")));
    }
    if !tools.is_empty() {
        body["tools"] = json!(tools);
    }
    let Some(choice) = choice else { return Ok(()) };
    match choice.get("type").and_then(Value::as_str) {
        Some("auto") => body["tool_choice"] = json!("auto"),
        Some("any") => body["tool_choice"] = json!("required"),
        Some("none") => body["tool_choice"] = json!("none"),
        Some("tool") => {
            if let Some(name) = wanted {
                body["tool_choice"] = json!({ "type": "function", "function": { "name": name } });
            }
        }
        _ => {}
    }
    if choice.get("disable_parallel_tool_use").and_then(Value::as_bool) == Some(true) {
        body["parallel_tool_calls"] = json!(false);
    }
    Ok(())
}

/// Şeması Anthropic'te saklı olan ama istemcide çalışan araçlar; yerel model şemayı bilmez, burada yazılır.
fn client_tool(kind: &str) -> Option<(&'static str, Value)> {
    if kind.starts_with("bash_") {
        Some(("Run a command in a persistent bash session.", json!({
            "type": "object",
            "properties": { "command": { "type": "string" }, "restart": { "type": "boolean" } }
        })))
    } else if kind.starts_with("text_editor_") {
        Some(("View, create and edit text files.", json!({
            "type": "object",
            "properties": {
                "command": { "type": "string", "enum": ["view", "create", "str_replace", "insert"] },
                "path": { "type": "string" },
                "file_text": { "type": "string" },
                "old_str": { "type": "string" },
                "new_str": { "type": "string" },
                "insert_line": { "type": "integer" },
                "insert_text": { "type": "string" },
                "view_range": { "type": "array", "items": { "type": "integer" } }
            },
            "required": ["command", "path"]
        })))
    } else {
        None
    }
}

/// Akışsız yanıt; ikinci değer biçimi onarılan araç çağrısı sayısıdır.
pub fn chat_to_anthropic(response: &Value, model: &str, offered: Vec<String>) -> (Value, u32) {
    let mut engine = EngineStream::new(offered);
    let (deltas, finish) = engine.whole(response);
    let mut writer = AnthropicReply::new(model);
    for delta in deltas {
        writer.delta(delta);
    }
    writer.finish(&finish, engine.usage());
    (writer.message(), writer.healed())
}

#[derive(Clone, Copy, PartialEq)]
enum Open {
    Thinking,
    Text,
}

struct ToolBlock {
    buffer: ToolBuffer,
    sent: bool,
}

/// Yanıtı `message_start … message_stop` olaylarına yazar ve aynı anda tek parça iletiyi biriktirir.
pub struct AnthropicReply {
    id: String,
    model: String,
    started: bool,
    finished: bool,
    blocks: Vec<Value>,
    open: Option<Open>,
    tools: Vec<ToolBlock>,
    healed: u32,
    usage: Usage,
    /// Motor gerçek sayıyı sonda verir; başta istemciye tahmin gösterilir.
    pub expected_input: u64,
    stop_reason: Value,
    stop_sequence: Value,
}

impl AnthropicReply {
    pub fn new(model: &str) -> Self {
        Self {
            id: next_id("msg"),
            model: model.to_string(),
            started: false,
            finished: false,
            blocks: Vec::new(),
            open: None,
            tools: Vec::new(),
            healed: 0,
            usage: Usage::default(),
            expected_input: 0,
            stop_reason: Value::Null,
            stop_sequence: Value::Null,
        }
    }

    fn envelope(&self, content: &[Value], usage: Value) -> Value {
        json!({
            "id": self.id, "type": "message", "role": "assistant", "model": self.model, "content": content,
            "stop_reason": self.stop_reason, "stop_sequence": self.stop_sequence, "usage": usage
        })
    }

    fn usage_json(&self) -> Value {
        json!({
            "input_tokens": self.usage.uncached(), "cache_creation_input_tokens": 0,
            "cache_read_input_tokens": self.usage.cached, "output_tokens": self.usage.completion
        })
    }

    pub fn message(&self) -> Value {
        self.envelope(&self.blocks, self.usage_json())
    }

    fn block_start(&mut self, block: Value, out: &mut String) {
        event(out, &json!({ "type": "content_block_start", "index": self.blocks.len(), "content_block": block }));
        self.blocks.push(block);
    }

    fn block_delta(&self, delta: Value, out: &mut String) {
        event(out, &json!({ "type": "content_block_delta", "index": self.blocks.len().saturating_sub(1), "delta": delta }));
    }

    fn block_stop(&self, out: &mut String) {
        event(out, &json!({ "type": "content_block_stop", "index": self.blocks.len().saturating_sub(1) }));
    }

    fn close(&mut self, out: &mut String) {
        match self.open.take() {
            // İstemciler imzasız düşünce bloğunu eksik sayar; imza yereldir, geri geldiğinde denetlenmez.
            Some(Open::Thinking) => {
                const LOCAL_SIGNATURE: &str = "bWludXMtbG9jYWw=";
                if let Some(block) = self.blocks.last_mut() {
                    block["signature"] = json!(LOCAL_SIGNATURE);
                }
                self.block_delta(json!({ "type": "signature_delta", "signature": LOCAL_SIGNATURE }), out);
            }
            Some(Open::Text) => {}
            None => return,
        }
        self.block_stop(out);
    }

    fn write(&mut self, kind: Open, text: &str, out: &mut String) {
        let field = if kind == Open::Thinking { "thinking" } else { "text" };
        if self.open != Some(kind) {
            self.close(out);
            let block = if kind == Open::Thinking { json!({ "type": "thinking", "thinking": "", "signature": "" }) } else { json!({ "type": "text", "text": "" }) };
            self.block_start(block, out);
            self.open = Some(kind);
        }
        self.block_delta(json!({ "type": format!("{field}_delta"), field: text }), out);
        if let Some(Value::String(own)) = self.blocks.last_mut().and_then(|b| b.get_mut(field)) {
            own.push_str(text);
        }
    }

    /// Bloklar iç içe gidemez: çağrı, argümanları tamamlanınca bütün olarak ve sırasıyla yazılır.
    fn send_tool(&mut self, at: usize, cut: bool, out: &mut String) -> bool {
        let tool = &mut self.tools[at];
        let (json, healed) = match tool.buffer.take(cut) {
            Arguments::Ready { json, healed } => (json, healed),
            Arguments::Broken(raw) => (raw, false),
            Arguments::Cut => return false,
        };
        tool.sent = true;
        self.healed += u32::from(healed);
        let id = clean_id(tool.buffer.id.as_deref()).map_or_else(|| next_id("toolu"), str::to_string);
        let name = tool.buffer.name.clone();
        self.close(out);
        self.block_start(json!({ "type": "tool_use", "id": id, "name": name, "input": {} }), out);
        self.block_delta(json!({ "type": "input_json_delta", "partial_json": json }), out);
        self.block_stop(out);
        if let Some(block) = self.blocks.last_mut() {
            block["input"] = serde_json::from_str(&json).unwrap_or_else(|_| json!({ "_raw": json }));
        }
        true
    }
}

fn event(out: &mut String, data: &Value) {
    out.push_str(&format!("event: {}\ndata: {data}\n\n", data["type"].as_str().unwrap_or("message")));
}

impl ReplyWriter for AnthropicReply {
    fn start(&mut self) -> String {
        let mut out = String::new();
        if !self.started {
            self.started = true;
            let usage = json!({ "input_tokens": self.expected_input, "cache_creation_input_tokens": 0, "cache_read_input_tokens": 0, "output_tokens": 0 });
            event(&mut out, &json!({ "type": "message_start", "message": self.envelope(&[], usage) }));
        }
        out
    }

    fn delta(&mut self, delta: Delta) -> String {
        let mut out = self.start();
        match delta {
            Delta::Reasoning(text) => self.write(Open::Thinking, &text, &mut out),
            Delta::Text(text) => self.write(Open::Text, &text, &mut out),
            Delta::Tool { call, id, name } => {
                while self.tools.len() <= call {
                    self.tools.push(ToolBlock { buffer: ToolBuffer::default(), sent: false });
                }
                let buffer = &mut self.tools[call].buffer;
                buffer.name = name;
                buffer.id = id.or(buffer.id.take());
            }
            Delta::ToolArguments { call, text } => {
                if let Some(tool) = self.tools.get_mut(call).filter(|t| !t.sent) {
                    tool.buffer.push(&text);
                }
                while let Some(next) = self.tools.iter().position(|t| !t.sent).filter(|n| self.tools[*n].buffer.is_closed()) {
                    if !self.send_tool(next, false, &mut out) {
                        break;
                    }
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
        self.usage = usage;
        if let Finish::Failed(error) = finish {
            event(&mut out, &error.anthropic_body());
            return out;
        }
        let mut cut: Vec<String> = Vec::new();
        for at in 0..self.tools.len() {
            if !self.tools[at].sent && !self.send_tool(at, finish.is_cut(), &mut out) {
                cut.push(self.tools[at].buffer.name.clone());
            }
        }
        if !cut.is_empty() {
            self.write(Open::Text, &format!("[Araç çağrısı yarıda kesildi, çalıştırılmadı: {}]", cut.join(", ")), &mut out);
        }
        self.close(&mut out);
        let reason = match finish {
            Finish::Length => "max_tokens",
            _ if !cut.is_empty() => "max_tokens",
            _ if self.tools.iter().any(|t| t.sent) => "tool_use",
            Finish::StopSequence(word) => {
                self.stop_sequence = json!(word);
                "stop_sequence"
            }
            Finish::Filtered => "refusal",
            _ => "end_turn",
        };
        self.stop_reason = json!(reason);
        event(&mut out, &json!({
            "type": "message_delta",
            "delta": { "stop_reason": self.stop_reason, "stop_sequence": self.stop_sequence },
            "usage": self.usage_json()
        }));
        event(&mut out, &json!({ "type": "message_stop" }));
        out
    }

    fn keep_alive(&mut self) -> String {
        let mut out = self.start();
        event(&mut out, &json!({ "type": "ping" }));
        out
    }

    fn healed(&self) -> u32 {
        self.healed
    }

    fn tool_calls(&self) -> u32 {
        self.tools.iter().filter(|t| t.sent).count() as u32
    }
}

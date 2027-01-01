//! Motorun sohbet akışını okur: SSE çerçeveleri, parçalı araç çağrıları, akış içi hatalar ve gerçek bitiş.
//! Çıkış protokolünden bağımsızdır; Anthropic ve Responses yazıcıları aynı olayları tüketir.

use crate::error::ProxyError;
use minus_agent::{heal_tool_arguments, split_text_tool_calls, ThinkingStreamSplitter, ToolTagHold};
use serde_json::Value;
use std::collections::HashSet;

/// Tek bir olayın üst sınırı; motor satır sonu göndermeyi keserse bellek dolmasın.
const MAX_EVENT_BYTES: usize = 16 * 1024 * 1024;
/// Bir araç çağrısının argümanları için üst sınır. Aşan çağrı kesik sayılır, yarısı çalıştırılmaz.
pub(crate) const MAX_TOOL_ARGS_BYTES: usize = 512 * 1024;
const MAX_TOOL_CALLS: usize = 64;

#[derive(Debug, PartialEq)]
pub struct SseEvent {
    pub event: Option<String>,
    pub data: String,
}

/// Baytları SSE olaylarına ayırır. Çok baytlı harf, satır sonu ya da olay parça sınırında bölünebilir.
#[derive(Default)]
pub struct SseReader {
    buffer: Vec<u8>,
    /// Satır sonu aranmış kısım; aynı baytlar her parçada yeniden taranmaz.
    scanned: usize,
    event: Option<String>,
    data: Option<String>,
}

impl SseReader {
    pub fn push(&mut self, chunk: &[u8]) -> Result<Vec<SseEvent>, ProxyError> {
        self.buffer.extend_from_slice(chunk);
        let mut events = Vec::new();
        let mut start = 0;
        while let Some(length) = self.buffer[self.scanned..].iter().position(|b| *b == b'\n') {
            let end = self.scanned + length;
            let line = String::from_utf8_lossy(&self.buffer[start..end]).into_owned();
            events.extend(self.line(line.trim_end_matches('\r')));
            start = end + 1;
            self.scanned = start;
        }
        self.buffer.drain(..start);
        self.scanned = self.buffer.len();
        if self.buffer.len() + self.data.as_ref().map_or(0, String::len) > MAX_EVENT_BYTES {
            return Err(ProxyError::new(502, "Motorun tek olayı boyut sınırını aştı."));
        }
        Ok(events)
    }

    /// Akış bitti: satır sonu gelmemiş son olay da okunur.
    pub fn finish(&mut self) -> Vec<SseEvent> {
        let rest = std::mem::take(&mut self.buffer);
        self.scanned = 0;
        let mut events: Vec<SseEvent> = self.line(String::from_utf8_lossy(&rest).trim_end_matches('\r')).into_iter().collect();
        events.extend(self.line(""));
        events
    }

    fn line(&mut self, line: &str) -> Option<SseEvent> {
        if line.is_empty() {
            let event = self.event.take();
            return self.data.take().map(|data| SseEvent { event, data });
        }
        let (field, value) = line.split_once(':').unwrap_or((line, ""));
        let value = value.strip_prefix(' ').unwrap_or(value);
        match field {
            "data" => match &mut self.data {
                Some(data) => {
                    data.push('\n');
                    data.push_str(value);
                }
                None => self.data = Some(value.to_string()),
            },
            "event" => self.event = Some(value.to_string()),
            _ => {}
        }
        None
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Delta {
    Reasoning(String),
    Text(String),
    /// `call` numaralı araç çağrısının adı ve kimliği. Ad parça parça gelebilir; her seferinde tamamı verilir.
    Tool { call: usize, id: Option<String>, name: String },
    ToolArguments { call: usize, text: String },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Finish {
    Stop,
    StopSequence(String),
    Length,
    Filtered,
    Failed(ProxyError),
}

impl Finish {
    /// Çıktı yarıda mı kaldı? Yarım kalan çağrı onarılıp çalıştırılamaz.
    pub fn is_cut(&self) -> bool {
        matches!(self, Self::Length | Self::Filtered | Self::Failed(_))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Usage {
    pub prompt: u64,
    pub cached: u64,
    pub completion: u64,
    pub reasoning: u64,
}

impl Usage {
    fn read(&mut self, usage: &Value) {
        let number = |path: &str| usage.pointer(path).and_then(Value::as_u64);
        if let Some(n) = number("/prompt_tokens") {
            self.prompt = n;
        }
        if let Some(n) = number("/completion_tokens") {
            self.completion = n;
        }
        if let Some(n) = number("/prompt_tokens_details/cached_tokens") {
            self.cached = n;
        }
        if let Some(n) = number("/completion_tokens_details/reasoning_tokens") {
            self.reasoning = n;
        }
    }

    /// Önbellekten gelmeyen girdi; motor tutarsız sayı verse de eksiye düşmez.
    pub fn uncached(&self) -> u64 {
        self.prompt.saturating_sub(self.cached)
    }
}

struct Call {
    index: Option<u64>,
    id: Option<String>,
    name: String,
    arguments_started: bool,
}

/// Metnin içine yazılmış düşünceyi ve araç çağrısını ayıklar; yerel modeller ikisini de metin olarak yazabiliyor.
struct TextFilter {
    think: ThinkingStreamSplitter,
    hold: ToolTagHold,
    held: String,
    offered: HashSet<String>,
}

pub struct EngineStream {
    reader: SseReader,
    calls: Vec<Call>,
    text: TextFilter,
    usage: Usage,
    finish: Option<Finish>,
    done: bool,
}

impl EngineStream {
    /// `offered`: istemcinin sunduğu araçlar; metinden yalnızca bunların çağrısı çıkarılır.
    pub fn new(offered: impl IntoIterator<Item = String>) -> Self {
        Self {
            reader: SseReader::default(),
            calls: Vec::new(),
            text: TextFilter { think: ThinkingStreamSplitter::new(None), hold: ToolTagHold::default(), held: String::new(), offered: offered.into_iter().collect() },
            usage: Usage::default(),
            finish: None,
            done: false,
        }
    }

    pub fn usage(&self) -> Usage {
        self.usage
    }

    /// `seen` her ham parçayı görür (ölçüm için).
    pub fn push(&mut self, chunk: &[u8], seen: &mut dyn FnMut(&Value)) -> Result<Vec<Delta>, ProxyError> {
        let events = self.reader.push(chunk)?;
        self.read(events, seen)
    }

    fn read(&mut self, events: Vec<SseEvent>, seen: &mut dyn FnMut(&Value)) -> Result<Vec<Delta>, ProxyError> {
        let mut deltas = Vec::new();
        for event in events {
            let data = event.data.trim();
            if data == "[DONE]" {
                self.done = true;
                continue;
            }
            // Boş satır koymayan motorda birden çok JSON aynı olayda birleşir; hepsi sırayla okunur.
            for value in serde_json::Deserializer::from_str(data).into_iter::<Value>().map_while(Result::ok) {
                seen(&value);
                if let Some(error) = ProxyError::from_event(event.event.as_deref(), &value) {
                    return Err(error);
                }
                deltas.extend(self.chunk(&value));
            }
        }
        Ok(deltas)
    }

    /// Akışın sonu. Motor bitiş bildirmeden kapandıysa yanıt başarılı sayılmaz.
    pub fn end(&mut self, seen: &mut dyn FnMut(&Value)) -> (Vec<Delta>, Finish) {
        let events = self.reader.finish();
        let mut deltas = match self.read(events, seen) {
            Ok(deltas) => deltas,
            Err(error) => return (Vec::new(), Finish::Failed(error)),
        };
        let finish = self.finish.take().unwrap_or_else(|| {
            if self.done { Finish::Stop } else { Finish::Failed(ProxyError::new(502, "Motor yanıtı bitirmeden bağlantıyı kapattı.")) }
        });
        deltas.extend(self.flush_text(finish.is_cut()));
        (deltas, finish)
    }

    /// Akışsız yanıtı tek parça gibi okur.
    pub fn whole(&mut self, response: &Value) -> (Vec<Delta>, Finish) {
        let mut response = response.clone();
        if let Some(choice) = response.pointer_mut("/choices/0")
            && let Some(message) = choice.get_mut("message").map(Value::take)
        {
            choice["delta"] = message;
        }
        let mut deltas = self.chunk(&response);
        let finish = self.finish.take().unwrap_or(Finish::Stop);
        deltas.extend(self.flush_text(finish.is_cut()));
        (deltas, finish)
    }

    fn chunk(&mut self, value: &Value) -> Vec<Delta> {
        let mut deltas = Vec::new();
        if let Some(usage) = value.get("usage") {
            self.usage.read(usage);
        }
        let Some(choice) = value.pointer("/choices/0") else { return deltas };
        let Some(delta) = choice.get("delta") else { return deltas };
        let text = |name: &str| delta.get(name).and_then(Value::as_str).filter(|t| !t.is_empty());
        if let Some(reasoning) = text("reasoning_content").or_else(|| text("reasoning")) {
            deltas.push(Delta::Reasoning(reasoning.to_string()));
        }
        if let Some(content) = text("content").or_else(|| text("refusal")) {
            deltas.extend(self.push_text(content));
        }
        for call in delta.get("tool_calls").and_then(Value::as_array).into_iter().flatten() {
            self.tool_call(call, &mut deltas);
        }
        self.finish = match choice.get("finish_reason").and_then(Value::as_str) {
            Some("length") => Some(Finish::Length),
            Some("content_filter") => Some(Finish::Filtered),
            Some("error") => Some(Finish::Failed(ProxyError::new(500, "Motor yanıtı hatayla kesti."))),
            Some(_) => Some(match choice.get("stop_reason").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                Some(word) => Finish::StopSequence(word.to_string()),
                None => Finish::Stop,
            }),
            None => self.finish.take(),
        };
        deltas
    }

    fn push_text(&mut self, content: &str) -> Vec<Delta> {
        let (reasoning, content) = self.text.think.push(content);
        let mut deltas = Vec::new();
        if !reasoning.is_empty() {
            deltas.push(Delta::Reasoning(reasoning));
        }
        let shown = if self.text.offered.is_empty() { content } else { self.hold(&content) };
        if !shown.is_empty() {
            deltas.push(Delta::Text(shown));
        }
        deltas
    }

    fn hold(&mut self, content: &str) -> String {
        self.text.held.push_str(content);
        let shown = self.text.hold.push(content);
        self.text.held.drain(..shown.len());
        shown
    }

    fn flush_text(&mut self, cut: bool) -> Vec<Delta> {
        let (reasoning, content) = self.text.think.flush();
        let mut deltas = Vec::new();
        if !reasoning.is_empty() {
            deltas.push(Delta::Reasoning(reasoning));
        }
        let mut rest = std::mem::take(&mut self.text.held) + &content;
        // Motor çağrıyı kendisi ayırdıysa metindeki benzeri örnektir; kesik metinden de çağrı çıkarılmaz.
        if !cut && self.calls.is_empty() && rest.contains('<') {
            let (found, left) = split_text_tool_calls(&rest);
            if !found.is_empty() && found.iter().all(|c| self.text.offered.contains(&c.name)) {
                rest = left;
                for call in found {
                    let number = self.calls.len();
                    self.calls.push(Call { index: None, id: None, name: call.name.clone(), arguments_started: true });
                    deltas.push(Delta::Tool { call: number, id: None, name: call.name });
                    deltas.push(Delta::ToolArguments { call: number, text: call.arguments.to_string() });
                }
            }
        }
        if !rest.trim().is_empty() {
            let at = usize::from(matches!(deltas.first(), Some(Delta::Reasoning(_))));
            deltas.insert(at, Delta::Text(rest));
        }
        deltas
    }

    fn tool_call(&mut self, value: &Value, deltas: &mut Vec<Delta>) {
        let index = value.get("index").and_then(Value::as_u64);
        let id = value.get("id").and_then(Value::as_str).filter(|i| !i.is_empty());
        let name = value.pointer("/function/name").and_then(Value::as_str).filter(|n| !n.is_empty());
        let known = match (index, id) {
            (Some(index), _) => self.calls.iter().rposition(|c| c.index == Some(index)),
            (None, Some(id)) => self.calls.iter().rposition(|c| c.id.as_deref() == Some(id)),
            // Numara da kimlik de yoksa: yeni ad yeni çağrıdır, adsız parça son çağrının devamıdır.
            (None, None) => self.calls.len().checked_sub(1).filter(|last| name.is_none() || !self.calls[*last].arguments_started),
        };
        // Bazı motorlar her çağrıya 0 numarasını verir; argümanları başlamış çağrıdan sonra başka kimlik yeni çağrıdır.
        let known = known.filter(|at| {
            let call = &self.calls[*at];
            !(call.arguments_started && name.is_some() && id.is_some_and(|i| call.id.as_deref().is_some_and(|own| own != i)))
        });
        let at = match known {
            Some(at) => at,
            None if self.calls.len() >= MAX_TOOL_CALLS => return,
            None => {
                self.calls.push(Call { index, id: None, name: String::new(), arguments_started: false });
                self.calls.len() - 1
            }
        };
        let call = &mut self.calls[at];
        let mut changed = known.is_none();
        if let Some(id) = id.filter(|i| call.id.as_deref() != Some(i)) {
            call.id = Some(id.to_string());
            changed = true;
        }
        if let Some(name) = name.filter(|n| call.name != *n) {
            if name.starts_with(&call.name) {
                call.name = name.to_string();
            } else {
                call.name.push_str(name);
            }
            changed = true;
        }
        if changed {
            deltas.push(Delta::Tool { call: at, id: call.id.clone(), name: call.name.clone() });
        }
        let arguments = match value.pointer("/function/arguments") {
            Some(Value::String(text)) => text.clone(),
            Some(Value::Null) | None => String::new(),
            Some(object) => object.to_string(),
        };
        if !arguments.is_empty() {
            call.arguments_started = true;
            deltas.push(Delta::ToolArguments { call: at, text: arguments });
        }
    }
}

/// Bir araç çağrısının biriken argümanları ve tamamlanıp tamamlanmadığı.
#[derive(Default, Debug)]
pub(crate) struct ToolBuffer {
    pub(crate) id: Option<String>,
    pub(crate) name: String,
    pub(crate) arguments: String,
    depth: usize,
    quote: Option<char>,
    escaped: bool,
    started: bool,
    overflowed: bool,
}

pub(crate) enum Arguments {
    /// Geçerli JSON nesnesi; `healed` ise biçimi onarıldı.
    Ready { json: String, healed: bool },
    /// Yarım kaldı; istemciye çağrı olarak verilmez.
    Cut,
    /// Onarılamadı; istemci kendi hatasını modele bildirir.
    Broken(String),
}

impl ToolBuffer {
    pub(crate) fn push(&mut self, text: &str) {
        if self.overflowed || self.arguments.len() + text.len() > MAX_TOOL_ARGS_BYTES {
            self.overflowed = true;
            return;
        }
        self.arguments.push_str(text);
        for c in text.chars() {
            if self.escaped {
                self.escaped = false;
            } else if let Some(quote) = self.quote {
                match c {
                    '\\' => self.escaped = true,
                    c if c == quote => self.quote = None,
                    _ => {}
                }
            } else {
                match c {
                    '"' | '\'' => self.quote = Some(c),
                    '{' | '[' => {
                        self.depth += 1;
                        self.started = true;
                    }
                    '}' | ']' => self.depth = self.depth.saturating_sub(1),
                    _ => {}
                }
            }
        }
    }

    /// JSON nesnesi kapandı mı? Kapandıysa akışın bitmesi beklenmeden iletilebilir.
    pub(crate) fn is_closed(&self) -> bool {
        self.started && self.depth == 0 && self.quote.is_none() && !self.overflowed
    }

    /// `cut`: yanıt yarıda kesildi. Yarım dizgiyi ya da dosyayı kapatıp "tamam" demek, yarım dosya yazdırır.
    pub(crate) fn take(&self, cut: bool) -> Arguments {
        let raw = self.arguments.trim();
        if self.overflowed {
            return Arguments::Cut;
        }
        if raw.is_empty() {
            return if cut { Arguments::Cut } else { Arguments::Ready { json: "{}".into(), healed: false } };
        }
        if serde_json::from_str::<Value>(raw).is_ok_and(|v| v.is_object()) {
            return Arguments::Ready { json: raw.to_string(), healed: false };
        }
        if !self.is_closed() && (cut || self.quote.is_some()) {
            return Arguments::Cut;
        }
        match heal_tool_arguments(raw) {
            Ok((value, healed)) => Arguments::Ready { json: value.to_string(), healed },
            Err(_) => Arguments::Broken(raw.to_string()),
        }
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use super::*;

    /// Parçaları gerçek akış gibi verir; sonunda `[DONE]` gönderir.
    pub(crate) fn stream(chunks: &[Value], offered: &[&str]) -> (Vec<Delta>, Finish, Usage) {
        let mut engine = EngineStream::new(offered.iter().map(|s| s.to_string()));
        let mut deltas = Vec::new();
        for chunk in chunks {
            deltas.extend(engine.push(format!("data: {chunk}\n\n").as_bytes(), &mut |_| {}).unwrap());
        }
        deltas.extend(engine.push(b"data: [DONE]\n\n", &mut |_| {}).unwrap());
        let (rest, finish) = engine.end(&mut |_| {});
        deltas.extend(rest);
        (deltas, finish, engine.usage())
    }
}

#[cfg(test)]
mod tests {
    use super::{test_support::stream, *};
    use serde_json::json;

    fn read_all(bytes: &[u8], step: usize) -> (Vec<Delta>, Finish) {
        let mut engine = EngineStream::new([]);
        let mut deltas = Vec::new();
        for part in bytes.chunks(step) {
            match engine.push(part, &mut |_| {}) {
                Ok(more) => deltas.extend(more),
                Err(error) => return (deltas, Finish::Failed(error)),
            }
        }
        let (rest, finish) = engine.end(&mut |_| {});
        deltas.extend(rest);
        (deltas, finish)
    }

    fn text_of(deltas: &[Delta]) -> String {
        deltas.iter().filter_map(|d| if let Delta::Text(t) = d { Some(t.as_str()) } else { None }).collect()
    }

    #[test]
    fn any_split_of_the_bytes_gives_the_same_text() {
        let raw = ": yorum\r\nevent: message\r\ndata: {\"choices\":[{\"delta\":{\"content\":\"ğüşiöç İĞÜŞÖÇ 😀\"}}]}\r\n\r\ndata: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n";
        for step in [1, 2, 3, 7, 4096] {
            let (deltas, finish) = read_all(raw.as_bytes(), step);
            assert_eq!(text_of(&deltas), "ğüşiöç İĞÜŞÖÇ 😀", "{step} baytlık parçalar");
            assert_eq!(finish, Finish::Stop);
        }
    }

    #[test]
    fn multi_line_data_and_missing_blank_lines_are_read() {
        let joined = "data: {\"choices\":\ndata: [{\"delta\":{\"content\":\"a\"}}]}\n\n";
        assert_eq!(text_of(&read_all(joined.as_bytes(), 5).0), "a");
        let crowded = "data: {\"choices\":[{\"delta\":{\"content\":\"a\"}}]}\ndata: {\"choices\":[{\"delta\":{\"content\":\"b\"},\"finish_reason\":\"stop\"}]}";
        let (deltas, finish) = read_all(crowded.as_bytes(), 9);
        assert_eq!((text_of(&deltas).as_str(), finish), ("ab", Finish::Stop));
    }

    #[test]
    fn a_stream_that_just_stops_is_a_failure() {
        let (_, finish) = read_all(b"data: {\"choices\":[{\"delta\":{\"content\":\"yar\"}}]}\n\n", 8);
        assert!(matches!(finish, Finish::Failed(e) if e.status == 502));
        let (_, finish) = read_all(b"data: {\"error\":{\"code\":503,\"message\":\"engine stopped\"}}\n\n", 64);
        assert!(matches!(finish, Finish::Failed(e) if e.status == 503 && e.message == "engine stopped"));
    }

    #[test]
    fn endless_line_is_refused() {
        let mut engine = EngineStream::new([]);
        let block = vec![b'x'; 1024 * 1024];
        assert!((0..40).any(|_| engine.push(&block, &mut |_| {}).is_err()));
    }

    fn calls(chunks: &[Value]) -> Vec<(String, String)> {
        let (deltas, ..) = stream(chunks, &[]);
        let mut out: Vec<(String, String)> = Vec::new();
        for delta in deltas {
            match delta {
                Delta::Tool { call, name, .. } => {
                    if out.len() <= call {
                        out.resize(call + 1, Default::default());
                    }
                    out[call].0 = name;
                }
                Delta::ToolArguments { call, text } => out[call].1.push_str(&text),
                _ => {}
            }
        }
        out
    }

    fn tool(call: Value) -> Value {
        json!({ "choices": [{ "delta": { "tool_calls": [call] } }] })
    }

    #[test]
    fn calls_without_or_with_repeated_index_stay_apart() {
        let expected = vec![("read".to_string(), r#"{"path":"a"}"#.to_string()), ("read".to_string(), r#"{"path":"b"}"#.to_string())];
        let no_index = [tool(json!({ "id": "1", "function": { "name": "read", "arguments": "{\"path\":\"a\"}" } })), tool(json!({ "id": "2", "function": { "name": "read", "arguments": "{\"path\":\"b\"}" } }))];
        assert_eq!(calls(&no_index), expected);
        let same_index = [tool(json!({ "index": 0, "id": "1", "function": { "name": "read", "arguments": "{\"path\":\"a\"}" } })), tool(json!({ "index": 0, "id": "2", "function": { "name": "read", "arguments": "{\"path\":\"b\"}" } }))];
        assert_eq!(calls(&same_index), expected);
        let bare = [tool(json!({ "function": { "name": "read", "arguments": "{\"path\":" } })), tool(json!({ "function": { "arguments": "\"a\"}" } })), tool(json!({ "function": { "name": "read", "arguments": "{\"path\":\"b\"}" } }))];
        assert_eq!(calls(&bare), expected);
    }

    #[test]
    fn split_names_are_joined_letter_by_letter() {
        let parts = |names: [&str; 3]| names.map(|n| tool(json!({ "index": 0, "id": "c", "function": { "name": n } })));
        assert_eq!(calls(&parts(["a", "d", "d"]))[0].0, "add");
        assert_eq!(calls(&parts(["add_a", "l", "l"]))[0].0, "add_all");
        assert_eq!(calls(&parts(["read_file", "read_file", "read_file"]))[0].0, "read_file");
    }

    #[test]
    fn thinking_and_calls_written_as_text_are_recognised() {
        let text = |t: &str| json!({ "choices": [{ "delta": { "content": t } }] });
        let chunks = [text("<thi"), text("nk>plan</think>Bakıyorum. <tool_"), text("call>{\"name\":\"read\",\"arguments\":{\"path\":\"a\"}}</tool_call>")];
        let (deltas, ..) = stream(&chunks, &["read"]);
        assert!(deltas.contains(&Delta::Reasoning("plan".into())), "{deltas:?}");
        assert_eq!(text_of(&deltas).trim(), "Bakıyorum.");
        assert!(deltas.iter().any(|d| matches!(d, Delta::ToolArguments { text, .. } if text == "{\"path\":\"a\"}")));

        // Sunulmayan aracın örneği metin olarak kalır.
        let (deltas, ..) = stream(&chunks, &["write"]);
        assert!(text_of(&deltas).contains("<tool_call>") && !deltas.iter().any(|d| matches!(d, Delta::Tool { .. })));
    }

    fn take(text: &str, cut: bool) -> Arguments {
        let mut buffer = ToolBuffer::default();
        buffer.push(text);
        buffer.take(cut)
    }

    #[test]
    fn half_written_arguments_are_never_completed() {
        let half = "{\"file_path\":\"a.rs\",\"content\":\"fn main() {\\n  let";
        assert!(matches!(take(half, true), Arguments::Cut));
        assert!(matches!(take(half, false), Arguments::Cut), "açık kalan dizgi, bitiş nedeni ne olursa olsun kesiktir");
        assert!(matches!(take("{\"a\":1", true), Arguments::Cut));
        assert!(matches!(take("", true), Arguments::Cut));
        assert!(matches!(take("{\"a\":1}", true), Arguments::Ready { healed: false, .. }), "tamamlanmış çağrı, sonrası kesilse de geçerlidir");
        assert!(matches!(take("{'path':'a.rs',}", false), Arguments::Ready { json, healed: true } if json == "{\"path\":\"a.rs\"}"));
        assert!(matches!(take("{\"a\":1", false), Arguments::Ready { healed: true, .. }));

        let mut huge = ToolBuffer::default();
        for _ in 0..3 {
            huge.push(&"a".repeat(300 * 1024));
        }
        assert!(huge.arguments.len() <= MAX_TOOL_ARGS_BYTES);
        assert!(matches!(huge.take(false), Arguments::Cut));
    }

    #[test]
    fn arguments_keep_their_exact_text() {
        // Sayı ve kaçış biçimi değişmemeli: 1.0 → 1 ya da "\u00e7" → "ç" istemcinin karşılaştırmasını bozar.
        let exact = r#"{"n":1.0,"big":12345678901234567890,"t":"\u00e7"}"#;
        assert!(matches!(take(exact, false), Arguments::Ready { json, .. } if json == exact));
    }
}

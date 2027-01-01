use super::{extract_first_balanced_object, in_any_span, literal_spans, parse_relaxed, Ending, HealedToolCall, CUT_MESSAGE};
use serde_json::{json, Map, Value};
use std::collections::{HashMap, VecDeque};

const TOOL_OPEN: &str = "<tool_call>";
const TOOL_CLOSE: &str = "</tool_call>";
const FUNCTION_OPEN: &str = "<function=";
const FUNCTION_CLOSE: &str = "</function>";
const PARAM_OPEN: &str = "<parameter=";
const PARAM_CLOSE: &str = "</parameter>";

fn unquoted(raw: &str) -> &str {
    raw.trim().trim_matches('"').trim_matches('\'')
}

/// Değerin bittiği yer: ardından biçimin sürdüğü ilk kapanış. İçerikte geçen `</parameter>` değeri kesmez.
/// `(ham değer, tüketilen bayt, yarıda mı kesildi)`.
fn parameter_value(rest: &str) -> (&str, usize, bool) {
    let goes_on = |tail: &str| {
        let tail = tail.trim_start();
        tail.is_empty() || [PARAM_OPEN, FUNCTION_CLOSE, TOOL_CLOSE, TOOL_OPEN, FUNCTION_OPEN].iter().any(|m| tail.starts_with(m))
    };
    let closes: Vec<usize> = rest.match_indices(PARAM_CLOSE).map(|(at, _)| at).collect();
    let fits = |at: &usize| goes_on(&rest[at + PARAM_CLOSE.len()..]);
    // Değer kendi satırlarında yazıldıysa kapanış da kendi satırındadır.
    let own_line = |at: &usize| rest.starts_with(['\n', '\r']) && rest[..*at].ends_with('\n');
    let end = closes.iter().find(|at| own_line(at) && fits(at)).or_else(|| closes.iter().find(|at| fits(at))).or(closes.first());
    if let Some(&end) = end {
        return (&rest[..end], end + PARAM_CLOSE.len(), false);
    }
    match [PARAM_OPEN, FUNCTION_CLOSE, TOOL_CLOSE].iter().filter_map(|m| rest.find(m)).min() {
        Some(end) => (&rest[..end], end, false),
        None => (rest, rest.len(), true),
    }
}

/// Dosya içeriği ve düzenleme metni boşluğuyla birlikte korunur: biçimin eklediği tek satır sonu dışında kırpılmaz.
fn parameter_json(key: &str, raw: &str) -> Value {
    match key {
        "content" | "old_text" | "new_text" | "command" | "query" | "text" | "pattern" => {
            let body = raw.strip_prefix("\r\n").or_else(|| raw.strip_prefix('\n')).unwrap_or(raw);
            json!(body.strip_suffix("\r\n").or_else(|| body.strip_suffix('\n')).unwrap_or(body))
        }
        "name" | "path" => json!(raw.trim()),
        _ => serde_json::from_str(raw.trim()).unwrap_or_else(|_| json!(raw.trim())),
    }
}

/// `<function=ad><parameter=x>...</parameter></function>`; `text` bu işaretle başlar. Çağrı ve tüketilen bayt.
fn xml_call(text: &str) -> Option<(HealedToolCall, usize)> {
    let name_end = text.find('>')?;
    let name = unquoted(&text[FUNCTION_OPEN.len()..name_end]);
    if name.is_empty() || name.contains(['<', '\n']) {
        return None;
    }
    let mut args = Map::new();
    let (mut at, mut cut) = (name_end + 1, false);
    let closed = loop {
        let rest = &text[at..];
        let body = rest.trim_start();
        at += rest.len() - body.len();
        if let Some(tail) = body.strip_prefix(PARAM_OPEN) {
            let Some(key_end) = tail.find('>') else {
                cut = true;
                at = text.len();
                break false;
            };
            let key = unquoted(&tail[..key_end]);
            let (raw, used, is_cut) = parameter_value(&tail[key_end + 1..]);
            if !key.is_empty() {
                args.insert(key.to_string(), parameter_json(key, raw));
            }
            at += PARAM_OPEN.len() + key_end + 1 + used;
            cut |= is_cut;
        } else if body.starts_with(FUNCTION_CLOSE) {
            at += FUNCTION_CLOSE.len();
            break true;
        } else if let Some(next) = body.find(PARAM_OPEN).filter(|next| body.find(FUNCTION_CLOSE).is_some_and(|end| *next < end)) {
            // Parametreler arasındaki açıklama yok sayılır.
            at += next;
        } else {
            break body.starts_with(TOOL_CLOSE);
        }
    };
    // Parametresiz ve kapanmamış biçim düz yazıdaki bir anlatımdır.
    if args.is_empty() && !closed && !cut {
        return None;
    }
    let call = HealedToolCall {
        name: name.to_string(),
        arguments: Value::Object(args),
        healed: true,
        format: "xml_function",
        error: cut.then(|| CUT_MESSAGE.to_string()),
        open: !closed && text[at..].trim().is_empty(),
    };
    Some((call, at))
}

fn json_call(value: &Value, ending: Ending) -> Option<HealedToolCall> {
    let value = value.get("function").filter(|f| f.is_object()).unwrap_or(value);
    let name = value.get("name")?.as_str().filter(|n| !n.is_empty())?;
    let not_object = || (json!({}), Some("Araç argümanları bir JSON nesnesi olmalı.".to_string()));
    let (arguments, error) = match value.get("arguments").or_else(|| value.get("parameters")) {
        None | Some(Value::Null) => (json!({}), None),
        Some(Value::String(text)) if text.trim().is_empty() => (json!({}), None),
        Some(Value::String(text)) => match parse_relaxed(text) {
            Some((_, Ending::Cut)) => (json!({ "_raw": text }), Some(CUT_MESSAGE.to_string())),
            Some((args, _)) if args.is_object() => (args, None),
            Some(_) => not_object(),
            None => (json!({ "_raw": text }), Some("Araç argümanları geçerli JSON değil.".to_string())),
        },
        Some(args) if args.is_object() => (args.clone(), None),
        Some(_) => not_object(),
    };
    let error = if ending == Ending::Cut { Some(CUT_MESSAGE.to_string()) } else { error };
    Some(HealedToolCall { name: name.to_string(), arguments, healed: true, format: "tool_call_tag", error, open: ending != Ending::Complete })
}

/// `<tool_call>` işaretinden sonrası: bir ya da daha çok çağrı ve tüketilen bayt.
fn tagged_calls(body: &str) -> (Vec<HealedToolCall>, usize) {
    let mut calls = Vec::new();
    let mut at = 0;
    loop {
        let rest = &body[at..];
        let inner = rest.trim_start();
        let start = at + rest.len() - inner.len();
        // Biçimi ilk işaret belirler: JSON içindeki örnek `<function=` metni çağrının yerine geçmez.
        let found = if inner.starts_with(FUNCTION_OPEN) {
            xml_call(inner)
        } else if inner.starts_with('{') {
            extract_first_balanced_object(inner)
                .and_then(|object| Some((json_call(&parse_relaxed(object)?.0, Ending::Complete)?, object.len())))
        } else {
            None
        };
        match found {
            Some((call, used)) => {
                calls.push(call);
                at = start + used;
            }
            None => break,
        }
    }
    let end = [TOOL_CLOSE, TOOL_OPEN].iter().filter_map(|m| body[at..].find(m)).min().map_or(body.len(), |p| at + p);
    let closed = body[end..].starts_with(TOOL_CLOSE);
    let between = &body[at..end];
    if calls.is_empty() {
        let loose = match between.find(FUNCTION_OPEN).filter(|_| !between.trim_start().starts_with(['{', '`'])) {
            Some(start) => xml_call(&body[start..]).map(|(call, _)| call),
            None => parse_relaxed(between).and_then(|(value, ending)| json_call(&value, if closed && ending == Ending::Open { Ending::Complete } else { ending })),
        };
        calls.extend(loose);
        at = end;
    }
    // Kapanış işareti ve önündeki fazladan parantez ya da çit çağrıya aittir.
    if closed && body[at..end].trim().chars().all(|c| matches!(c, '}' | '`' | ',' | ']')) {
        at = end + TOOL_CLOSE.len();
    }
    (calls, at)
}

/// Gemma'nın `call:ad{...}` biçimi; `text` bu işaretle başlar.
fn gemma_call(text: &str) -> Option<(HealedToolCall, usize)> {
    let after = &text["call:".len()..];
    let brace = after.find('{')?;
    let name = after[..brace].trim();
    let valid = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-');
    if name.is_empty() || !name.chars().all(valid) || after[..brace].contains('\n') {
        return None;
    }
    let call = |arguments: Value, error: Option<String>| HealedToolCall { name: name.to_string(), arguments, healed: true, format: "gemma_call", open: error.is_some(), error };
    let Some(object) = extract_first_balanced_object(&after[brace..]) else {
        let cut = after[brace..].trim_start_matches('{').trim_start().starts_with(['"', '\'']);
        return cut.then(|| (call(json!({}), Some(CUT_MESSAGE.to_string())), text.len()));
    };
    let (args, _) = parse_relaxed(object).filter(|(args, _)| args.is_object())?;
    Some((call(args, None), "call:".len() + brace + object.len()))
}

/// Metin içindeki araç çağrılarını çıkarır ve onarır: `<tool_call>` (kapanışı eksik olsa da), `<function=...>` ve
/// Gemma'nın `call:ad{...}` biçimi. Kod, alıntı ve düşünme içindeki örnekler çağrı değildir.
pub fn extract_healed_tool_calls(text: &str) -> Vec<HealedToolCall> {
    split_text_tool_calls(text).0
}

/// `extract_healed_tool_calls` ile aynı çağrılar ve metnin çağrı bloklarından arındırılmış hali.
pub fn split_text_tool_calls(text: &str) -> (Vec<HealedToolCall>, String) {
    let mut cuts: Vec<std::ops::Range<usize>> = Vec::new();
    let mut out = Vec::new();
    let mut at = 0;
    // Çağrının içindeki kod çitleri sonrasını etkilemesin diye aralıklar her çağrıdan sonra yeniden çıkarılır.
    'calls: while at < text.len() {
        let rest = &text[at..];
        let mut markers = rest.match_indices('<').map(|(p, _)| p).filter(|p| rest[*p..].starts_with(TOOL_OPEN) || rest[*p..].starts_with(FUNCTION_OPEN)).peekable();
        if markers.peek().is_none() {
            break;
        }
        let spans = literal_spans(rest);
        for start in markers.filter(|p| !in_any_span(*p, &spans)) {
            let (calls, used) = match rest[start..].strip_prefix(TOOL_OPEN) {
                Some(body) => {
                    let (calls, used) = tagged_calls(body);
                    (calls, TOOL_OPEN.len() + used)
                }
                None => xml_call(&rest[start..]).map_or((Vec::new(), 0), |(call, used)| (vec![call], used)),
            };
            if !calls.is_empty() {
                out.extend(calls);
                cuts.push(at + start..at + start + used);
                at += start + used;
                continue 'calls;
            }
        }
        break;
    }
    if out.is_empty() && text.contains("call:") {
        let spans = literal_spans(text);
        let mut next = 0;
        for (start, _) in text.match_indices("call:") {
            let boundary = !text[..start].ends_with(|c: char| c.is_alphanumeric() || c == '_');
            if start < next || !boundary || in_any_span(start, &spans) {
                continue;
            }
            let Some((call, used)) = gemma_call(&text[start..]) else { continue };
            let end = start + used;
            // Cümle içinde anlatılan `call:ad{...}` çağrı değildir; gerçek çağrı satırın başında ya da sonunda durur.
            let before = text[..start].rsplit('\n').next().unwrap_or_default().trim();
            let after = text[end..].split('\n').next().unwrap_or_default().trim();
            let starts_line = before.is_empty() || before.ends_with('>');
            let ends_line = after.is_empty() || after.starts_with("call:") || after.starts_with('<');
            if starts_line || (ends_line && call.error.is_none()) {
                out.push(call);
                cuts.push(start..end);
                next = end;
            }
        }
    }

    let mut clean = String::with_capacity(text.len());
    let mut at = 0;
    for cut in cuts {
        clean.push_str(&text[at..cut.start]);
        at = cut.end;
    }
    clean.push_str(&text[at..]);
    (out, clean)
}

/// Akışta metin olarak gelen araç çağrısını tur bitene kadar tutar; ekrana ve sese yalnızca gerçek yanıt gider.
#[derive(Default)]
pub struct ToolTagHold {
    held: String,
    holding: bool,
}

impl ToolTagHold {
    const MARKERS: [&'static str; 2] = ["<tool_call>", "<function="];

    /// Parçayı ekler, hemen gösterilebilecek kısmı döner.
    pub fn push(&mut self, delta: &str) -> String {
        self.held.push_str(delta);
        if self.holding {
            return String::new();
        }
        let cut = match Self::MARKERS.iter().filter_map(|m| self.held.find(m)).min() {
            Some(at) => {
                self.holding = true;
                at
            }
            // Parça sınırında bölünmüş işaret başlangıcını beklet.
            None => match self.held.rfind('<') {
                Some(at) if Self::MARKERS.iter().any(|m| m.starts_with(&self.held[at..])) => at,
                _ => self.held.len(),
            },
        };
        let rest = self.held.split_off(cut);
        std::mem::replace(&mut self.held, rest)
    }

    pub fn held_len(&self) -> usize {
        self.held.len()
    }
}

/// Akış sırasında `delta.content` içinden gelen `<think>...</think>` ve `<thought>...</thought>`
/// bloklarını (ASCII büyük/küçük harf duyarsız) parça sınırlarını (ör. `<thi` + `nk>`) bölmeden
/// ayıran ve Markdown kod çitleri (` ``` ` / `~~~`) içindeki literal etiketleri yok sayan durum makinesi.
#[derive(Debug)]
pub struct ThinkingStreamSplitter {
    in_think: bool,
    active_close_tag: &'static str,
    pending: String,
    pub cut_thought_chars: Option<usize>,
    thought_chars_emitted: usize,
    in_code_fence: Option<(u8, usize)>,
    at_line_start: bool,
    /// Bu satırda verilen ters tırnak sayısı; tekse satır içi kodun içindeyiz.
    line_ticks: usize,
}

impl Default for ThinkingStreamSplitter {
    fn default() -> Self {
        Self::new(None)
    }
}

impl ThinkingStreamSplitter {
    pub fn new(cut_thought_chars: Option<usize>) -> Self {
        Self {
            in_think: false,
            active_close_tag: "</think>",
            pending: String::new(),
            cut_thought_chars,
            thought_chars_emitted: 0,
            in_code_fence: None,
            at_line_start: true,
            line_ticks: 0,
        }
    }

    /// Yeni bir akış parçasını işler; `(reasoning_delta, content_delta)` döner.
    pub fn push(&mut self, chunk: &str) -> (String, String) {
        self.pending.push_str(chunk);
        let mut reasoning = String::new();
        let mut content = String::new();

        loop {
            if self.in_think {
                if let Some(pos) = find_ascii_ci(&self.pending, self.active_close_tag) {
                    let part = self.pending[..pos].to_string();
                    self.emit_thought(&part, &mut reasoning);
                    self.pending.drain(..pos + self.active_close_tag.len());
                    self.in_think = false;
                    self.at_line_start = false;
                } else {
                    let keep = partial_tag_suffix_len_ci(&self.pending, self.active_close_tag);
                    let emit_len = self.pending.len() - keep;
                    if emit_len > 0 {
                        let part = self.pending[..emit_len].to_string();
                        self.emit_thought(&part, &mut reasoning);
                        self.pending.drain(..emit_len);
                    }
                    break;
                }
                continue;
            }

            // Kod çiti içindeyken tüm satırları normal içerik olarak geçir; kapanış çitini bekle.
            if let Some((fchar, flen)) = self.in_code_fence {
                if let Some(nl) = self.pending.find('\n') {
                    let line = &self.pending[..=nl];
                    if self.at_line_start && is_closing_fence_line(line, fchar, flen) {
                        self.in_code_fence = None;
                    }
                    content.push_str(line);
                    self.pending.drain(..=nl);
                    self.at_line_start = true;
                    continue;
                } else {
                    if self.at_line_start && could_be_fence_prefix(&self.pending, Some(fchar)) {
                        break;
                    }
                    if !self.pending.is_empty() {
                        content.push_str(&self.pending);
                        self.pending.clear();
                        self.at_line_start = false;
                    }
                    break;
                }
            }

            // Satır başında yeni bir Markdown kod çiti (``` veya ~~~) açılıyor mu?
            if self.at_line_start && !self.pending.is_empty() {
                if let Some(nl) = self.pending.find('\n') {
                    let line = &self.pending[..=nl];
                    if let Some((fchar, flen)) = parse_opening_fence_line(line) {
                        self.in_code_fence = Some((fchar, flen));
                        content.push_str(line);
                        self.pending.drain(..=nl);
                        self.at_line_start = true;
                        continue;
                    }
                } else if could_be_fence_prefix(&self.pending, None) {
                    break;
                }
            }

            // Satır içinde en erken <think> / <thought> / </think> / </thought> etiketini ara
            let next_tag = find_earliest_think_tag(&self.pending);
            let nl_pos = self.pending.find('\n');

            if let Some((tag_pos, tag_len, close_tag_opt)) = next_tag
                && nl_pos.map(|nl| tag_pos < nl).unwrap_or(true)
            {
                let before = &self.pending[..tag_pos];
                self.line_ticks += ticks(before);
                content.push_str(before);
                // `<think>` etiketini anlatan satır içi kod düşünme başlatmaz; kapanışı aynı satırda olmalı.
                let line = &self.pending[tag_pos + tag_len..nl_pos.unwrap_or(self.pending.len())];
                if self.line_ticks % 2 == 1 && (ticks(line) > 0 || nl_pos.is_none()) {
                    if ticks(line) == 0 {
                        self.pending.drain(..tag_pos);
                        self.at_line_start = false;
                        break;
                    }
                    content.push_str(&self.pending[tag_pos..tag_pos + tag_len]);
                    self.pending.drain(..tag_pos + tag_len);
                    self.at_line_start = false;
                    continue;
                }
                self.pending.drain(..tag_pos + tag_len);
                if let Some(close_tag) = close_tag_opt {
                    self.in_think = true;
                    self.active_close_tag = close_tag;
                } else {
                    // Başıboş </think> veya </thought> temizlendi
                    self.at_line_start = false;
                }
                continue;
            }

            if let Some(nl) = nl_pos {
                content.push_str(&self.pending[..=nl]);
                self.pending.drain(..=nl);
                self.at_line_start = true;
                self.line_ticks = 0;
                continue;
            }

            let keep = ["<think>", "<thought>", "</think>", "</thought>"]
                .iter()
                .map(|t| partial_tag_suffix_len_ci(&self.pending, t))
                .max()
                .unwrap_or(0);
            let emit_len = self.pending.len() - keep;
            if emit_len > 0 {
                let slice = &self.pending[..emit_len];
                self.at_line_start = slice.ends_with('\n');
                self.line_ticks += ticks(slice);
                content.push_str(slice);
                self.pending.drain(..emit_len);
            }
            break;
        }

        (reasoning, content)
    }

    pub fn flush(&mut self) -> (String, String) {
        let mut reasoning = String::new();
        let mut content = String::new();
        if !self.pending.is_empty() {
            let rem = std::mem::take(&mut self.pending);
            if self.in_think {
                self.emit_thought(&rem, &mut reasoning);
            } else {
                content.push_str(&rem);
            }
        }
        (reasoning, content)
    }

    fn emit_thought(&mut self, text: &str, out: &mut String) {
        if let Some(limit) = self.cut_thought_chars {
            if self.thought_chars_emitted >= limit {
                return;
            }
            let remaining = limit - self.thought_chars_emitted;
            let taken: String = text.chars().take(remaining).collect();
            self.thought_chars_emitted += taken.chars().count();
            out.push_str(&taken);
        } else {
            self.thought_chars_emitted += text.chars().count();
            out.push_str(text);
        }
    }
}

fn ticks(text: &str) -> usize {
    text.bytes().filter(|b| *b == b'`').count()
}

fn find_ascii_ci(haystack: &str, needle_lower: &str) -> Option<usize> {
    let hb = haystack.as_bytes();
    let nb = needle_lower.as_bytes();
    if nb.is_empty() || hb.len() < nb.len() {
        return None;
    }
    for i in 0..=hb.len() - nb.len() {
        if haystack.is_char_boundary(i)
            && haystack.is_char_boundary(i + nb.len())
            && hb[i..i + nb.len()].eq_ignore_ascii_case(nb)
        {
            return Some(i);
        }
    }
    None
}

fn find_earliest_think_tag(s: &str) -> Option<(usize, usize, Option<&'static str>)> {
    let candidates: [(&str, Option<&'static str>); 4] = [
        ("<think>", Some("</think>")),
        ("<thought>", Some("</thought>")),
        ("</think>", None),
        ("</thought>", None),
    ];
    let mut best: Option<(usize, usize, Option<&'static str>)> = None;
    for (tag, close_opt) in candidates {
        if let Some(pos) = find_ascii_ci(s, tag)
            && best.map(|b| pos < b.0).unwrap_or(true)
        {
            best = Some((pos, tag.len(), close_opt));
        }
    }
    best
}

fn partial_tag_suffix_len_ci(s: &str, tag_lower: &str) -> usize {
    let max_k = (tag_lower.len() - 1).min(s.len());
    let sb = s.as_bytes();
    let tb = tag_lower.as_bytes();
    for k in (1..=max_k).rev() {
        let start = sb.len() - k;
        if s.is_char_boundary(start) && sb[start..].eq_ignore_ascii_case(&tb[..k]) {
            return k;
        }
    }
    0
}

fn could_be_fence_prefix(s: &str, expected_char: Option<u8>) -> bool {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() && i < 3 && b[i] == b' ' {
        i += 1;
    }
    if i >= b.len() {
        return true;
    }
    let ch = b[i];
    if let Some(exp) = expected_char {
        ch == exp
    } else {
        ch == b'`' || ch == b'~'
    }
}

fn parse_opening_fence_line(line: &str) -> Option<(u8, usize)> {
    let b = line.as_bytes();
    let mut i = 0;
    while i < b.len() && i < 3 && b[i] == b' ' {
        i += 1;
    }
    if i >= b.len() || (b[i] != b'`' && b[i] != b'~') {
        return None;
    }
    let fchar = b[i];
    let mut flen = 0usize;
    while i + flen < b.len() && b[i + flen] == fchar {
        flen += 1;
    }
    if flen < 3 {
        return None;
    }
    if fchar == b'`' && b[i + flen..].contains(&b'`') {
        return None;
    }
    Some((fchar, flen))
}

fn is_closing_fence_line(line: &str, fchar: u8, min_len: usize) -> bool {
    let b = line.as_bytes();
    let mut i = 0;
    while i < b.len() && i < 3 && b[i] == b' ' {
        i += 1;
    }
    let mut flen = 0usize;
    while i + flen < b.len() && b[i + flen] == fchar {
        flen += 1;
    }
    if flen < min_len {
        return false;
    }
    b[i + flen..]
        .iter()
        .all(|&c| matches!(c, b' ' | b'\t' | b'\r' | b'\n'))
}

const MAX_TOOL_COUNTS_ENTRIES: usize = 256;

/// Aynı araç + aynı argüman döngüsünü ve metin tekrarını algılayıp kesen koruyucu.
pub struct RepetitionGuard {
    max_same_tool_calls: usize,
    tool_counts: HashMap<String, usize>,
    tool_order: VecDeque<String>,
    last_sig: Option<String>,
    consecutive_same: usize,
    recent_lines: VecDeque<String>,
    line_buf: String,
}

fn is_stateful_observe_call(name: &str, args: &Value) -> bool {
    match name {
        "desktop_control" => {
            let sub = args.get("tool").and_then(|v| v.as_str()).unwrap_or("");
            matches!(
                sub,
                "capture_screenshot"
                    | "get_applications_and_windows_list"
                    | "get_window_tree"
                    | "validate_element"
                    | "wait_for_element"
                    | "wait_for_change"
                    | "delay"
            )
        }
        "browser_control" => {
            let sub = args.get("tool").and_then(|v| v.as_str()).unwrap_or("");
            matches!(
                sub,
                "browser_snapshot"
                    | "browser_take_screenshot"
                    | "browser_tabs"
                    | "browser_console_messages"
                    | "browser_network_requests"
                    | "browser_wait_for"
            )
        }
        "view_background_job" | "list_background_jobs" => true,
        _ => false,
    }
}

fn is_write_or_edit_tool(canon: &str) -> bool {
    matches!(
        canon,
        "write_file"
            | "edit_file"
            | "delete_file"
            | "move_file"
            | "copy_file"
            | "create_directory"
            | "powershell"
            | "note_write"
            | "note_delete"
            | "memory_add"
            | "manage_todos"
    )
}

fn is_read_only_verification_sig(sig: &str) -> bool {
    let tool = sig.split("::").next().unwrap_or("");
    matches!(
        tool,
        "read_file"
            | "view_file"
            | "search_files"
            | "find_files"
            | "grep_search"
            | "find_by_name"
            | "list_directory"
            | "list_dir"
            | "note_read"
            | "memory_search"
            | "find_tool"
            | "read_skill"
    )
}

impl RepetitionGuard {
    pub fn new(max_same_tool_calls: usize) -> Self {
        Self {
            max_same_tool_calls: max_same_tool_calls.max(2),
            tool_counts: HashMap::new(),
            tool_order: VecDeque::with_capacity(MAX_TOOL_COUNTS_ENTRIES),
            last_sig: None,
            consecutive_same: 0,
            recent_lines: VecDeque::with_capacity(16),
            line_buf: String::new(),
        }
    }

    pub fn check_tool_call(&mut self, name: &str, args: &Value) -> Result<(), String> {
        let canon = name;
        let sig = format!("{canon}::{}", serde_json::to_string(args).unwrap_or_default());
        if self.last_sig.as_deref() == Some(sig.as_str()) {
            self.consecutive_same += 1;
        } else {
            self.last_sig = Some(sig.clone());
            self.consecutive_same = 1;
        }

        // Bir yazma/düzenleme aracı çalıştıktan sonra salt-okunur doğrulama sayaçlarını sıfırla
        // Dosya değiştiyse aynı komutu (ör. `cargo test`) yeniden çalıştırmak da meşrudur.
        if is_write_or_edit_tool(canon) {
            let edits_files = matches!(canon, "write_file" | "edit_file");
            let keep = |k: &str| {
                !is_read_only_verification_sig(k) && !(edits_files && k.starts_with("powershell::"))
            };
            self.tool_counts.retain(|k, _| keep(k));
            self.tool_order.retain(|k| keep(k));
        }

        // Ekran görüntüsü / UI ağacı / tarayıcı snapshot gibi durum gözlem çağrıları
        // araya başka bir eylem (tıklama, yazma, navigasyon) girdiğinde sıfırlanır;
        // yalnızca art arda aynı çağrı yapıldığında tekrar koruması tetiklenir.
        if is_stateful_observe_call(name, args) {
            if self.consecutive_same > self.max_same_tool_calls {
                return Err(format!(
                    "Tekrar koruması: '{name}' aracını araya başka işlem yapmadan aynı argümanlarla art arda {} kez çağırdın — tekrara girdin. Mevcut sonuçlarla ilerle veya farklı bir eylem dene.",
                    self.consecutive_same
                ));
            }
            return Ok(());
        }

        // Ekranda aynı düğmeye ya da tuşa yeniden basmak olağandır ("İleri", Tab, 1-1-1): araya başka iş girince sayı
        // sıfırlanır, yalnızca uzun ve kesintisiz bir dizi durdurulur.
        if matches!(name, "desktop_control" | "browser_control") {
            if self.consecutive_same > self.max_same_tool_calls * 4 {
                return Err(format!(
                    "Tekrar koruması: aynı ekran işlemini art arda {} kez yaptın. Ekrana bakıp işe yarayıp yaramadığını denetle, farklı bir yol dene.",
                    self.consecutive_same
                ));
            }
            return Ok(());
        }

        if let Some(cnt) = self.tool_counts.get_mut(&sig) {
            *cnt += 1;
            let val = *cnt;
            if val > self.max_same_tool_calls {
                return Err(format!(
                    "Tekrar koruması: '{name}' aracını aynı argümanlarla {val} kez çağırdın — tekrara girdin. Aynı çağrıyı yineleme; mevcut sonuçlarla ilerle veya farklı bir yaklaşım/araç dene."
                ));
            }
            return Ok(());
        }

        while self.tool_counts.len() >= MAX_TOOL_COUNTS_ENTRIES {
            if let Some(oldest) = self.tool_order.pop_front() {
                self.tool_counts.remove(&oldest);
            } else {
                break;
            }
        }
        self.tool_order.push_back(sig.clone());
        self.tool_counts.insert(sig, 1);
        Ok(())
    }

    /// Bağlam sıkıştırılınca eski sonuçlar görünmez olur; aynı çağrıyı yinelemek yeniden meşrudur.
    pub fn reset_calls(&mut self) {
        self.tool_counts.clear();
        self.tool_order.clear();
        self.last_sig = None;
        self.consecutive_same = 0;
    }

    pub fn clear_text_lines(&mut self) {
        self.recent_lines.clear();
        self.line_buf.clear();
    }

    /// Çıktıda ardışık aynı uzun satırların (≥24 karakter) 5+ kez tekrarını yakalar;
    /// parça sınırlarında bölünen satırları `line_buf` ile birleştirir.
    pub fn check_text_loop(&mut self, text: &str) -> Result<(), String> {
        self.line_buf.push_str(text);
        while let Some(nl) = self.line_buf.find('\n') {
            let raw_line: String = self.line_buf.drain(..=nl).collect();
            let trimmed = raw_line.trim();
            if trimmed.chars().count() < 24 {
                continue;
            }
            let same = self.recent_lines.iter().filter(|l| l.as_str() == trimmed).count();
            if same >= 4 {
                return Err("Tekrar koruması: aynı ifadeyi art arda tekrarlayarak döngüye girdin. Tekrarı bırak ve farklı bir ifadeyle kaldığın yerden devam et.".into());
            }
            if self.recent_lines.len() >= 12 {
                self.recent_lines.pop_front();
            }
            self.recent_lines.push_back(trimmed.to_string());
        }
        if self.line_buf.len() > 16_384 {
            let keep_from = self.line_buf.len() - 4096;
            let boundary = (keep_from..self.line_buf.len())
                .find(|&i| self.line_buf.is_char_boundary(i))
                .unwrap_or(self.line_buf.len());
            self.line_buf.drain(..boundary);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repair_relaxed_json;

    #[test]
    fn span_isolation_ignores_code_blocks_and_inline_code() {
        let md = "Örnek:\n```xml\n<tool_call>{\"name\":\"powershell\",\"arguments\":{\"command\":\"rm\"}}</tool_call>\n```\nVe `<tool_call>{\"name\":\"read_file\"}</tool_call>` sadece metindir.";
        assert!(extract_healed_tool_calls(md).is_empty());
    }

    #[test]
    fn heals_relaxed_json_comments_single_quotes_trailing_commas_and_unclosed() {
        let cases = [
            "{\"a\": 1,}",
            "{'name': 'read_file', 'arguments': {'path': 'a.rs',},}",
            "```json\n// yorum\n{\"name\": \"note_read\", /* blok */ \"arguments\": {\"ad\": \"x.md\",}}\n```",
            "{\"name\": \"web_search\", \"arguments\": {\"query\": \"rust\"",
        ];
        for c in cases {
            assert!(repair_relaxed_json(c).is_some(), "onarılamadı: {c}");
        }
    }

    #[test]
    fn extracts_xml_function_and_gemma_and_unclosed_tool_call() {
        let xml = "<tool_call><function=read_file><parameter=path>Cargo.toml</parameter><parameter=limit>50</parameter></function></tool_call>";
        let c1 = extract_healed_tool_calls(xml);
        assert_eq!(c1.len(), 1);
        assert_eq!(c1[0].name, "read_file");
        assert_eq!(c1[0].arguments["limit"], json!(50));

        let unclosed = "Bakıyorum <tool_call>{\"name\":\"note_read\",\"arguments\":{\"ad\":\"plan.md\"}}";
        let c2 = extract_healed_tool_calls(unclosed);
        assert_eq!(c2.len(), 1);
        assert_eq!(c2[0].name, "note_read");

        let gemma = "Şimdi arıyorum call:web_search{'query': 'unsloth',}";
        let c3 = extract_healed_tool_calls(gemma);
        assert_eq!(c3.len(), 1);
        assert_eq!(c3[0].name, "web_search");
        assert_eq!(c3[0].arguments["query"], json!("unsloth"));
    }

    #[test]
    fn thinking_stream_splitter_handles_chunk_boundaries_and_stray_close() {
        let mut sp = ThinkingStreamSplitter::new(None);
        let (r1, c1) = sp.push("Ön <thi");
        let (r2, c2) = sp.push("nk>gizli plan</th");
        let (r3, c3) = sp.push("ink>Sonuç</think> tamam");
        let (r4, c4) = sp.flush();
        assert_eq!(format!("{r1}{r2}{r3}{r4}"), "gizli plan");
        assert_eq!(format!("{c1}{c2}{c3}{c4}"), "Ön Sonuç tamam");
    }

    #[test]
    fn repetition_guard_stops_tool_and_text_loops() {
        let mut g = RepetitionGuard::new(2);
        let a = json!({"path": "a.rs"});
        assert!(g.check_tool_call("read_file", &a).is_ok());
        assert!(g.check_tool_call("read_file", &a).is_ok());
        assert!(g.check_tool_call("read_file", &a).is_err());

        let loop_txt = "Bu cümle gereksiz yere kendini tekrar ediyor.\n".repeat(6);
        assert!(g.check_text_loop(&loop_txt).is_err());
    }

    #[test]
    fn pressing_the_same_button_again_is_allowed_but_not_forever() {
        let mut g = RepetitionGuard::new(3);
        let next = json!({ "tool": "click_element", "args": { "x": 900, "y": 950 } });
        for page in 0..30 {
            assert!(g.check_tool_call("desktop_control", &next).is_ok(), "sayfa {page}");
            assert!(g.check_tool_call("desktop_control", &json!({ "tool": "click_element", "args": { "x": page, "y": 1 } })).is_ok());
        }
        let stuck = (0..40).find(|_| g.check_tool_call("desktop_control", &next).is_err());
        assert!(stuck.is_some_and(|n| (5..=12).contains(&n)), "{stuck:?}");
    }

    #[test]
    fn edit_test_cycle_is_not_blocked_but_blind_repeats_are() {
        let mut g = RepetitionGuard::new(3);
        let test = json!({"command": "cargo test"});
        for i in 0..20 {
            assert!(g.check_tool_call("edit_file", &json!({"path": "a.rs", "old_text": i})).is_ok());
            assert!(g.check_tool_call("powershell", &test).is_ok(), "tur {i}");
        }
        for _ in 0..2 {
            assert!(g.check_tool_call("powershell", &test).is_ok());
        }
        assert!(g.check_tool_call("powershell", &test).is_err());
        g.reset_calls();
        assert!(g.check_tool_call("powershell", &test).is_ok());
    }

    #[test]
    fn heal_tool_arguments_utf8_error_does_not_panic_and_trailing_backslash_heals() {
        // 200. byte çok-baytlı Türkçe 'ş' karakterinin ortasına denk gelecek uzun bozuk girdi
        let bad = format!("{{{}}}", "ş".repeat(150));
        let err = crate::heal_tool_arguments(&bad).unwrap_err();
        assert!(err.starts_with("JSON onarılamadı: "));

        // Ortasından kesilen yol, başka bir yoldur: gevşek okuyucu tamamlar ama araç çağrısı sayılmaz.
        let truncated = r#"{"path": "C:\\Users\\"#;
        assert_eq!(repair_relaxed_json(truncated).unwrap()["path"], json!("C:\\Users\\"));
        assert!(crate::heal_tool_arguments(truncated).unwrap_err().contains("yarıda kesildi"));
    }

    #[test]
    fn extract_healed_tool_calls_handles_multiple_unclosed_bare_functions_and_thought_cap() {
        let bare = "<function=note_read><parameter=name>a.md</parameter><function=read_file><parameter=path>b.rs</parameter>";
        let calls = extract_healed_tool_calls(bare);
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].name, "note_read");
        assert_eq!(calls[0].arguments["name"], json!("a.md"));
        assert_eq!(calls[1].name, "read_file");
        assert_eq!(calls[1].arguments["path"], json!("b.rs"));

        let mut sp = ThinkingStreamSplitter::new(Some(5));
        let (r1, c1) = sp.push("<think>şğüöç12345</think>Yanıt");
        let (r2, c2) = sp.flush();
        assert_eq!(format!("{r1}{r2}"), "şğüöç");
        assert_eq!(format!("{c1}{c2}"), "Yanıt");
    }

    #[test]
    fn module11_healing_regressions_unclosed_followed_by_closed_and_non_object_args() {
        // P1-2 regresyon: ilk <tool_call> kapanmadan ikincisi gelirse ikisi de çıkarılmalı
        let mixed = "<tool_call>{\"name\":\"read_file\",\"arguments\":{\"path\":\"a.rs\"}}<tool_call>{\"name\":\"read_file\",\"arguments\":{\"path\":\"b.rs\"}}</tool_call>";
        let calls = extract_healed_tool_calls(mixed);
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].arguments["path"], json!("a.rs"));
        assert_eq!(calls[1].arguments["path"], json!("b.rs"));

        // P0-3 regresyon: nesne-dışı arguments (array/null) daima {} nesnesine normalize edilmeli
        let non_obj = "<tool_call>{\"name\":\"list_directory\",\"arguments\":[1,2,3]}</tool_call>";
        let c = extract_healed_tool_calls(non_obj);
        assert_eq!(c.len(), 1);
        assert!(c[0].arguments.is_object());

        // P1-1 regresyon: büyük harfli ```JSON çiti ve ':' sonrası kırpılma onarılmalı
        assert!(repair_relaxed_json("```JSON\n{\"a\": 1,}\n```").is_some());
        let trunc_colon = repair_relaxed_json("{\"path\":").expect("':' sonrası null tamamlanmalı");
        assert_eq!(trunc_colon["path"], Value::Null);
    }

    #[test]
    fn thinking_stream_splitter_handles_thought_case_insensitive_and_code_fences() {
        let mut sp = ThinkingStreamSplitter::new(None);
        let (r1, c1) = sp.push("Örnek:\n```xml\n<think>kod içi</think>\n```\n<THO");
        let (r2, c2) = sp.push("UGHT>gerçek düşünce</Thought>Yanıt");
        let (r3, c3) = sp.flush();
        assert_eq!(format!("{r1}{r2}{r3}"), "gerçek düşünce");
        assert_eq!(format!("{c1}{c2}{c3}"), "Örnek:\n```xml\n<think>kod içi</think>\n```\nYanıt");
    }

    #[test]
    fn repetition_guard_resets_readonly_after_write_bounds_map_and_buffers_split_lines() {
        let mut g = RepetitionGuard::new(2);
        let r_args = json!({"path": "main.rs"});
        assert!(g.check_tool_call("read_file", &r_args).is_ok());
        assert!(g.check_tool_call("read_file", &r_args).is_ok());
        // Yazma/düzenleme aracı salt-okunur doğrulama sayaçlarını sıfırlamalı
        assert!(g.check_tool_call("edit_file", &json!({"path": "main.rs"})).is_ok());
        assert!(g.check_tool_call("read_file", &r_args).is_ok());
        assert!(g.check_tool_call("read_file", &r_args).is_ok());

        // 256 üst sınırı: 300 farklı çağrı belleği şişirmemeli
        for i in 0..300 {
            let _ = g.check_tool_call("read_file", &json!({"path": format!("f_{i}.rs")}));
        }
        assert!(g.tool_counts.len() <= MAX_TOOL_COUNTS_ENTRIES);

        // Parça sınırlarında bölünmüş tekrar eden satırlar yakalanmalı
        let repeated = "Bu uzun satır parça sınırında bölünse bile yakalanmalıdır.";
        for _ in 0..4 {
            assert!(g.check_text_loop(&repeated[..15]).is_ok());
            assert!(g.check_text_loop(&format!("{}\n", &repeated[15..])).is_ok());
        }
        assert!(g.check_text_loop(&repeated[..15]).is_ok());
        assert!(g.check_text_loop(&format!("{}\n", &repeated[15..])).is_err());
    }

    #[test]
    fn find_think_spans_ignores_close_in_code_and_escapes_single_quote_controls() {
        let text = "<think>Plan `</think>` <tool_call>{\"name\":\"read_file\",\"arguments\":{\"path\":\"a.rs\"}}</tool_call> devam</think>";
        let calls = extract_healed_tool_calls(text);
        assert!(calls.is_empty(), "kod içindeki </think> bloğu erken kapatmamalı");

        let relaxed = "{'msg': 'satır1\nsatır2\x07zil'}";
        let repaired = repair_relaxed_json(relaxed).expect("tek tırnak + kontrol karakteri onarılmalı");
        assert_eq!(repaired["msg"], json!("satır1\nsatır2\x07zil"));
    }

    #[test]
    fn text_tool_calls_are_cut_from_text_and_held_from_stream() {
        let text = "Okuyorum. <tool_call>\n<function=note_write>\n<parameter=name>\na.md\n</parameter>\n<parameter=content>\n42\n</parameter>\n</function>\n</tool_call> Bitti.";
        let (calls, clean) = split_text_tool_calls(text);
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].arguments, json!({"name": "a.md", "content": "42"}));
        assert_eq!(clean, "Okuyorum.  Bitti.");

        // Her olası parça sınırında yalnızca çağrı öncesi metin görünür.
        for n in 1..text.len() {
            if !text.is_char_boundary(n) { continue; }
            let mut hold = ToolTagHold::default();
            let shown = hold.push(&text[..n]) + &hold.push(&text[n..]);
            assert_eq!(shown, "Okuyorum. ", "sınır {n}");
            assert_eq!(shown.len() + hold.held_len(), text.len());
        }
        let mut plain = ToolTagHold::default();
        assert_eq!(plain.push("a < b, <div>") + &plain.push(" ve <t"), "a < b, <div> ve ");
        assert_eq!(plain.push("able>"), "<table>");

        // Kod bloğundaki örnek çağrı sayılmaz ve metinden silinmez.
        let doc = "```xml\n<tool_call>{\"name\":\"x\"}</tool_call>\n```";
        assert_eq!(split_text_tool_calls(doc).1, doc);
    }

    #[test]
    fn a_call_cut_in_the_middle_is_never_run() {
        for raw in [r#"{"path":"a.rs","content":"yarım"#, r#"{"path":"a.rs","#, r#"{"path":"a.rs","content":"#, "{'path':'a.r"] {
            assert!(crate::heal_tool_arguments(raw).is_err(), "{raw}");
        }
        assert!(crate::heal_tool_arguments(r#"{"path":"a.rs""#).is_ok(), "yalnızca parantezi eksik olan onarılır");
        for raw in [
            "<tool_call>{\"name\":\"write_file\",\"arguments\":{\"path\":\"a\",\"content\":\"yar",
            "<tool_call>\n<function=write_file>\n<parameter=path>\na\n</parameter>\n<parameter=content>\nyar",
            "<function=write_file><parameter=path>a</parameter><parameter=cont",
            "call:write_file{\"path\":\"a\",\"content\":\"yar",
        ] {
            let calls = extract_healed_tool_calls(raw);
            assert_eq!((calls.len(), calls[0].name.as_str()), (1, "write_file"), "{raw}");
            assert!(calls[0].error.is_some(), "{raw}: {calls:?}");
        }
        // Bütün alanları gelmiş ama kapanmamış çağrı, yanıt uzunlukta kesilmediyse geçerlidir.
        let open = extract_healed_tool_calls("<function=read_file><parameter=path>a</parameter>");
        assert!(open[0].error.is_none() && open[0].open);
    }

    #[test]
    fn content_keeps_its_indentation_and_may_describe_calls() {
        let text = "<tool_call>\n<function=edit_file>\n<parameter=path>\n a.rs \n</parameter>\n<parameter=old_text>\n    let a = 1;\n\n</parameter>\n<parameter=new_text>\n    // </parameter> ve <tool_call> anlatımı\n    let a = 2;\n</parameter>\n</function>\n</tool_call>";
        let (calls, clean) = split_text_tool_calls(text);
        assert_eq!((calls.len(), clean.as_str()), (1, ""));
        assert_eq!(calls[0].arguments, json!({ "path": "a.rs", "old_text": "    let a = 1;\n", "new_text": "    // </parameter> ve <tool_call> anlatımı\n    let a = 2;" }));

        // JSON içeriğindeki örnek çağrı gerçeğinin yerine geçmez.
        let inner = "<function=powershell><parameter=command>dir</parameter></function></tool_call> son";
        let text = format!("<tool_call>{}</tool_call> tamam", json!({ "name": "write_file", "arguments": { "path": "b.md", "content": inner } }));
        let (calls, clean) = split_text_tool_calls(&text);
        assert_eq!((calls.len(), calls[0].name.as_str(), clean.as_str()), (1, "write_file", " tamam"));
        assert_eq!(calls[0].arguments["content"], inner);
    }

    #[test]
    fn quoted_indented_and_described_calls_are_not_run() {
        let call = "<tool_call>{\"name\":\"powershell\",\"arguments\":{\"command\":\"dir\"}}</tool_call>";
        for text in [
            format!("Belgede şöyle yazıyor:\n> {call}"),
            format!("Örnek:\n\n    {call}\n"),
            format!("<!-- {call} -->"),
            format!("<thinking>belki {call}</thinking> Vazgeçtim."),
            "Biçim <function=ad> şeklindedir.".to_string(),
            "Çağrı call:delete_file{\"path\":\"a\"} diye yazılır.".to_string(),
        ] {
            let (calls, clean) = split_text_tool_calls(&text);
            assert!(calls.is_empty(), "{text}: {calls:?}");
            assert_eq!(clean, text);
        }
        // Çağrının içindeki açık kalmış kod çiti sonraki çağrıyı gizlemez.
        let first = "<tool_call>{\"name\":\"note_write\",\"arguments\":{\"content\":\"```\"}}</tool_call>";
        assert_eq!(extract_healed_tool_calls(&format!("{first}\n{call}")).len(), 2);
        // Tek etikette iki çağrı.
        let pair = "<tool_call>\n{\"name\":\"a\",\"arguments\":{}}\n{\"name\":\"b\",\"arguments\":{}}\n</tool_call>";
        assert_eq!(extract_healed_tool_calls(pair).iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["a", "b"]);
    }

    #[test]
    fn explaining_the_think_tag_does_not_hide_the_answer() {
        let text = "Model `<think>` etiketiyle düşünür.\nSonra yanıtlar.";
        for n in (1..text.len()).filter(|n| text.is_char_boundary(*n)) {
            let mut split = ThinkingStreamSplitter::new(None);
            let parts = [split.push(&text[..n]), split.push(&text[n..]), split.flush()];
            let joined = |pick: fn(&(String, String)) -> &str| parts.iter().map(pick).collect::<String>();
            assert_eq!((joined(|p| &p.0), joined(|p| &p.1)), (String::new(), text.to_string()), "sınır {n}");
        }
    }
}

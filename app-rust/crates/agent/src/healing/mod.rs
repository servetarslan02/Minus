//! Span-izole çok formatlı tool-call onarımı (`tool_healing`), `relaxed_json`,
//! gerçek zamanlı `<think>` akış ayırıcı (`ThinkingStreamSplitter`) ve
//! tekrar/sonsuz döngü koruması (`RepetitionGuard`).

mod stream;
pub use stream::{extract_healed_tool_calls, RepetitionGuard, ThinkingStreamSplitter};

use serde_json::{json, Value};


/// Markdown kod blokları (CommonMark satır-başı ```` ``` ```` / `~~~`, 3+ uzunluk) ve
/// çoklu backtick satır içi kod (`...`, ``...``) aralıklarını çıkarır.
/// Bu aralıkların içindeki `<tool_call>` veya JSON parçaları asla gerçek araç çağrısı sayılmaz.
pub fn find_code_spans(text: &str) -> Vec<(usize, usize)> {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut spans = Vec::new();
    let mut i = 0usize;

    while i < len {
        // Satır başında (en fazla 3 boşluk girintili) fenced code block kontrolü: ```+ veya ~~~+
        let at_line_start = i == 0 || bytes[i - 1] == b'\n';
        if at_line_start {
            let mut indent = 0usize;
            while i + indent < len && indent < 3 && bytes[i + indent] == b' ' {
                indent += 1;
            }
            let fstart = i + indent;
            if fstart < len && (bytes[fstart] == b'`' || bytes[fstart] == b'~') {
                let fchar = bytes[fstart];
                let mut flen = 0usize;
                while fstart + flen < len && bytes[fstart + flen] == fchar {
                    flen += 1;
                }
                if flen >= 3 {
                    // Info string'de backtick fence için backtick bulunamaz (CommonMark kuralı)
                    let mut line_end = fstart + flen;
                    let mut info_has_backtick = false;
                    while line_end < len && bytes[line_end] != b'\n' {
                        if fchar == b'`' && bytes[line_end] == b'`' {
                            info_has_backtick = true;
                        }
                        line_end += 1;
                    }
                    if !info_has_backtick {
                        let span_start = i;
                        let mut cur = if line_end < len { line_end + 1 } else { len };
                        let mut span_end = len;
                        while cur < len {
                            let mut c_indent = 0usize;
                            while cur + c_indent < len && c_indent < 3 && bytes[cur + c_indent] == b' ' {
                                c_indent += 1;
                            }
                            let cf = cur + c_indent;
                            let mut cflen = 0usize;
                            while cf + cflen < len && bytes[cf + cflen] == fchar {
                                cflen += 1;
                            }
                            let mut next_nl = cf + cflen;
                            let mut trailing_ws_only = true;
                            while next_nl < len && bytes[next_nl] != b'\n' {
                                if !matches!(bytes[next_nl], b' ' | b'\t' | b'\r') {
                                    trailing_ws_only = false;
                                }
                                next_nl += 1;
                            }
                            let after_line = if next_nl < len { next_nl + 1 } else { len };
                            if cflen >= flen && trailing_ws_only {
                                span_end = after_line;
                                break;
                            }
                            cur = after_line;
                        }
                        spans.push((span_start, span_end));
                        i = span_end;
                        continue;
                    }
                }
            }
        }

        // Satır içi çoklu/tekli backtick (`...`, ``...``, ```...```)
        if bytes[i] == b'`' {
            let start = i;
            let mut ticks = 0usize;
            while i + ticks < len && bytes[i + ticks] == b'`' {
                ticks += 1;
            }
            let mut j = i + ticks;
            let mut closed = None;
            while j < len {
                if bytes[j] == b'\n' {
                    break;
                }
                if bytes[j] == b'`' {
                    let mut close_ticks = 0usize;
                    while j + close_ticks < len && bytes[j + close_ticks] == b'`' {
                        close_ticks += 1;
                    }
                    if close_ticks == ticks {
                        closed = Some(j + close_ticks);
                        break;
                    }
                    j += close_ticks;
                    continue;
                }
                j += 1;
            }
            if let Some(end) = closed {
                spans.push((start, end));
                i = end;
            } else {
                i += ticks;
            }
            continue;
        }

        i += 1;
    }
    spans
}

/// `<think>...</think>` ve `<thought>...</thought>` akıl yürütme bloklarının (kapanmamış olanlar dahil)
/// bayt aralıklarını çıkarır. Kod blokları içindeki literal `<think>` ifadeleri yok sayılır.
pub fn find_think_spans(text: &str) -> Vec<(usize, usize)> {
    let code_spans = find_code_spans(text);
    let lower = text.to_ascii_lowercase();
    let mut spans = Vec::new();
    let mut search_from = 0usize;

    while search_from < lower.len() {
        let next_think = lower[search_from..].find("<think>").map(|p| (search_from + p, "<think>", "</think>"));
        let next_thought = lower[search_from..].find("<thought>").map(|p| (search_from + p, "<thought>", "</thought>"));
        let chosen = match (next_think, next_thought) {
            (Some(a), Some(b)) => if a.0 <= b.0 { Some(a) } else { Some(b) },
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        };
        let Some((start, open_tag, close_tag)) = chosen else {
            break;
        };
        if in_any_span(start, &code_spans) {
            search_from = start + open_tag.len();
            continue;
        }
        let body_start = start + open_tag.len();
        let end = if let Some(rel_end) = lower[body_start..].find(close_tag) {
            body_start + rel_end + close_tag.len()
        } else {
            text.len()
        };
        spans.push((start, end));
        search_from = end;
    }
    spans
}

pub(super) fn in_any_span(pos: usize, spans: &[(usize, usize)]) -> bool {
    spans.iter().any(|&(s, e)| pos >= s && pos < e)
}

/// Yorumlu (`//`, `/* */`), tek tırnaklı, sondan virgüllü veya markdown çitli gevşek JSON'u onarır.
pub fn repair_relaxed_json(raw: &str) -> Option<Value> {
    let mut s = raw.trim().to_string();
    if s.is_empty() {
        return None;
    }
    if s.starts_with("```") {
        if let Some(nl) = s.find('\n') {
            s = s[nl + 1..].trim().to_string();
        } else {
            s = s.trim_start_matches('`').trim().to_string();
        }
    }
    if let Some(rest) = s.strip_suffix("```") {
        s = rest.trim().to_string();
    }

    if let Ok(v) = serde_json::from_str::<Value>(&s) {
        return Some(v);
    }

    // 1) Yorumları (// ve /* */) string dışında temizle ve string içi ham kontrol karakterlerini kaçışla
    let no_comments = escape_raw_control_chars_in_strings(&strip_json_comments(&s));
    if let Ok(v) = serde_json::from_str::<Value>(&no_comments) {
        return Some(v);
    }

    // 2) Sondan virgülleri ve tek tırnaklı anahtar/değerleri düzelt
    let fixed_quotes = normalize_single_quotes(&no_comments);
    let no_trailing = strip_trailing_commas(&fixed_quotes);
    if let Ok(v) = serde_json::from_str::<Value>(&no_trailing) {
        return Some(v);
    }

    // 3) Eksik kapanış parantezlerini dengeli tamamla
    let balanced = auto_close_brackets(&no_trailing);
    let balanced_clean = strip_trailing_commas(&balanced);
    if let Ok(v) = serde_json::from_str::<Value>(&balanced_clean) {
        return Some(v);
    }

    // 4) İçinden ilk dengeli {...} bloğunu çekip tekrar dene
    if let Some(obj_slice) = extract_first_balanced_object(&balanced_clean) {
        let cleaned = strip_trailing_commas(obj_slice);
        if let Ok(v) = serde_json::from_str::<Value>(&cleaned) {
            return Some(v);
        }
    }
    None
}

fn escape_raw_control_chars_in_strings(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 16);
    let mut in_str = false;
    let mut escaped = false;
    for c in input.chars() {
        if in_str {
            if escaped {
                out.push(c);
                escaped = false;
            } else if c == '\\' {
                out.push(c);
                escaped = true;
            } else if c == '"' {
                out.push(c);
                in_str = false;
            } else if c == '\n' {
                out.push_str("\\n");
            } else if c == '\r' {
                out.push_str("\\r");
            } else if c == '\t' {
                out.push_str("\\t");
            } else {
                out.push(c);
            }
        } else {
            if c == '"' {
                in_str = true;
            }
            out.push(c);
        }
    }
    out
}

fn strip_json_comments(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    let mut in_str = false;
    let mut quote = '"';
    let mut escaped = false;

    while i < chars.len() {
        let c = chars[i];
        if in_str {
            out.push(c);
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == quote {
                in_str = false;
            }
            i += 1;
            continue;
        }
        if c == '"' || c == '\'' {
            in_str = true;
            quote = c;
            out.push(c);
            i += 1;
            continue;
        }
        if c == '/' && i + 1 < chars.len() && chars[i + 1] == '/' {
            i += 2;
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }
        if c == '/' && i + 1 < chars.len() && chars[i + 1] == '*' {
            i += 2;
            while i + 1 < chars.len() && !(chars[i] == '*' && chars[i + 1] == '/') {
                i += 1;
            }
            i = (i + 2).min(chars.len());
            continue;
        }
        out.push(c);
        i += 1;
    }
    out
}

fn normalize_single_quotes(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    let mut in_double = false;
    let mut escaped = false;

    while i < chars.len() {
        let c = chars[i];
        if in_double {
            out.push(c);
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_double = false;
            }
            i += 1;
            continue;
        }
        if c == '"' {
            in_double = true;
            out.push(c);
            i += 1;
            continue;
        }
        if c == '\'' {
            out.push('"');
            i += 1;
            while i < chars.len() {
                let sc = chars[i];
                if sc == '\\' && i + 1 < chars.len() {
                    if chars[i + 1] == '\'' {
                        out.push('\'');
                    } else {
                        out.push('\\');
                        out.push(chars[i + 1]);
                    }
                    i += 2;
                    continue;
                }
                if sc == '\'' {
                    out.push('"');
                    i += 1;
                    break;
                }
                if sc == '"' {
                    out.push_str("\\\"");
                } else {
                    out.push(sc);
                }
                i += 1;
            }
            continue;
        }
        out.push(c);
        i += 1;
    }
    out
}

fn strip_trailing_commas(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len());
    let mut in_str = false;
    let mut escaped = false;
    let mut i = 0;

    while i < chars.len() {
        let c = chars[i];
        if in_str {
            out.push(c);
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        if c == '"' {
            in_str = true;
            out.push(c);
            i += 1;
            continue;
        }
        if c == ',' {
            let mut j = i + 1;
            while j < chars.len() && chars[j].is_whitespace() {
                j += 1;
            }
            if j < chars.len() && (chars[j] == '}' || chars[j] == ']') {
                i += 1;
                continue;
            }
        }
        out.push(c);
        i += 1;
    }
    out
}

fn auto_close_brackets(input: &str) -> String {
    let mut stack: Vec<char> = Vec::new();
    let mut in_str = false;
    let mut escaped = false;
    for c in input.chars() {
        if in_str {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_str = false;
            }
            continue;
        }
        match c {
            '"' => in_str = true,
            '{' => stack.push('}'),
            '[' => stack.push(']'),
            '}' | ']'
                if stack.last() == Some(&c) => {
                    stack.pop();
                }
            _ => {}
        }
    }
    let mut out = input.to_string();
    if in_str {
        if escaped {
            out.push('\\');
        }
        out.push('"');
    } else if out.trim_end().ends_with(':') {
        out.push_str(" null");
    }
    while let Some(close) = stack.pop() {
        out.push(close);
    }
    out
}

pub(super) fn extract_first_balanced_object(input: &str) -> Option<&str> {
    let start = input.find('{')?;
    let mut depth = 0usize;
    let mut in_str = false;
    let mut escaped = false;
    for (rel_idx, c) in input[start..].char_indices() {
        if in_str {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_str = false;
            }
            continue;
        }
        match c {
            '"' => in_str = true,
            '{' => depth += 1,
            '}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(&input[start..start + rel_idx + 1]);
                }
            }
            _ => {}
        }
    }
    None
}

/// Onarılmış araç çağrısı.
#[derive(Clone, Debug, PartialEq)]
pub struct HealedToolCall {
    pub name: String,
    pub arguments: Value,
    pub healed: bool,
    pub format: &'static str,
}

/// Native `delta.tool_calls` argüman dizesini onarır (boşsa `{}`, bozuksa `repair_relaxed_json`).
/// Yalnızca JSON nesnesi (`Value::Object`) kabul edilir; primitif/dizi HTTP 400'e yol açacağı için reddedilir.
pub fn heal_tool_arguments(raw: &str) -> Result<(Value, bool), String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok((json!({}), false));
    }
    if let Ok(v) = serde_json::from_str::<Value>(trimmed) {
        if v.is_object() {
            return Ok((v, false));
        }
        return Err("JSON argümanları bir nesne (object) olmalıdır".to_string());
    }
    if let Some(v) = repair_relaxed_json(trimmed) {
        if v.is_object() {
            return Ok((v, true));
        }
        return Err("Onarılan JSON argümanları bir nesne (object) olmalıdır".to_string());
    }
    let preview: String = trimmed.chars().take(200).collect();
    Err(format!("JSON onarılamadı: {preview}"))
}


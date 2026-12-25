//! Span-izole çok formatlı tool-call onarımı (`tool_healing`), `relaxed_json`,
//! gerçek zamanlı `<think>` akış ayırıcı (`ThinkingStreamSplitter`) ve
//! tekrar/sonsuz döngü koruması (`RepetitionGuard`).

mod stream;
pub use stream::{extract_healed_tool_calls, RepetitionGuard, ThinkingStreamSplitter};

use serde_json::{json, Value};


/// Markdown kod blokları (``` ... ```) ve satır içi kod (`...`) aralıklarını çıkarır.
/// Bu aralıkların içindeki `<tool_call>` veya JSON parçaları asla gerçek araç çağrısı sayılmaz.
pub fn find_code_spans(text: &str) -> Vec<(usize, usize)> {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut spans = Vec::new();
    let mut i = 0;

    while i < len {
        // Üçlü backtick (```)
        if i + 2 < len && bytes[i] == b'`' && bytes[i + 1] == b'`' && bytes[i + 2] == b'`' {
            let start = i;
            i += 3;
            while i < len {
                if i + 2 < len && bytes[i] == b'`' && bytes[i + 1] == b'`' && bytes[i + 2] == b'`' {
                    i += 3;
                    break;
                }
                i += 1;
            }
            spans.push((start, i));
            continue;
        }
        // Tekli backtick (`...`)
        if bytes[i] == b'`' {
            let start = i;
            i += 1;
            while i < len && bytes[i] != b'`' && bytes[i] != b'\n' {
                i += 1;
            }
            if i < len && bytes[i] == b'`' {
                i += 1;
                spans.push((start, i));
            }
            continue;
        }
        i += 1;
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
    if let Some(rest) = s.strip_prefix("```json") {
        s = rest.trim().to_string();
    } else if let Some(rest) = s.strip_prefix("```") {
        s = rest.trim().to_string();
    }
    if let Some(rest) = s.strip_suffix("```") {
        s = rest.trim().to_string();
    }

    if let Ok(v) = serde_json::from_str::<Value>(&s) {
        return Some(v);
    }

    // 1) Yorumları (// ve /* */) string dışında temizle
    let no_comments = strip_json_comments(&s);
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
            '}' | ']' => {
                if stack.last() == Some(&c) {
                    stack.pop();
                }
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
pub fn heal_tool_arguments(raw: &str) -> Result<(Value, bool), String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok((json!({}), false));
    }
    if let Ok(v) = serde_json::from_str::<Value>(trimmed) {
        return Ok((v, false));
    }
    if let Some(v) = repair_relaxed_json(trimmed) {
        return Ok((v, true));
    }
    let preview: String = trimmed.chars().take(200).collect();
    Err(format!("JSON onarılamadı: {preview}"))
}


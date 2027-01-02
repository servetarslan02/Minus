//! Arama deseni: Türkçe büyük/küçük harf ve düz metin.

use super::*;

pub(super) fn is_dotless_i(c: char) -> bool {
    matches!(c, 'i' | 'ı' | 'I' | 'İ')
}

/// Türkçe i/ı/I/İ harflerini birbirine denk sayan desen üretir (geri kalan harfler `(?i)` ile eşleşir).
pub(super) fn fold_turkish_i(pattern: &str) -> String {
    let chars: Vec<char> = pattern.chars().collect();
    let mut out = String::with_capacity(pattern.len() + 16);
    let mut i = 0usize;
    let mut in_class = false;
    while i < chars.len() {
        let c = chars[i];
        if c == '\\' {
            out.push(c);
            i += 1;
            if let Some(&n) = chars.get(i) {
                out.push(n);
                i += 1;
                if matches!(n, 'p' | 'P' | 'x' | 'u' | 'U') && chars.get(i) == Some(&'{') {
                    while let Some(&k) = chars.get(i) {
                        out.push(k);
                        i += 1;
                        if k == '}' {
                            break;
                        }
                    }
                }
            }
            continue;
        }
        if in_class {
            let ranged = chars.get(i + 1) == Some(&'-') || (i > 0 && chars[i - 1] == '-');
            if is_dotless_i(c) && !ranged {
                out.push_str("iıIİ");
            } else {
                out.push(c);
                in_class = c != ']';
            }
            i += 1;
            continue;
        }
        if c == '[' {
            in_class = true;
            out.push(c);
            i += 1;
            while matches!(chars.get(i), Some('^')) || (chars.get(i) == Some(&']') && matches!(chars[i - 1], '[' | '^')) {
                out.push(chars[i]);
                i += 1;
            }
            continue;
        }
        if c == '(' && chars.get(i + 1) == Some(&'?') {
            // Bayrak veya adlandırılmış grup başlığı: olduğu gibi geçir.
            while let Some(&k) = chars.get(i) {
                out.push(k);
                i += 1;
                if matches!(k, ':' | ')' | '>') {
                    break;
                }
            }
            continue;
        }
        if is_dotless_i(c) {
            out.push_str("[iıIİ]");
        } else {
            out.push(c);
        }
        i += 1;
    }
    out
}

pub(super) fn escape_literal(q: &str) -> String {
    let mut out = String::with_capacity(q.len() + 8);
    for c in q.chars() {
        if matches!(
            c,
            '\\' | '.' | '+' | '*' | '?' | '(' | ')' | '|' | '[' | ']' | '{' | '}' | '^' | '$' | '#' | '&' | '-' | '~'
        ) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

pub(super) fn looks_like_regex(q: &str) -> bool {
    let b = q.as_bytes();
    if q.contains('|') || q.starts_with('^') || (q.ends_with('$') && q.len() > 1) {
        return true;
    }
    b.windows(2).any(|w| {
        (w[0] == b'\\' && !w[1].is_ascii_alphanumeric() && w[1] != b'\\')
            || (w[0] == b'\\' && matches!(w[1], b'd' | b'D' | b'w' | b'W' | b's' | b'S' | b'b'))
            || (matches!(w[0], b'.' | b']' | b')') && matches!(w[1], b'*' | b'+' | b'?'))
    })
}

#[derive(Clone)]
pub struct LineMatcher {
    pub(super) inner: RegexMatcher,
}

impl LineMatcher {
    /// `regex: None` iken sorgu regex gibi görünüyorsa regex, değilse düz metin olarak derlenir.
    pub fn compile(query: &str, regex: Option<bool>) -> Result<Self, String> {
        let build = |pat: &str| {
            RegexMatcherBuilder::new()
                .case_insensitive(true)
                .multi_line(true)
                .crlf(true)
                .build(&fold_turkish_i(pat))
        };
        let literal = escape_literal(query);
        if !regex.unwrap_or_else(|| looks_like_regex(query)) {
            return build(&literal).map(|inner| Self { inner }).map_err(|e| e.to_string());
        }
        match build(query) {
            Ok(inner) if regex == Some(true) => Ok(Self { inner }),
            // `a || b` gibi kod, regex sayılınca boş metinle, yani her satırla eşleşirdi.
            Ok(inner) if !inner.is_match(b"").unwrap_or(true) => {
                // Tahmin yanlış olabilir (`arr[0]+1`): metnin kendisi de aranır.
                Ok(Self { inner: build(&format!("(?:{query})|{literal}")).unwrap_or(inner) })
            }
            Err(e) if regex == Some(true) => Err(format!("Geçersiz regex: {e}")),
            // Otomatik algılamada bozuk regex (ör. `foo(|`) düz metin sayılır.
            _ => build(&literal).map(|inner| Self { inner }).map_err(|e| e.to_string()),
        }
    }
}

//! Hata metinlerinden anahtarları siler.


/// Bulut hata gövdelerinde yankılanabilecek API anahtarlarını ve Bearer token'larını maskeler.
pub fn redact_error_secrets(text: &str, api_key: &str) -> String {
    let mut out = text.to_string();
    let trimmed_key = api_key.trim();
    if trimmed_key.len() >= 6 && out.contains(trimmed_key) {
        out = out.replace(trimmed_key, "[REDACTED_KEY]");
    }

    // Büyük/küçük harf duyarsız `Bearer <token>` maskeleme
    let mut cursor = 0usize;
    while cursor < out.len() {
        let rest_bytes = out.as_bytes();
        let mut found_pos = None;
        for i in cursor..rest_bytes.len() {
            if out.is_char_boundary(i) && rest_bytes.get(i..i + 7).is_some_and(|word| word.eq_ignore_ascii_case(b"bearer ")) {
                found_pos = Some(i);
                break;
            }
        }
        let Some(start) = found_pos else {
            break;
        };
        let token_start = start + 7;
        let rest = &out[token_start..];
        let token_len = rest
            .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ',' | '}' | ']' | ')' | ';'))
            .unwrap_or(rest.len());
        if token_len >= 8 {
            let replacement = "Bearer [REDACTED]";
            out.replace_range(start..token_start + token_len, replacement);
            cursor = start + replacement.len();
        } else {
            cursor = token_start + token_len;
        }
    }

    for (prefix, require_word_boundary) in [
        ("sk-ant-", true),
        ("sk-proj-", true),
        ("sk-", true),
        ("AIza", true),
        ("gsk_", true),
        ("xai-", true),
        ("hf_", true),
        ("pplx-", true),
        ("mns_", true),
        ("jvs_", true),
        ("eyJ", true),
    ] {
        let mut c = 0usize;
        while let Some(rel) = out[c..].find(prefix) {
            let start = c + rel;
            if require_word_boundary && start > 0 {
                let prev = out.as_bytes()[start - 1];
                if prev.is_ascii_alphanumeric() || prev == b'_' || prev == b'-' {
                    c = start + prefix.len();
                    continue;
                }
            }
            let rest = &out[start..];
            let token_len = rest
                .find(|ch: char| ch.is_whitespace() || matches!(ch, '"' | '\'' | ',' | '}' | ']' | ')' | ';'))
                .unwrap_or(rest.len());
            if token_len >= prefix.len() + 8 {
                let replacement = "[REDACTED_KEY]";
                out.replace_range(start..start + token_len, replacement);
                c = start + replacement.len();
            } else {
                c = start + token_len.max(prefix.len());
            }
        }
    }
    out
}

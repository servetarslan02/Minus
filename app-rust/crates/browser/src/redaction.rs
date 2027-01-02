//! Metindeki anahtar, telefon ve kimlik bilgilerini siler.

use super::*;

pub(super) fn is_secret_core(core: &str) -> bool {
    let lower = core.to_ascii_lowercase();
    let is_aws_key = (core.starts_with("AKIA") || core.starts_with("ASIA"))
        && core.len() == 20
        && core.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit());
    if is_aws_key
        || lower.starts_with("sk-")
        || lower.starts_with("sk_live_")
        || lower.starts_with("ghp_")
        || lower.starts_with("gho_")
        || lower.starts_with("ghu_")
        || lower.starts_with("ghs_")
        || lower.starts_with("github_pat_")
        || lower.starts_with("hf_")
        || lower.starts_with("aiza")
        || lower.starts_with("xoxb-")
        || lower.starts_with("xoxp-")
        || lower.starts_with("xoxa-")
        || lower.starts_with("xoxr-")
        || lower.starts_with("xoxs-")
        || lower.starts_with("glpat-")
        || lower.starts_with("npm_")
        || lower.starts_with("mns_")
        || lower.starts_with("jvs_")
        || core.starts_with("ya29.")
    {
        return true;
    }
    // JWT (header.payload.signature)
    if core.starts_with("eyJ") && core.len() >= 24 && core.split('.').count() == 3 {
        return true;
    }
    // E-posta
    if core.contains('@') && core.contains('.') && core.len() >= 6 {
        return true;
    }
    // Tek token telefon numarası (+905321234567, 0532-123-45-67, +1-555-123-4567)
    if is_phone_token(core) {
        return true;
    }
    // 11 haneli TC Kimlik Numarası (resmi sağlama algoritması)
    if is_tr_tc_id(core) {
        return true;
    }
    false
}

pub(super) fn is_phone_token(core: &str) -> bool {
    if !core
        .chars()
        .all(|c| c.is_ascii_digit() || matches!(c, '+' | '-' | '(' | ')'))
    {
        return false;
    }
    let digits: Vec<u8> = core
        .bytes()
        .filter(|b| b.is_ascii_digit())
        .collect();
    if core.starts_with('+') {
        (10..=15).contains(&digits.len())
    } else if digits.len() == 11 && digits[0] == b'0' && digits[1] == b'5' {
        true
    } else {
        (10..=12).contains(&digits.len()) && (core.contains('-') || core.contains('('))
    }
}

pub(super) fn is_tr_tc_id(core: &str) -> bool {
    let bytes = core.as_bytes();
    if bytes.len() != 11 || !bytes.iter().all(|b| b.is_ascii_digit()) || bytes[0] == b'0' {
        return false;
    }
    let d: Vec<i32> = bytes.iter().map(|b| (b - b'0') as i32).collect();
    let odd_sum = d[0] + d[2] + d[4] + d[6] + d[8];
    let even_sum = d[1] + d[3] + d[5] + d[7];
    let d10 = ((odd_sum * 7 - even_sum).rem_euclid(10)) % 10;
    let d11 = (d[..10].iter().sum::<i32>()) % 10;
    d[9] == d10 && d[10] == d11
}

pub(super) fn is_sensitive_key_name(key: &str) -> bool {
    let k = key
        .trim()
        .trim_matches(|c: char| matches!(c, '"' | '\'' | '(' | '[' | '{' | ',' | ';'))
        .replace(['İ', 'I'], "i")
        .to_lowercase();
    matches!(
        k.as_str(),
        "password"
            | "passwd"
            | "pwd"
            | "secret"
            | "token"
            | "api_key"
            | "apikey"
            | "access_token"
            | "refresh_token"
            | "auth_token"
            | "private_key"
            | "client_secret"
            | "sifre"
            | "şifre"
            | "şifresi"
            | "parola"
    ) || k.ends_with("_secret")
        || k.ends_with("_token")
        || k.ends_with("_api_key")
        || k.ends_with("_password")
}

pub(super) fn redact_kv_segment(seg: &str) -> (String, bool) {
    let mut changed = false;
    let parts: Vec<String> = seg
        .split('&')
        .map(|pair| {
            if let Some((k, v)) = pair.split_once('=') {
                let v_clean = v.trim_end_matches([')', ']', '}', ',', ';', '"', '\'']);
                let trailing = &v[v_clean.len()..];
                if !v_clean.is_empty()
                    && v_clean != "[REDACTED]"
                    && (is_sensitive_key_name(k) || is_secret_core(v_clean))
                {
                    changed = true;
                    return format!("{k}=[REDACTED]{trailing}");
                }
            }
            pair.to_string()
        })
        .collect();
    (parts.join("&"), changed)
}

pub(super) fn redact_url_query_params(tok: &str) -> Option<String> {
    if !tok.contains('?') && !tok.contains('#') {
        return None;
    }
    let mut changed = false;
    if let Some(q_idx) = tok.find('?') {
        let (prefix, rest) = tok.split_at(q_idx + 1);
        let (query, frag) = match rest.find('#') {
            Some(f) => (&rest[..f], Some(&rest[f + 1..])),
            None => (rest, None),
        };
        let (q_out, q_changed) = redact_kv_segment(query);
        changed |= q_changed;
        let frag_out = match frag {
            Some(f) => {
                let (fo, fc) = redact_kv_segment(f);
                changed |= fc;
                format!("#{fo}")
            }
            None => String::new(),
        };
        if changed {
            return Some(format!("{prefix}{q_out}{frag_out}"));
        }
        return None;
    }
    if let Some(h_idx) = tok.find('#') {
        let (prefix, frag) = tok.split_at(h_idx + 1);
        let (f_out, f_changed) = redact_kv_segment(frag);
        if f_changed {
            return Some(format!("{prefix}{f_out}"));
        }
    }
    None
}

/// JSON yapısını bozmadan hassas anahtar adlarını ve dize yapraklarındaki PII/gizli anahtarları redakte eder.
pub fn redact_json_value(v: &Value) -> Value {
    match v {
        Value::String(s) => Value::String(redact_sensitive_text(s)),
        Value::Array(arr) => Value::Array(arr.iter().map(redact_json_value).collect()),
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(k, val)| {
                    if is_sensitive_key_name(k) && val.is_string() {
                        (k.clone(), Value::String("[REDACTED]".to_string()))
                    } else {
                        (k.clone(), redact_json_value(val))
                    }
                })
                .collect(),
        ),
        other => other.clone(),
    }
}

/// PII (e-posta, telefon, TC kimlik) ve gizli anahtar (API key / Bearer / JWT / key=val / URL query) redaksiyonu.
/// Markdown satır sonlarını (`\n`) korur.
pub fn redact_sensitive_text(text: &str) -> String {
    fn trim_punct(s: &str) -> &str {
        s.trim_matches(|c: char| {
            matches!(
                c,
                '(' | ')' | '[' | ']' | '{' | '}' | ',' | '.' | ';' | ':' | '"' | '\'' | '<' | '>'
            )
        })
    }
    text.split('\n')
        .map(|line| {
            let normalized = line.replace('\t', " ");
            let raw_tokens: Vec<&str> = normalized.split(' ').collect();
            let mut out: Vec<String> = Vec::with_capacity(raw_tokens.len());
            let mut i = 0usize;
            let mut redact_next = false;
            while i < raw_tokens.len() {
                let tok = raw_tokens[i];
                let core = trim_punct(tok);
                if redact_next {
                    redact_next = false;
                    if !core.is_empty() && core != "[REDACTED]" {
                        out.push("[REDACTED]".to_string());
                        i += 1;
                        continue;
                    }
                }
                if core.eq_ignore_ascii_case("bearer") {
                    redact_next = true;
                    out.push(tok.to_string());
                    i += 1;
                    continue;
                }
                let matched_span = phone_span(&raw_tokens, i, tok, core, trim_punct);
            if matched_span > 0 {
                out.push("[REDACTED]".to_string());
                i += matched_span;
                continue;
            }
            if let Some(redacted_url) = redact_url_query_params(tok) {
                    out.push(redacted_url);
                    i += 1;
                    continue;
                }
                if is_secret_core(core) {
                    out.push("[REDACTED]".to_string());
                    i += 1;
                    continue;
                }
                if let Some((lhs, rhs)) = tok.split_once('=') {
                    let rhs_core = trim_punct(rhs);
                    if is_secret_core(rhs_core)
                        || (is_sensitive_key_name(lhs) && rhs_core.len() >= 4 && rhs_core != "[REDACTED]")
                    {
                        out.push(format!("{lhs}=[REDACTED]"));
                        i += 1;
                        continue;
                    }
                }
                if let Some((lhs, rhs)) = tok.split_once(':') {
                    let rhs_core = trim_punct(rhs);
                    if is_sensitive_key_name(lhs) {
                        if rhs_core.is_empty() {
                            redact_next = true;
                            out.push(tok.to_string());
                            i += 1;
                            continue;
                        } else if rhs_core.len() >= 4 && rhs_core != "[REDACTED]" {
                            out.push(format!("{lhs}:[REDACTED]"));
                            i += 1;
                            continue;
                        }
                    }
                }
                out.push(tok.to_string());
                i += 1;
            }
            out.join(" ")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Boşluklarla yazılmış telefon numarasının kapladığı sözcük sayısı; değilse 0.
fn phone_span(raw_tokens: &[&str], i: usize, tok: &str, core: &str, trim_punct: impl Fn(&str) -> &str) -> usize {
    // Boşluklu telefon kalıpları: "+90 532 123 45 67", "0532 123 45 67", "0532 123 4567", "(555) 123 4567"
        let looks_phone_start = core == "+90"
            || (core.starts_with('+') && core.len() >= 2 && core.len() <= 4 && core[1..].bytes().all(|b| b.is_ascii_digit()))
            || (core.len() == 4 && core.starts_with("05") && core.bytes().all(|b| b.is_ascii_digit()))
            || (tok.starts_with('(') && core.len() == 3 && core.bytes().all(|b| b.is_ascii_digit()));

    if !(looks_phone_start && i + 2 < raw_tokens.len()) {
        return 0;
    }
    for span in [5usize, 4, 3] {
        if i + span <= raw_tokens.len() {
            let words: Vec<&str> = raw_tokens[i..i + span].iter().map(|t| trim_punct(t)).collect();
            if is_phone_token(&words.join("")) || is_phone_token(&words.join("-")) {
                return span;
            }
        }
    }
    0
}

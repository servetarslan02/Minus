//! Buluta giden metinden anahtarları siler.


pub(super) fn is_secret_token(core: &str) -> bool {
    let low = core.to_ascii_lowercase();
    let is_aws_key = (core.starts_with("AKIA") || core.starts_with("ASIA"))
        && core.len() == 20
        && core.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit());
    let is_email_pii = core.contains('@')
        && !core.starts_with('@')
        && core
            .split_once('@')
            .is_some_and(|(u, d)| !u.is_empty() && d.contains('.') && !d.starts_with('.'));
    let is_db_uri = low.starts_with("postgres://")
        || low.starts_with("postgresql://")
        || low.starts_with("mysql://")
        || low.starts_with("mongodb://")
        || low.starts_with("mongodb+srv://")
        || low.starts_with("redis://")
        || low.starts_with("amqp://");
    is_aws_key
        || is_email_pii
        || is_db_uri
        || low.starts_with("sk-")
        || low.starts_with("sk_live_")
        || low.starts_with("ghp_")
        || low.starts_with("gho_")
        || low.starts_with("github_pat_")
        || low.starts_with("hf_")
        || low.starts_with("aiza")
        || low.starts_with("xoxb-")
        || low.starts_with("xoxp-")
        || low.starts_with("xoxs-")
        || low.starts_with("npm_")
        || core.starts_with("ya29.")
        || low.starts_with("glpat-")
        || low.starts_with("mns_")
        || low.starts_with("jvs_")
        || low.starts_with("gsk_")
        || low.starts_with("xai-")
        || low.starts_with("pplx-")
        || (core.starts_with("eyJ") && core.len() >= 24 && core.split('.').count() == 3)
}

/// Özel anahtar (PEM) bloklarını siler. Belge parçalara bölünmeden önce de uygulanır; yoksa anahtarın ortası başka parçada kalır.
pub(crate) fn mask_private_keys(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("-----BEGIN ") {
        out.push_str(&rest[..start]);
        let after_begin = &rest[start..];
        let first_line_end = after_begin.find('\n').unwrap_or(after_begin.len());
        let first_line = &after_begin[..first_line_end];
        let is_priv = if let Some(hdr_end) = after_begin[11..].find("-----") {
            after_begin[..11 + hdr_end + 5]
                .to_ascii_uppercase()
                .contains("PRIVATE KEY")
        } else {
            // Kapanmamış (unclosed) PEM başlığı
            first_line.to_ascii_uppercase().contains("PRIVATE KEY")
        };
        if is_priv {
            out.push_str("[REDACTED_KEY]");
            if let Some(end_marker) = after_begin.find("-----END ") {
                let after_end = &after_begin[end_marker + 9..];
                if let Some(end_dashes) = after_end.find("-----") {
                    rest = &after_end[end_dashes + 5..];
                    continue;
                }
            }
            return out;
        }
        out.push_str("-----BEGIN ");
        rest = &rest[start + 11..];
    }
    out.push_str(rest);
    out
}

pub(super) fn redact_db_uris(text: &str) -> String {
    let mut out = text.to_string();
    let mut search = 0usize;
    while let Some(rel) = out[search..].find("://") {
        let auth_start = search + rel + 3;
        let authority_end = out[auth_start..]
            .find(['/', '?', '#', ' ', '\t', '\r', '\n', '"', '\''])
            .map(|r| auth_start + r)
            .unwrap_or(out.len());
        if let Some(at_rel) = out[auth_start..authority_end].rfind('@') {
            let at_pos = auth_start + at_rel;
            if out[auth_start..at_pos].contains(':') {
                out.replace_range(auth_start..at_pos, "[REDACTED_CREDS]");
                search = auth_start + "[REDACTED_CREDS]".len() + 1;
                continue;
            }
        }
        search = auth_start;
    }
    out
}

pub fn redact_for_cloud_embedding(text: &str) -> String {
    let no_pem = mask_private_keys(text);
    let no_db = redact_db_uris(&no_pem);
    let mut out = String::with_capacity(no_db.len());
    let mut tok_start: Option<usize> = None;
    let is_delim = |c: char| {
        c.is_whitespace()
            || matches!(
                c,
                '=' | ':' | '?' | '&' | '"' | '\'' | ',' | ';' | '(' | ')' | '[' | ']' | '{' | '}' | '<' | '>' | '`' | '|' | '*' | '\\'
            )
    };
    for (idx, ch) in no_db.char_indices() {
        if is_delim(ch) {
            if let Some(start) = tok_start.take() {
                let tok = &no_db[start..idx];
                if is_secret_token(tok) {
                    out.push_str("[REDACTED]");
                } else {
                    out.push_str(tok);
                }
            }
            out.push(ch);
        } else if tok_start.is_none() {
            tok_start = Some(idx);
        }
    }
    if let Some(start) = tok_start {
        let tok = &no_db[start..];
        if is_secret_token(tok) {
            out.push_str("[REDACTED]");
        } else {
            out.push_str(tok);
        }
    }
    out
}

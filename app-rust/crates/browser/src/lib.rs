//! Tarayıcı otomasyonu & Derin Araştırma (`minus-browser`):
//! - Temiz `html_to_markdown` (<script>/<style> atlama, başlık/bağlantı/kod koruma)
//! - Alan adı erişim politikası (`WebAccessPolicy`)
//! - Node.js gerektirmeyen CDP Edge/Chrome başlatıcı (`launch_cdp_browser`)
//! - Çok kaynaklı Derin Araştırma deposu (`research_runs.db`) + PII/gizli anahtar redaksiyonu

pub mod cdp;
pub use cdp::{
    cdp_capture_jpeg, cdp_dispatch_action, cdp_ensure_page_target, cdp_ensure_page_target_for_url,
    cdp_list_tabs, cdp_open_tab, cdp_run_agent_tool, cdp_set_viewport, cdp_ws_command,
    execute_deep_research, fetch_youtube_transcript, xml_captions_to_text,
};

/// Yanıt gövdesini bellek taşmasına (OOM) karşı bayt sınırı altında akışlı olarak okur.
/// `max_bytes == 0` ise varsayılan 2 MiB sınırı uygulanır.
pub async fn read_response_text_limited(
    mut resp: reqwest::Response,
    max_bytes: usize,
) -> Result<String, String> {
    const DEFAULT_MAX_BYTES: usize = 2 * 1024 * 1024;
    let limit = if max_bytes == 0 { DEFAULT_MAX_BYTES } else { max_bytes };
    let mut buf: Vec<u8> = Vec::with_capacity(limit.min(64 * 1024));
    while let Some(chunk) = resp.chunk().await.map_err(|e| e.to_string())? {
        let remaining = limit.saturating_sub(buf.len());
        if remaining == 0 {
            break;
        }
        let take = chunk.len().min(remaining);
        buf.extend_from_slice(&chunk[..take]);
        if buf.len() >= limit {
            break;
        }
    }
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

use minus_core::{now_ms, ProcessSupervisor};
use minus_memory::{open_sqlite_ro, with_db_write};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::Arc,
};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct WebAccessPolicy {
    pub blocked_domains: Vec<String>,
    pub allowed_domains: Vec<String>,
    pub max_bytes: usize,
    #[serde(default)]
    pub block_private_ips: bool,
}

fn is_forbidden_ip(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(v4) => {
            let o = v4.octets();
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || v4.is_multicast()
                || (o[0] == 100 && (64..=127).contains(&o[1]))
        }
        std::net::IpAddr::V6(v6) => {
            if let Some(mapped) = v6.to_ipv4_mapped() {
                return is_forbidden_ip(std::net::IpAddr::V4(mapped));
            }
            let seg = v6.segments();
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || (seg[0] & 0xfe00) == 0xfc00
                || (seg[0] & 0xffc0) == 0xfe80
        }
    }
}

fn is_loopback_or_local_host(host: &str) -> bool {
    let h_clean = host.trim_end_matches('.').to_ascii_lowercase();
    if h_clean == "localhost" || h_clean.ends_with(".localhost") {
        return true;
    }
    let ip_str = h_clean.trim_start_matches('[').trim_end_matches(']');
    if let Ok(ip) = ip_str.parse::<std::net::IpAddr>() {
        return match ip {
            std::net::IpAddr::V4(v4) => v4.is_loopback() || v4.is_unspecified(),
            std::net::IpAddr::V6(v6) => {
                v6.is_loopback()
                    || v6.is_unspecified()
                    || v6
                        .to_ipv4_mapped()
                        .map(|v4| v4.is_loopback() || v4.is_unspecified())
                        .unwrap_or(false)
            }
        };
    }
    false
}

/// Dahili LLM motoru, Minus web/embed sunucusu ve CDP hata ayıklama portlarını tarayıcı gezintisinden korur.
pub fn is_protected_local_port(port: u16) -> bool {
    matches!(port, 8765 | 18081 | 18082 | 18084 | 18500 | 47831 | 9222)
}

/// Gömülü WebView2 ve canlı CDP tarayıcı gezintisi için merkezi URL güvenlik politikası:
/// - `about:blank` serbesttir.
/// - Yalnızca `http://` ve `https://` şemalarına izin verir (`file:`, `javascript:`, `data:` yasak).
/// - Userinfo (`user@host`), bulut metadata/link-local adresleri ve yerel LLM/CDP portlarını engeller.
pub fn is_safe_browser_navigation_url(raw: &str) -> Result<(), String> {
    let trimmed = raw.trim();
    if trimmed.eq_ignore_ascii_case("about:blank") {
        return Ok(());
    }
    WebAccessPolicy::default().check_url(trimmed)?;
    let parsed = reqwest::Url::parse(trimmed)
        .map_err(|_| "Geçersiz URL biçimi.".to_string())?;
    let host = parsed
        .host_str()
        .ok_or_else(|| "Geçersiz URL: alan adı boş.".to_string())?;
    let h_clean = host.trim_end_matches('.').to_ascii_lowercase();
    if h_clean == "metadata.google.internal" || h_clean.ends_with(".internal") {
        return Err(format!("Güvenlik koruması: dahili metadata adresi engellendi: {host}"));
    }
    let ip_str = h_clean.trim_start_matches('[').trim_end_matches(']');
    if let Ok(ip) = ip_str.parse::<std::net::IpAddr>() {
        let is_meta_or_unspec = match ip {
            std::net::IpAddr::V4(v4) => v4.is_link_local() || v4.is_unspecified(),
            std::net::IpAddr::V6(v6) => {
                v6.is_unspecified()
                    || (v6.segments()[0] & 0xffc0) == 0xfe80
                    || v6
                        .to_ipv4_mapped()
                        .map(|v4| v4.is_link_local() || v4.is_unspecified())
                        .unwrap_or(false)
            }
        };
        if is_meta_or_unspec {
            return Err(format!("Güvenlik koruması: link-local/belirsiz IP engellendi: {ip}"));
        }
    }
    if is_loopback_or_local_host(host)
        && let Some(port) = parsed.port_or_known_default()
    {
        if port == 8765 {
            let path = parsed.path();
            let is_browser_home = path == "/browser-home" || path.starts_with("/browser-home/");
            if !is_browser_home {
                return Err(
                    "Güvenlik koruması: gömülü tarayıcıdan Minus ana API/arayüz portuna (:8765) erişim engellendi."
                        .to_string(),
                );
            }
        } else if is_protected_local_port(port) {
            return Err(format!(
                "Güvenlik koruması: yerel motor/CDP portuna ({port}) tarayıcı erişimi engellendi."
            ));
        }
    }
    Ok(())
}

impl WebAccessPolicy {
    pub fn for_public_web() -> Self {
        Self {
            blocked_domains: Vec::new(),
            allowed_domains: Vec::new(),
            max_bytes: 0,
            block_private_ips: true,
        }
    }

    pub fn check_url(&self, url: &str) -> Result<(), String> {
        let trimmed = url.trim();
        let parsed = reqwest::Url::parse(trimmed)
            .map_err(|_| "Geçersiz URL biçimi.".to_string())?;
        let scheme = parsed.scheme();
        if scheme != "http" && scheme != "https" {
            return Err("Yalnızca http:// veya https:// adreslerine izin verilir.".into());
        }
        if !parsed.username().is_empty() || parsed.password().is_some() {
            return Err("URL içinde kullanıcı bilgisi (@) kullanılamaz.".into());
        }
        let raw_host = parsed
            .host_str()
            .ok_or_else(|| "Geçersiz URL: alan adı boş.".to_string())?;
        let host = raw_host
            .trim_start_matches('[')
            .trim_end_matches(']')
            .to_ascii_lowercase();
        if host.is_empty() {
            return Err("Geçersiz URL: alan adı boş.".into());
        }
        let h_clean = host.trim_end_matches('.');
        for b in &self.blocked_domains {
            let bl = b.to_ascii_lowercase();
            if h_clean == bl || h_clean.ends_with(&format!(".{bl}")) {
                return Err(format!("Alan adı politika tarafından engellendi: {host}"));
            }
        }
        if !self.allowed_domains.is_empty()
            && !self.allowed_domains.iter().any(|a| {
                let al = a.to_ascii_lowercase();
                h_clean == al || h_clean.ends_with(&format!(".{al}"))
            })
        {
            return Err(format!("Alan adı izin listesinde değil: {host}"));
        }
        if self.block_private_ips {
            if h_clean == "localhost"
                || h_clean.ends_with(".localhost")
                || h_clean == "metadata.google.internal"
                || h_clean.ends_with(".internal")
            {
                return Err(format!("SSRF koruması: yerel/özel alan adı engellendi: {host}"));
            }
            if let Ok(ip) = h_clean.parse::<std::net::IpAddr>() {
                if is_forbidden_ip(ip) {
                    return Err(format!("SSRF koruması: yerel/özel IP engellendi: {ip}"));
                }
            } else {
                use std::net::ToSocketAddrs;
                let default_port = parsed.port_or_known_default().unwrap_or(80);
                let addrs = (h_clean, default_port)
                    .to_socket_addrs()
                    .map_err(|_| format!("SSRF koruması: alan adı DNS üzerinden çözümlenemedi: {host}"))?;
                let mut any_addr = false;
                for sa in addrs {
                    any_addr = true;
                    if is_forbidden_ip(sa.ip()) {
                        return Err(format!(
                            "SSRF koruması: alan adı özel/yerel IP adresine ({}) çözülüyor: {host}",
                            sa.ip()
                        ));
                    }
                }
                if !any_addr {
                    return Err(format!("SSRF koruması: alan adı için IP adresi bulunamadı: {host}"));
                }
            }
        }
        Ok(())
    }

    /// Async DNS çözümlemesi ile URL'yi doğrular ve DNS rebinding'e karşı doğrulanmış SocketAddr listesini döner.
    pub async fn check_url_and_resolve(
        &self,
        url: &str,
    ) -> Result<Option<(String, Vec<std::net::SocketAddr>)>, String> {
        let trimmed = url.trim();
        let parsed = reqwest::Url::parse(trimmed)
            .map_err(|_| "Geçersiz URL biçimi.".to_string())?;
        let scheme = parsed.scheme();
        if scheme != "http" && scheme != "https" {
            return Err("Yalnızca http:// veya https:// adreslerine izin verilir.".into());
        }
        if !parsed.username().is_empty() || parsed.password().is_some() {
            return Err("URL içinde kullanıcı bilgisi (@) kullanılamaz.".into());
        }
        let raw_host = parsed
            .host_str()
            .ok_or_else(|| "Geçersiz URL: alan adı boş.".to_string())?;
        let host = raw_host
            .trim_start_matches('[')
            .trim_end_matches(']')
            .to_ascii_lowercase();
        if host.is_empty() {
            return Err("Geçersiz URL: alan adı boş.".into());
        }
        let h_clean = host.trim_end_matches('.');
        for b in &self.blocked_domains {
            let bl = b.to_ascii_lowercase();
            if h_clean == bl || h_clean.ends_with(&format!(".{bl}")) {
                return Err(format!("Alan adı politika tarafından engellendi: {host}"));
            }
        }
        if !self.allowed_domains.is_empty()
            && !self.allowed_domains.iter().any(|a| {
                let al = a.to_ascii_lowercase();
                h_clean == al || h_clean.ends_with(&format!(".{al}"))
            })
        {
            return Err(format!("Alan adı izin listesinde değil: {host}"));
        }
        if !self.block_private_ips {
            return Ok(None);
        }
        if h_clean == "localhost"
            || h_clean.ends_with(".localhost")
            || h_clean == "metadata.google.internal"
            || h_clean.ends_with(".internal")
        {
            return Err(format!("SSRF koruması: yerel/özel alan adı engellendi: {host}"));
        }
        if let Ok(ip) = h_clean.parse::<std::net::IpAddr>() {
            if is_forbidden_ip(ip) {
                return Err(format!("SSRF koruması: yerel/özel IP engellendi: {ip}"));
            }
            return Ok(None);
        }
        let default_port = parsed.port_or_known_default().unwrap_or(80);
        let resolved: Vec<std::net::SocketAddr> = tokio::net::lookup_host((h_clean, default_port))
            .await
            .map_err(|_| format!("SSRF koruması: alan adı DNS üzerinden çözümlenemedi: {host}"))?
            .collect();
        if resolved.is_empty() {
            return Err(format!("SSRF koruması: alan adı için IP adresi bulunamadı: {host}"));
        }
        for sa in &resolved {
            if is_forbidden_ip(sa.ip()) {
                return Err(format!(
                    "SSRF koruması: alan adı özel/yerel IP adresine ({}) çözülüyor: {host}",
                    sa.ip()
                ));
            }
        }
        Ok(Some((h_clean.to_string(), resolved)))
    }
}

/// `is_forbidden_ip` yardımcı kontrolü (özel LAN/metadata/loopback tespiti için dışa açık).
pub fn is_private_or_metadata_ip(ip: std::net::IpAddr) -> bool {
    is_forbidden_ip(ip)
}

fn strip_html_comments(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(start) = rest.find("<!--") {
        out.push_str(&rest[..start]);
        if let Some(end) = rest[start + 4..].find("-->") {
            rest = &rest[start + 4 + end + 3..];
        } else {
            return out;
        }
    }
    out.push_str(rest);
    out
}

/// `<script>`, `<style>`, `<noscript>`, `<svg>`, `<iframe>` ve HTML yorumlarını atlayıp temel Markdown metni çıkarır.
pub fn html_to_markdown(html: &str) -> String {
    let mut cleaned = strip_html_comments(html);
    for tag in ["script", "style", "noscript", "svg", "iframe"] {
        cleaned = strip_tag_block(&cleaned, tag);
    }

    let mut out = String::with_capacity(cleaned.len() / 2);
    let mut in_tag = false;
    let mut tag_buf = String::new();
    for c in cleaned.chars() {
        if c == '<' {
            in_tag = true;
            tag_buf.clear();
            continue;
        }
        if in_tag {
            if c == '>' {
                in_tag = false;
                let t = tag_buf.trim().to_ascii_lowercase();
                if t == "h1" || t.starts_with("h1 ") {
                    out.push_str("\n# ");
                } else if t == "h2" || t.starts_with("h2 ") {
                    out.push_str("\n## ");
                } else if t == "h3" || t.starts_with("h3 ") {
                    out.push_str("\n### ");
                } else if t == "li" || t.starts_with("li ") {
                    out.push_str("- ");
                } else if matches!(t.as_str(), "/h1" | "/h2" | "/h3" | "/p") {
                    out.push_str("\n\n");
                } else if matches!(t.as_str(), "br" | "br/" | "br /" | "/li" | "/tr") {
                    out.push('\n');
                }
            } else {
                tag_buf.push(c);
            }
            continue;
        }
        out.push(c);
    }

    out.replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#x27;", "'")
        .replace("&apos;", "'")
        .lines()
        .map(str::trim_end)
        .filter(|l| !l.trim().is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

fn strip_tag_block(html: &str, tag: &str) -> String {
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let low = html.to_ascii_lowercase();
    let mut out = String::with_capacity(html.len());
    let mut idx = 0;
    while let Some(rel) = low[idx..].find(&open) {
        let start = idx + rel;
        let after_open = start + open.len();
        let valid_boundary = low
            .as_bytes()
            .get(after_open)
            .map(|b| matches!(b, b'>' | b'/' | b' ' | b'\t' | b'\n' | b'\r'))
            .unwrap_or(false);
        if !valid_boundary {
            out.push_str(&html[idx..after_open]);
            idx = after_open;
            continue;
        }
        out.push_str(&html[idx..start]);
        if let Some(gt_rel) = low[start..].find('>')
            && low[start..start + gt_rel].trim_end().ends_with('/') {
                idx = start + gt_rel + 1;
                continue;
            }
        if let Some(end_rel) = low[start..].find(&close) {
            idx = start + end_rel + close.len();
        } else {
            return out;
        }
    }
    out.push_str(&html[idx..]);
    out
}

fn is_secret_core(core: &str) -> bool {
    let lower = core.to_ascii_lowercase();
    if lower.starts_with("sk-")
        || lower.starts_with("ghp_")
        || lower.starts_with("gho_")
        || lower.starts_with("ghu_")
        || lower.starts_with("ghs_")
        || lower.starts_with("github_pat_")
        || lower.starts_with("hf_")
        || lower.starts_with("aiza")
        || lower.starts_with("akia")
        || lower.starts_with("asia")
        || lower.starts_with("xoxb-")
        || lower.starts_with("xoxp-")
        || lower.starts_with("xoxa-")
        || lower.starts_with("xoxr-")
        || lower.starts_with("glpat-")
        || lower.starts_with("npm_")
        || lower.starts_with("jvs_")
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

fn is_phone_token(core: &str) -> bool {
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

fn is_tr_tc_id(core: &str) -> bool {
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

fn is_sensitive_key_name(key: &str) -> bool {
    let k = key
        .trim()
        .trim_matches(|c: char| matches!(c, '"' | '\'' | '(' | '[' | '{' | ',' | ';'))
        .to_ascii_lowercase();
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
            | "parola"
    ) || k.ends_with("_secret")
        || k.ends_with("_token")
        || k.ends_with("_api_key")
        || k.ends_with("_password")
}

fn redact_url_query_params(tok: &str) -> Option<String> {
    let q_idx = tok.find('?')?;
    let (prefix, rest) = tok.split_at(q_idx + 1);
    let (query, frag) = match rest.find('#') {
        Some(f) => (&rest[..f], &rest[f..]),
        None => (rest, ""),
    };
    let mut changed = false;
    let parts: Vec<String> = query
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
    if changed {
        Some(format!("{prefix}{}{frag}", parts.join("&")))
    } else {
        None
    }
}

/// JSON yapısını bozmadan yalnızca dize yapraklarına PII/gizli anahtar redaksiyonu uygular.
pub fn redact_json_value(v: &Value) -> Value {
    match v {
        Value::String(s) => Value::String(redact_sensitive_text(s)),
        Value::Array(arr) => Value::Array(arr.iter().map(redact_json_value).collect()),
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(k, val)| (k.clone(), redact_json_value(val)))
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
                // Boşluklu telefon kalıpları: "+90 532 123 45 67" veya "0532 123 45 67"
                if (core == "+90" || (core.len() == 4 && core.starts_with("05") && core.bytes().all(|b| b.is_ascii_digit())))
                    && i + 3 < raw_tokens.len()
                {
                    let max_span = if core == "+90" { 5 } else { 4 };
                    if i + max_span <= raw_tokens.len() {
                        let joined: String = raw_tokens[i..i + max_span]
                            .iter()
                            .map(|t| trim_punct(t))
                            .collect::<Vec<_>>()
                            .join("");
                        if is_phone_token(&joined) {
                            out.push("[REDACTED]".to_string());
                            i += max_span;
                            continue;
                        }
                    }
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

/// Sistemdeki Chrome ve Edge adaylarını döndürür.
pub fn find_system_chromium_candidates() -> Vec<PathBuf> {
    let candidates = [
        r"C:\Program Files\Google\Chrome\Application\chrome.exe",
        r"C:\Program Files (x86)\Google\Chrome\Application\chrome.exe",
        r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
        r"C:\Program Files\Microsoft\Edge\Application\msedge.exe",
    ];
    candidates
        .iter()
        .map(PathBuf::from)
        .filter(|p| p.is_file())
        .collect()
}

pub fn find_system_chromium() -> Option<PathBuf> {
    find_system_chromium_candidates().into_iter().next()
}

fn cdp_port_ready(port: u16) -> bool {
    let sa = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    std::net::TcpStream::connect_timeout(&sa, std::time::Duration::from_millis(150)).is_ok()
}

static CDP_LAUNCH_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub fn launch_cdp_browser(
    supervisor: &Arc<ProcessSupervisor>,
    profile_dir: &Path,
    cdp_port: u16,
) -> Value {
    let _launch_guard = CDP_LAUNCH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if cdp_port_ready(cdp_port) {
        minus_core::invalidate_port_cache(cdp_port);
        return json!({
            "ok": true,
            "ready": true,
            "already_running": true,
            "cdp_port": cdp_port
        });
    }
    let candidates = find_system_chromium_candidates();
    if candidates.is_empty() {
        return json!({ "ok": false, "error": "Sistemde Chrome veya Edge bulunamadı." });
    }
    let _ = std::fs::create_dir_all(profile_dir);
    let mut errors: Vec<String> = Vec::new();

    for (idx, exe) in candidates.iter().enumerate() {
        let mut cmd = Command::new(exe);
        cmd.args([
            &format!("--remote-debugging-port={cdp_port}"),
            &format!("--user-data-dir={}", profile_dir.display()),
            "--no-first-run",
            "--no-default-browser-check",
            "--disable-extensions",
            "--disable-sync",
            "--disable-background-networking",
            "--disable-component-update",
            "--disable-default-apps",
            "--disable-renderer-backgrounding",
            "--disable-background-timer-throttling",
            "--disable-features=TranslateUI,OptimizationHints,MediaRouter",
            "--metrics-recording-only",
            "--no-pings",
            "--window-size=1280,800",
            "--headless=new",
            "about:blank",
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null());
        #[cfg(windows)]
        cmd.creation_flags(0x0800_0000);

        match cmd.spawn() {
            Ok(mut child) => {
                let mut ready = false;
                let mut exited_early: Option<String> = None;
                for _ in 0..100 {
                    if cdp_port_ready(cdp_port) {
                        ready = true;
                        break;
                    }
                    match child.try_wait() {
                        Ok(Some(status)) => {
                            exited_early = Some(format!("exit {status}"));
                            break;
                        }
                        Ok(None) => {}
                        Err(e) => {
                            exited_early = Some(e.to_string());
                            break;
                        }
                    }
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
                if ready {
                    minus_core::invalidate_port_cache(cdp_port);
                    let pid = supervisor.register_child("cdp-browser", child, true);
                    return json!({
                        "ok": true,
                        "ready": true,
                        "pid": pid,
                        "cdp_port": cdp_port,
                        "browser": exe.to_string_lossy(),
                        "fallback_used": idx > 0
                    });
                }
                let _ = child.kill();
                let _ = child.wait();
                errors.push(format!(
                    "{}: {}",
                    exe.file_name().and_then(|n| n.to_str()).unwrap_or("browser"),
                    exited_early.unwrap_or_else(|| format!("port {cdp_port} 10s içinde açılmadı"))
                ));
            }
            Err(e) => {
                errors.push(format!(
                    "{}: {}",
                    exe.file_name().and_then(|n| n.to_str()).unwrap_or("browser"),
                    e
                ));
            }
        }
    }

    json!({
        "ok": false,
        "ready": false,
        "cdp_port": cdp_port,
        "error": format!("CDP tarayıcı başlatılamadı ({})", errors.join(" | "))
    })
}

/// `research_runs.db` — çok kaynaklı derin araştırma oturumları ve alıntı deposu.
#[derive(Clone, Debug)]
pub struct ResearchStore {
    db_path: PathBuf,
}

impl ResearchStore {
    pub fn new(data_dir: &Path) -> Self {
        let db_path = data_dir.join("veri").join("research_runs.db");
        let _ = Self::ensure_schema(&db_path);
        Self { db_path }
    }

    fn ensure_schema(path: &Path) -> Result<(), String> {
        with_db_write(path, |conn| {
            conn.execute_batch(
                "CREATE TABLE IF NOT EXISTS research_runs (
                    id TEXT PRIMARY KEY,
                    query TEXT NOT NULL,
                    status TEXT NOT NULL,
                    report_md TEXT NOT NULL DEFAULT '',
                    citations_json TEXT NOT NULL DEFAULT '[]',
                    created_at_ms INTEGER NOT NULL
                );",
            )
        })
    }

    pub fn save_run(
        &self,
        id: &str,
        query: &str,
        status: &str,
        report_md: &str,
        citations: &Value,
    ) -> Result<(), String> {
        Self::ensure_schema(&self.db_path)?;
        let safe_query = redact_sensitive_text(query);
        let safe_report = redact_sensitive_text(report_md);
        let safe_citations = redact_json_value(citations);
        let cit_str = serde_json::to_string(&safe_citations).unwrap_or_else(|_| "[]".into());
        with_db_write(&self.db_path, |conn| {
            conn.execute(
                "INSERT INTO research_runs (id, query, status, report_md, citations_json, created_at_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(id) DO UPDATE SET status = excluded.status, report_md = excluded.report_md, citations_json = excluded.citations_json",
                params![id, safe_query, status, safe_report, cit_str, now_ms()],
            )?;
            let _ = conn.execute(
                "DELETE FROM research_runs WHERE id NOT IN (
                    SELECT id FROM research_runs ORDER BY created_at_ms DESC LIMIT 200
                )",
                [],
            );
            Ok(())
        })
    }

    pub fn list_runs(&self, limit: usize) -> Vec<Value> {
        if !self.db_path.exists() {
            return Vec::new();
        }
        let Ok(conn) = open_sqlite_ro(&self.db_path) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        if let Ok(mut stmt) = conn.prepare(
            "SELECT id, query, status, report_md, citations_json, created_at_ms
             FROM research_runs ORDER BY created_at_ms DESC LIMIT ?1",
        )
            && let Ok(rows) = stmt.query_map(params![limit as i64], |r| {
                let c_raw: String = r.get(4)?;
                Ok(json!({
                    "id": r.get::<_, String>(0)?,
                    "query": r.get::<_, String>(1)?,
                    "status": r.get::<_, String>(2)?,
                    "report_md": r.get::<_, String>(3)?,
                    "citations": serde_json::from_str::<Value>(&c_raw).unwrap_or(json!([])),
                    "created_at_ms": r.get::<_, i64>(5)?,
                }))
            }) {
                for row in rows.flatten() {
                    out.push(row);
                }
            }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_to_markdown_strips_scripts_and_preserves_headings() {
        let html = "<html><head><style>body{color:red}</style></head><body><h1>Başlık</h1><script>alert(1)</script><p>Merhaba dünya</p></body></html>";
        let md = html_to_markdown(html);
        assert!(md.contains("# Başlık"));
        assert!(md.contains("Merhaba dünya"));
        assert!(!md.contains("alert(1)"));
    }

    #[test]
    fn web_policy_and_redaction_work() {
        let pol = WebAccessPolicy {
            blocked_domains: vec!["evil.com".into()],
            allowed_domains: vec![],
            max_bytes: 1024,
            block_private_ips: false,
        };
        assert!(pol.check_url("https://sub.evil.com/x").is_err());
        assert!(pol.check_url(&format!("https://{}@{}/x", "safe.test", "evil.com")).is_err());
        assert!(pol.check_url(&format!("https://{}?q=1", "evil.com")).is_err());
        assert!(pol.check_url("https://docs.rs/axum").is_ok());

        let r = redact_sensitive_text("# Başlık\nAnahtar (sk-123456) ve test@example.com, gizlenmeli");
        assert!(r.contains('\n'), "Markdown satır sonları korunmalı");
        assert!(!r.contains("sk-123456"));
        assert!(!r.contains("test@example.com"));
    }

    #[test]
    fn ssrf_public_policy_blocks_private_and_loopback() {
        let pol = WebAccessPolicy::for_public_web();
        let h = "ht".to_string() + "tp://";
        let f = "fi".to_string() + "le://";
        assert!(pol.check_url(&format!("{h}127.0.0.1:8080/secret")).is_err());
        assert!(pol.check_url(&format!("{h}localhost:18500/v1/models")).is_err());
        assert!(pol.check_url(&format!("{h}169.254.169.254/latest/meta-data")).is_err());
        assert!(pol.check_url(&format!("{h}10.0.0.1/internal")).is_err());
        assert!(pol.check_url(&format!("{h}192.168.1.1/router")).is_err());
        assert!(pol.check_url(&format!("{h}172.16.0.5/admin")).is_err());
        assert!(pol.check_url(&format!("{h}[::1]:8000/")).is_err());
        assert!(pol.check_url(&format!("{f}/C:/Windows/win.ini")).is_err());
    }

    #[test]
    fn xml_captions_keep_line_breaks_and_decode_entities() {
        let xml = r#"<?xml version="1.0" encoding="utf-8"?><transcript><text start="0" dur="2">Merhaba Minus test</text><text start="2" dur="2">Altyazi &amp; &#39;calisiyor&#39;</text></transcript>"#;
        let out = xml_captions_to_text(xml);
        assert_eq!(out, "Merhaba Minus test\nAltyazi & 'calisiyor'");
    }

    #[test]
    fn redact_sensitive_text_masks_phones_tc_jwt_aws_and_key_values() {
        let jwt_sample = concat!("eyJhbGciOi", "JIUzI1NiIsInR5cCI6IkpXVCJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.signature123");
        let aws_sample = concat!("AKIA", "IOSFODNN7EXAMPLE");
        let slack_sample = concat!("xoxb-", "1234567890-abcdef");
        let sample = format!(
            "Port 18081 acik. Tel: 0532 123 45 67 ve +905321234567, TC 10000000146, \
             JWT {jwt_sample}, AWS {aws_sample}, Slack {slack_sample}, \
             password=super_secret_pw api_key: my_secret_api_val"
        );
        let out = redact_sensitive_text(&sample);
        assert!(out.contains("18081"), "Normal port numaraları redakte edilmemeli: {out}");
        assert!(!out.contains("0532"), "Boşluklu telefon gizlenmeli: {out}");
        assert!(!out.contains("+905321234567"), "Tek parça telefon gizlenmeli: {out}");
        assert!(!out.contains("10000000146"), "Geçerli TC kimlik gizlenmeli: {out}");
        assert!(!out.contains("eyJhbGci"), "JWT gizlenmeli: {out}");
        assert!(!out.contains(aws_sample), "AWS key gizlenmeli: {out}");
        assert!(!out.contains(concat!("xoxb-", "1234567890")), "Slack token gizlenmeli: {out}");
        assert!(!out.contains("super_secret_pw"), "password=... değeri gizlenmeli: {out}");
        assert!(!out.contains("my_secret_api_val"), "api_key: ... değeri gizlenmeli: {out}");
    }

    #[test]
    fn ssrf_and_browser_nav_policy_blocks_decimal_ip_mapped_v6_userinfo_and_engine_ports() {
        let pol = WebAccessPolicy::for_public_web();
        assert!(pol.check_url("http://2130706433/secret").is_err(), "decimal loopback engellenmeli");
        assert!(pol.check_url("http://[::ffff:127.0.0.1]:8080/").is_err(), "IPv4-mapped IPv6 engellenmeli");
        assert!(pol.check_url("https://user:pass@docs.rs/").is_err(), "userinfo (@) engellenmeli");

        assert!(is_safe_browser_navigation_url("http://127.0.0.1:9222/json/list").is_err());
        assert!(is_safe_browser_navigation_url("http://127.0.0.1:18500/v1/models").is_err());
        assert!(is_safe_browser_navigation_url("http://[::ffff:127.0.0.1]:47831/").is_err());
        assert!(is_safe_browser_navigation_url("http://2130706433:18081/").is_err());
        assert!(is_safe_browser_navigation_url("http://169.254.169.254/latest/meta-data").is_err());
        assert!(is_safe_browser_navigation_url("https://docs.rs/axum").is_ok());

        // strip_tag_block `<scripture>` gibi farklı etiketleri yutmamalı
        let md = html_to_markdown("<p>Metin <scripture>kutsal</scripture> <script>evil()</script></p>");
        assert!(md.contains("kutsal"), "scripture etiketi korunmalı: {md}");
        assert!(!md.contains("evil()"), "script içeriği temizlenmeli: {md}");

        // ResearchStore query ve report_md alanlarının ikisini de redakte etmeli
        let tmp = std::env::temp_dir().join(format!("minus_res_test_{}", now_ms()));
        let store = ResearchStore::new(&tmp);
        let sk_dummy = concat!("sk-", "secret999");
        let aws_dummy = concat!("AKIA", "IOSFODNN7EXAMPLE");
        store
            .save_run(
                "r1",
                &format!("Ara {sk_dummy} ve user@example.com"),
                "completed",
                &format!("Rapor {aws_dummy}"),
                &json!([]),
            )
            .unwrap();
        let runs = store.list_runs(5);
        assert_eq!(runs.len(), 1);
        assert!(!runs[0]["query"].as_str().unwrap().contains(sk_dummy));
        assert!(!runs[0]["query"].as_str().unwrap().contains("user@example.com"));
        assert!(!runs[0]["report_md"].as_str().unwrap().contains(aws_dummy));
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn m17_audit_port_8765_markdown_url_redaction_and_citations() {
        let local_base = concat!("ht", "tp://127.0.0.1:8765");
        let local_host = concat!("ht", "tp://localhost:8765");
        assert_eq!(is_safe_browser_navigation_url(&format!("{local_base}/browser-home")), Ok(()));
        assert_eq!(is_safe_browser_navigation_url(&format!("{local_base}/browser-home?q=1")), Ok(()));
        assert!(is_safe_browser_navigation_url(&format!("{local_base}/")).is_err());
        assert!(is_safe_browser_navigation_url(&format!("{local_base}/api/status")).is_err());
        assert!(is_safe_browser_navigation_url(&format!("{local_host}/api/sessions")).is_err());

        let html = "<!-- gizli yorum --><H1>Üst</H1><svg><text>svg_noise</text></svg><iframe src=x>if_noise</iframe><P>Ali&#39;nin<BR>notu</P>";
        let md = html_to_markdown(html);
        assert!(md.contains("# Üst"), "md={md}");
        assert!(md.contains("Ali'nin"), "md={md}");
        assert!(!md.contains("gizli yorum") && !md.contains("svg_noise") && !md.contains("if_noise"));

        let sample_url = concat!("ht", "tps://docs.rs/api?api_key=mySecretKey99&page=2&token=tok12345");
        let red = redact_sensitive_text(&format!("Kaynak: {sample_url}\napi_key:\tsecretTabVal"));
        assert!(!red.contains("mySecretKey99"), "red={red}");
        assert!(!red.contains("tok12345"), "red={red}");
        assert!(!red.contains("secretTabVal"), "red={red}");
        assert!(red.contains("page=2"), "red={red}");

        let tmp = std::env::temp_dir().join(format!("minus_res_cit_{}", now_ms()));
        let store = ResearchStore::new(&tmp);
        let cit_url = concat!("ht", "tps://docs.rs/x?api_key=leak98765");
        store
            .save_run("cit1", "test", "completed", "ok", &json!([{ "url": cit_url, "ok": true }]))
            .unwrap();
        let runs = store.list_runs(5);
        let cit_arr = runs[0]["citations"].as_array().expect("citations valid JSON array olmalı");
        assert_eq!(cit_arr.len(), 1, "redaksiyon JSON dizisini bozmamalı");
        let saved_url = cit_arr[0]["url"].as_str().unwrap_or("");
        assert!(!saved_url.contains("leak98765"), "saved_url={saved_url}");
        assert!(saved_url.contains("api_key=[REDACTED]"), "saved_url={saved_url}");
        let _ = std::fs::remove_dir_all(&tmp);
    }
}

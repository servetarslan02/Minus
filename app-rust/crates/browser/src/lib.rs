//! Tarayıcı otomasyonu (`minus-browser`):
//! - YouTube altyazısı
//! - Alan adı erişim politikası (`WebAccessPolicy`)
//! - Node.js gerektirmeyen CDP Edge/Chrome başlatıcı (`launch_cdp_browser`)
//! - Kişisel bilgi ve gizli anahtar gizleme

pub mod cdp;
pub use cdp::{
    cdp_ensure_page_target_for_url, cdp_run_agent_tool, cdp_ws_command, fetch_youtube_transcript, youtube_video_id,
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

use minus_core::ProcessSupervisor;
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
                || (o[0] == 192 && o[1] == 0 && o[2] == 0)
                || (o[0] == 198 && (o[1] == 18 || o[1] == 19))
        }
        std::net::IpAddr::V6(v6) => {
            if let Some(mapped) = v6.to_ipv4_mapped() {
                return is_forbidden_ip(std::net::IpAddr::V4(mapped));
            }
            let seg = v6.segments();
            let is_nat64 = seg[0] == 0x0064 && seg[1] == 0xff9b;
            let is_6to4 = seg[0] == 0x2002;
            let is_teredo = seg[0] == 0x2001 && seg[1] == 0x0000;
            let is_v4_compat =
                seg[0] == 0 && seg[1] == 0 && seg[2] == 0 && seg[3] == 0 && seg[4] == 0 && seg[5] == 0;
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || (seg[0] & 0xfe00) == 0xfc00
                || (seg[0] & 0xffc0) == 0xfe80
                || is_nat64
                || is_6to4
                || is_teredo
                || is_v4_compat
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
    if host.contains('%') {
        return Err(format!("Güvenlik koruması: alan adında percent-encoding yasaktır: {host}"));
    }
    let h_clean = host.trim_end_matches('.').to_ascii_lowercase();
    if h_clean == "metadata.google.internal" || h_clean.ends_with(".internal") {
        return Err(format!("Güvenlik koruması: dahili metadata adresi engellendi: {host}"));
    }
    let ip_str = h_clean.trim_start_matches('[').trim_end_matches(']');
    if let Ok(ip) = ip_str.parse::<std::net::IpAddr>() {
        if is_forbidden_ip(ip) && !is_loopback_or_local_host(host) {
            return Err(format!("Güvenlik koruması: özel/CGNAT/ULA/metadata IP engellendi: {ip}"));
        }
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
        let web_port = minus_core::web_port();
        if port == 8765 || port == web_port {
            let path = parsed.path();
            let low_path = path.to_ascii_lowercase();
            let has_dot_trick = low_path.contains("..") || low_path.contains("%2e");
            let is_browser_home =
                !has_dot_trick && (path == "/browser-home" || path.starts_with("/browser-home/"));
            if !is_browser_home {
                return Err(
                    "Güvenlik koruması: gömülü tarayıcıdan Minus ana API/arayüz portuna erişim engellendi."
                        .to_string(),
                );
            }
        } else if minus_core::is_minus_port(port) {
            return Err(format!(
                "Güvenlik koruması: yerel motor/CDP portuna ({port}) tarayıcı erişimi engellendi."
            ));
        }
    }
    Ok(())
}

/// Async DNS çözümlemeli tarayıcı gezinme doğrulaması (public web için özel IP'leri engeller).
pub async fn is_safe_browser_navigation_url_async(raw: &str) -> Result<(), String> {
    is_safe_browser_navigation_url(raw)?;
    let trimmed = raw.trim();
    if trimmed.eq_ignore_ascii_case("about:blank") {
        return Ok(());
    }
    let parsed = reqwest::Url::parse(trimmed).map_err(|_| "Geçersiz URL biçimi.".to_string())?;
    let host = parsed.host_str().unwrap_or("");
    if is_loopback_or_local_host(host) {
        return Ok(());
    }
    WebAccessPolicy::for_public_web().check_url_and_resolve(trimmed).await?;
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

/// Varlıkları tek geçişte çözer: `&amp;lt;` ekranda `&lt;` görünür, `<` değil.
fn decode_html_entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('&') {
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        let end = rest.bytes().take(12).position(|b| b == b';');
        let decoded = end.and_then(|end| {
            let name = &rest[1..end];
            match name {
                "nbsp" => Some(' '),
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                _ => {
                    let code = name.strip_prefix('#')?;
                    let code = match code.strip_prefix(['x', 'X']) {
                        Some(hex) => u32::from_str_radix(hex, 16),
                        None => code.parse(),
                    };
                    let c = code.ok().and_then(char::from_u32)?;
                    Some(if c == '\u{a0}' { ' ' } else { c }).filter(|c| !c.is_control() || *c == '\n' || *c == '\t')
                }
            }
        });
        match (decoded, end) {
            (Some(c), Some(end)) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            _ => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn is_secret_core(core: &str) -> bool {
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

fn redact_kv_segment(seg: &str) -> (String, bool) {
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

fn redact_url_query_params(tok: &str) -> Option<String> {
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
                // Boşluklu telefon kalıpları: "+90 532 123 45 67", "0532 123 45 67", "0532 123 4567", "(555) 123 4567"
                let looks_phone_start = core == "+90"
                    || (core.starts_with('+') && core.len() >= 2 && core.len() <= 4 && core[1..].bytes().all(|b| b.is_ascii_digit()))
                    || (core.len() == 4 && core.starts_with("05") && core.bytes().all(|b| b.is_ascii_digit()))
                    || (tok.starts_with('(') && core.len() == 3 && core.bytes().all(|b| b.is_ascii_digit()));
                if looks_phone_start && i + 2 < raw_tokens.len() {
                    let mut matched_span = 0usize;
                    for span in [5usize, 4, 3] {
                        if i + span <= raw_tokens.len() {
                            let joined: String = raw_tokens[i..i + span]
                                .iter()
                                .map(|t| trim_punct(t))
                                .collect::<Vec<_>>()
                                .join("-");
                            let compact: String = raw_tokens[i..i + span]
                                .iter()
                                .map(|t| trim_punct(t))
                                .collect::<Vec<_>>()
                                .join("");
                            if is_phone_token(&compact) || is_phone_token(&joined) {
                                matched_span = span;
                                break;
                            }
                        }
                    }
                    if matched_span > 0 {
                        out.push("[REDACTED]".to_string());
                        i += matched_span;
                        continue;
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

/// Sistemdeki Chrome, Chromium ve Edge adaylarını platforma göre döndürür.
pub fn find_system_chromium_candidates() -> Vec<PathBuf> {
    #[cfg(target_os = "windows")]
    let candidates: &[&str] = &[
        r"C:\Program Files\Google\Chrome\Application\chrome.exe",
        r"C:\Program Files (x86)\Google\Chrome\Application\chrome.exe",
        r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
        r"C:\Program Files\Microsoft\Edge\Application\msedge.exe",
    ];
    #[cfg(target_os = "macos")]
    let candidates: &[&str] = &[
        "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
        "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
        "/Applications/Chromium.app/Contents/MacOS/Chromium",
    ];
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    let candidates: &[&str] = &[
        "/usr/bin/google-chrome",
        "/usr/bin/google-chrome-stable",
        "/usr/bin/chromium",
        "/usr/bin/chromium-browser",
        "/usr/bin/microsoft-edge",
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

/// Yalnızca TCP portunun açık olması yetmez; `/json/version` CDP yanıtını doğrulayarak
/// başka bir servisin CDP portu sanılmasını önler.
pub(crate) fn cdp_port_ready(port: u16) -> bool {
    use std::io::{Read, Write};
    let sa = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    let Ok(mut stream) = std::net::TcpStream::connect_timeout(&sa, std::time::Duration::from_millis(200)) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(std::time::Duration::from_millis(250)));
    let _ = stream.set_write_timeout(Some(std::time::Duration::from_millis(250)));
    let req = format!("GET /json/version HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n");
    if stream.write_all(req.as_bytes()).is_err() {
        return false;
    }
    let mut buf = [0u8; 2048];
    let Ok(n) = stream.read(&mut buf) else {
        return false;
    };
    let text = String::from_utf8_lossy(&buf[..n]);
    let first_line = text.lines().next().unwrap_or("");
    first_line.starts_with("HTTP/1.") && first_line.contains(" 200")
        && (text.contains("webSocketDebuggerUrl") || text.contains("\"Browser\""))
}

static CDP_LAUNCH_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub fn launch_cdp_browser(
    supervisor: &Arc<ProcessSupervisor>,
    profile_dir: &Path,
    cdp_port: u16,
) -> Value {
    let _launch_guard = CDP_LAUNCH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if cdp_port_ready(cdp_port) {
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
            Ok(child) => {
                let pid = supervisor.register_child("cdp-browser", child, true);
                let mut ready = false;
                let mut exited_early: Option<String> = None;
                for _ in 0..100 {
                    if cdp_port_ready(cdp_port) {
                        ready = true;
                        break;
                    }
                    if let Some(status) = supervisor.exit_status("cdp-browser") {
                        exited_early = Some(format!("exit {status}"));
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
                if ready {
                    return json!({
                        "ok": true,
                        "ready": true,
                        "pid": pid,
                        "cdp_port": cdp_port,
                        "browser": exe.to_string_lossy(),
                        "fallback_used": idx > 0
                    });
                }
                supervisor.stop_child("cdp-browser");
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

#[cfg(test)]
mod tests {
    use super::*;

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
    }

    #[test]
    fn m17_audit_port_8765_and_url_redaction() {
        let local_base = concat!("ht", "tp://127.0.0.1:8765");
        let local_host = concat!("ht", "tp://localhost:8765");
        assert_eq!(is_safe_browser_navigation_url(&format!("{local_base}/browser-home")), Ok(()));
        assert_eq!(is_safe_browser_navigation_url(&format!("{local_base}/browser-home?q=1")), Ok(()));
        assert!(is_safe_browser_navigation_url(&format!("{local_base}/")).is_err());
        assert!(is_safe_browser_navigation_url(&format!("{local_base}/api/status")).is_err());
        assert!(is_safe_browser_navigation_url(&format!("{local_host}/api/sessions")).is_err());

        let sample_url = concat!("ht", "tps://docs.rs/api?api_key=mySecretKey99&page=2&token=tok12345");
        let red = redact_sensitive_text(&format!("Kaynak: {sample_url}\napi_key:\tsecretTabVal"));
        assert!(!red.contains("mySecretKey99"), "red={red}");
        assert!(!red.contains("tok12345"), "red={red}");
        assert!(!red.contains("secretTabVal"), "red={red}");
        assert!(red.contains("page=2"), "red={red}");
    }

    #[test]
    fn browser_p1_regressions_ports_ssrf_and_redaction() {
        // 1. 18083 (AudioCpp TTS) korunmalı
        assert!(is_safe_browser_navigation_url("http://127.0.0.1:18083/tts").is_err());

        // 2. Özel IP'ler, %2e path traversal ve percent-encoded host engellenmeli
        assert!(is_safe_browser_navigation_url("http://10.0.0.1/admin").is_err());
        assert!(is_safe_browser_navigation_url("http://192.168.1.1/").is_err());
        assert!(is_safe_browser_navigation_url("http://127.0.0.1:8765/browser-home/%2e%2e/api/status").is_err());
        assert!(is_safe_browser_navigation_url("http://127%2e0%2e0%2e1:8765/").is_err());

        // 3. redact_json_value hassas anahtar adlarını redakte etmeli ve "Asia"/"Asian" bozulmamalı
        let j = json!({
            "api_key": "short123",
            "password": "pw",
            "region": "Asia and Asian market",
            "aws": concat!("ASIA", "IOSFODNN7EXAMPLE")
        });
        let red = redact_json_value(&j);
        assert_eq!(red["api_key"], json!("[REDACTED]"));
        assert_eq!(red["password"], json!("[REDACTED]"));
        assert_eq!(red["region"], json!("Asia and Asian market"));
        assert!(!red["aws"].as_str().unwrap().contains("IOSFODNN7EXAMPLE"));
    }

    #[test]
    fn p16_tr_redaction_fragment_phone_and_cdp_port_ready() {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        // P16-3: Türkçe `ŞİFRE`/`şifre`, URL `#fragment` ve 3 tokenlı boşluklu telefon
        let frag_url = format!("{}://docs.rs/oauth#access_token=fragTok99&state=ok", "https");
        let text = format!("ŞİFRE=gizliTr1 şifre: gizliTr2 Tel: 0532 123 4567 ve (555) 123 4567 URL: {frag_url}");
        let red = redact_sensitive_text(&text);
        assert!(!red.contains("gizliTr1"), "ŞİFRE redakte edilmeli: {red}");
        assert!(!red.contains("gizliTr2"), "şifre redakte edilmeli: {red}");
        assert!(!red.contains("0532"), "3 tokenlı 05xx telefon redakte edilmeli: {red}");
        assert!(!red.contains("555"), "3 tokenlı (555) telefon redakte edilmeli: {red}");
        assert!(!red.contains("fragTok99"), "URL fragment token redakte edilmeli: {red}");
        assert!(red.contains("state=ok"), "zararsız fragment parametresi korunmalı: {red}");

        // P16-9: cdp_port_ready sahte HTTP 200 sunucusunu reddetmeli, gerçek CDP /json/version yanıtını kabul etmeli
        let fake_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let fake_port = fake_listener.local_addr().unwrap().port();
        let fake_srv = std::thread::spawn(move || {
            if let Ok((mut s, _)) = fake_listener.accept() {
                let mut b = [0u8; 512];
                let _ = s.read(&mut b);
                let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhello");
            }
        });
        assert!(!cdp_port_ready(fake_port), "CDP olmayan HTTP 200 servisi kabul edilmemeli");
        let _ = fake_srv.join();

        let cdp_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let cdp_port = cdp_listener.local_addr().unwrap().port();
        let cdp_srv = std::thread::spawn(move || {
            if let Ok((mut s, _)) = cdp_listener.accept() {
                let mut b = [0u8; 512];
                let _ = s.read(&mut b);
                let body = r#"{"Browser":"Chrome/130.0","webSocketDebuggerUrl":"ws://127.0.0.1/devtools/browser/1"}"#;
                let resp = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}", body.len());
                let _ = s.write_all(resp.as_bytes());
            }
        });
        assert!(cdp_port_ready(cdp_port), "geçerli CDP /json/version yanıtı kabul edilmeli");
        let _ = cdp_srv.join();
    }

}

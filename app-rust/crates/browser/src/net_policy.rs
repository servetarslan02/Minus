//! Tarayıcının gidebileceği adresleri denetler.

use super::*;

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

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct WebAccessPolicy {
    pub blocked_domains: Vec<String>,
    pub allowed_domains: Vec<String>,
    pub max_bytes: usize,
    #[serde(default)]
    pub block_private_ips: bool,
}

pub(super) fn is_forbidden_ip(ip: std::net::IpAddr) -> bool {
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

pub(super) fn is_loopback_or_local_host(host: &str) -> bool {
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
pub(super) fn decode_html_entities(text: &str) -> String {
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

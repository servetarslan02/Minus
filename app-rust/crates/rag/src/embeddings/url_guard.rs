//! Bulut gömme adresini denetler.


pub(super) fn is_blocked_embed_ip(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(v4) => {
            let [a, b, _, _] = v4.octets();
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || v4.is_multicast()
                || v4.is_documentation()
                || (a == 100 && (64..=127).contains(&b))
                || (a == 192 && b == 0 && v4.octets()[2] == 0)
                || (a == 198 && (b == 18 || b == 19))
        }
        std::net::IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_blocked_embed_ip(std::net::IpAddr::V4(v4));
            }
            let seg = v6.segments();
            let is_ula = (seg[0] & 0xfe00) == 0xfc00;
            let is_ll = (seg[0] & 0xffc0) == 0xfe80;
            let is_nat64 = seg[0] == 0x0064 && seg[1] == 0xff9b;
            let is_6to4 = seg[0] == 0x2002;
            let is_teredo = seg[0] == 0x2001 && seg[1] == 0x0000;
            let is_docs = seg[0] == 0x2001 && seg[1] == 0x0db8;
            let is_v4_compat = seg[0] == 0 && seg[1] == 0 && seg[2] == 0 && seg[3] == 0 && seg[4] == 0 && seg[5] == 0;
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || is_ula
                || is_ll
                || is_nat64
                || is_6to4
                || is_teredo
                || is_docs
                || is_v4_compat
        }
    }
}

/// Özel bulut embedding URL'sini doğrular: yalnızca `https://`, userinfo yok, loopback/LAN/metadata yasak.
pub fn validate_cloud_embed_url(raw: &str) -> Result<(), String> {
    let trimmed = raw.trim();
    let parsed = reqwest::Url::parse(trimmed)
        .map_err(|_| "Geçersiz bulut embedding URL biçimi.".to_string())?;
    if parsed.scheme() != "https" {
        return Err("Özel bulut embedding URL'si yalnızca https:// olabilir.".to_string());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("Bulut embedding URL'sinde kullanıcı adı/parola (userinfo) yasaktır.".to_string());
    }
    let host = parsed
        .host_str()
        .ok_or_else(|| "Bulut embedding URL'sinde alan adı eksik.".to_string())?;
    let clean = host
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if clean.is_empty()
        || clean == "localhost"
        || clean.ends_with(".localhost")
        || clean.ends_with(".local")
        || clean.ends_with(".internal")
    {
        return Err(format!("SSRF koruması: yerel/iç alan adı engellendi: {clean}"));
    }
    if let Ok(ip) = clean.parse::<std::net::IpAddr>()
        && is_blocked_embed_ip(ip)
    {
        return Err(format!("SSRF koruması: özel/loopback/metadata IP engellendi: {ip}"));
    }
    Ok(())
}

pub(super) fn validate_cloud_embed_url_runtime(raw: &str) -> Result<(), String> {
    #[cfg(test)]
    {
        if let Ok(parsed) = reqwest::Url::parse(raw.trim())
            && parsed.scheme() == "http"
            && parsed.username().is_empty()
            && parsed.password().is_none()
            && parsed.host_str() == Some("127.0.0.1")
        {
            return Ok(());
        }
    }
    validate_cloud_embed_url(raw)
}

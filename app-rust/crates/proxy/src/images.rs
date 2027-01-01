//! Görsel adreslerinin güvenlik süzgeci: motor, istemcinin verdiği adresi kendisi açar; iç ağa istek attırılamaz.

pub(crate) const MAX_PROXY_DATA_IMAGE_BYTES: usize = 16 * 1024 * 1024;

pub(crate) fn is_allowed_image_mime(media_type: &str) -> bool {
    matches!(
        media_type.trim().to_ascii_lowercase().as_str(),
        "image/png" | "image/jpeg" | "image/jpg" | "image/webp" | "image/gif"
    )
}

pub(crate) fn is_safe_proxy_image_url(url: &str) -> bool {
    let u = url.trim();
    if u.is_empty() || u.contains('\\') || u.chars().any(|c| c.is_control()) {
        return false;
    }
    let low = u.to_ascii_lowercase();
    if let Some(rest) = low.strip_prefix("data:") {
        if u.len() > MAX_PROXY_DATA_IMAGE_BYTES {
            return false;
        }
        let Some((meta, b64)) = rest.split_once(',') else {
            return false;
        };
        if b64.is_empty() {
            return false;
        }
        let Some(mime) = meta.strip_suffix(";base64") else {
            return false;
        };
        return is_allowed_image_mime(mime);
    }
    let Ok(parsed) = reqwest::Url::parse(u) else {
        return false;
    };
    if !matches!(parsed.scheme(), "http" | "https") {
        return false;
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return false;
    }
    let Some(host_raw) = parsed.host_str() else {
        return false;
    };
    let host = host_raw.trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty()
        || host == "localhost"
        || host.ends_with(".localhost")
        || host == "metadata.google.internal"
        || host.ends_with(".metadata.google.internal")
        || host.ends_with(".local")
        || host.ends_with(".internal")
    {
        return false;
    }
    // Ondalık / hex / sekizlik IPv4 gösterimlerini engelle (ör. 2130706433, 0x7f000001)
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    if !bare.contains(':') && bare.split('.').all(|p| !p.is_empty() && (p.chars().all(|c| c.is_ascii_digit()) || p.starts_with("0x"))) {
        let Ok(v4) = bare.parse::<std::net::Ipv4Addr>() else {
            return false;
        };
        return !is_blocked_proxy_ipv4(v4);
    }
    if let Ok(ip) = bare.parse::<std::net::IpAddr>() {
        return match ip {
            std::net::IpAddr::V4(v4) => !is_blocked_proxy_ipv4(v4),
            std::net::IpAddr::V6(v6) => {
                if let Some(v4) = v6.to_ipv4_mapped() {
                    !is_blocked_proxy_ipv4(v4)
                } else {
                    let seg = v6.segments();
                    let is_ula = (seg[0] & 0xfe00) == 0xfc00;
                    let is_ll = (seg[0] & 0xffc0) == 0xfe80;
                    let is_nat64 = seg[0] == 0x0064 && seg[1] == 0xff9b;
                    let is_6to4 = seg[0] == 0x2002;
                    let is_teredo = seg[0] == 0x2001 && seg[1] == 0x0000;
                    let is_docs = seg[0] == 0x2001 && seg[1] == 0x0db8;
                    let is_v4_compat = seg[0] == 0 && seg[1] == 0 && seg[2] == 0 && seg[3] == 0 && seg[4] == 0 && seg[5] == 0;
                    !(v6.is_loopback()
                        || v6.is_unspecified()
                        || v6.is_multicast()
                        || is_ula
                        || is_ll
                        || is_nat64
                        || is_6to4
                        || is_teredo
                        || is_docs
                        || is_v4_compat)
                }
            }
        };
    }
    true
}

fn is_blocked_proxy_ipv4(v4: std::net::Ipv4Addr) -> bool {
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

/// Güvenli görselin sohbet isteğindeki hâli.
pub(crate) fn image_part(url: &str) -> Option<serde_json::Value> {
    is_safe_proxy_image_url(url).then(|| serde_json::json!({ "type": "image_url", "image_url": { "url": url } }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proxy_image_url_blocks_rfc1918_cgnat_ipv6_mapped_and_svg() {
        assert!(!is_safe_proxy_image_url("http://10.0.0.1/x.png"));
        assert!(!is_safe_proxy_image_url("http://192.168.1.1/x.png"));
        assert!(!is_safe_proxy_image_url("http://172.16.0.1/x.png"));
        assert!(!is_safe_proxy_image_url("http://100.64.0.1/x.png"));
        assert!(!is_safe_proxy_image_url("http://[::ffff:127.0.0.1]/x.png"));
        assert!(!is_safe_proxy_image_url("http://[fc00::1]/x.png"));
        assert!(!is_safe_proxy_image_url("http://[fe80::1]/x.png"));
        assert!(!is_safe_proxy_image_url("http://2130706433/x.png"));
        assert!(!is_safe_proxy_image_url("http://0x7f000001/x.png"));
        assert!(!is_safe_proxy_image_url("http://localhost./x.png"));
        assert!(!is_safe_proxy_image_url("http://127.0.0.1\\@evil.com/x.png"));
        assert!(!is_safe_proxy_image_url("http://user@example.com/x.png"));
        assert!(!is_safe_proxy_image_url("data:image/svg+xml;base64,PHN2Zz4="));
        assert!(!is_safe_proxy_image_url("data:image/png,notbase64"));
        assert!(is_safe_proxy_image_url("https://example.com/a.png"));
        assert!(is_safe_proxy_image_url("data:image/png;base64,AAAA"));
        assert!(is_safe_proxy_image_url("data:image/webp;base64,UklGR"));
        // Ek IPv6 özel aralıklar (NAT64, 6to4, Teredo, docs, v4-compatible)
        assert!(!is_safe_proxy_image_url("http://[64:ff9b::127.0.0.1]/x.png"));
        assert!(!is_safe_proxy_image_url("http://[2002:7f00:0001::]/x.png"));
        assert!(!is_safe_proxy_image_url("http://[2001:0000::1]/x.png"));
        assert!(!is_safe_proxy_image_url("http://[2001:db8::1]/x.png"));
        assert!(!is_safe_proxy_image_url("http://[::127.0.0.1]/x.png"));
    }
}

//! Bulut adresini istek atılmadan önce denetler.

use super::*;

/// Bulut sağlayıcı base_url değerini SSRF, düz metin HTTP ve URL enjeksiyonuna karşı doğrular.
/// Builtin sağlayıcılarda (`openai`, `anthropic`, `gemini`, `cloudflare`) yalnızca `https://` ve
/// genel (public) hedeflere izin verilir. `custom` sağlayıcılarda yerel loopback (`http://127.0.0.1` vb.
/// Ollama/vLLM uyumu) serbesttir ancak metadata ve düz metin uzak `http://` reddedilir.
pub fn validate_cloud_base_url(base: &str, provider: &str) -> Result<reqwest::Url, String> {
    let trimmed = base.trim();
    if trimmed.is_empty() || trimmed.contains("{account_id}") {
        return Err("Geçerli Base URL / Account ID gerekli.".to_string());
    }
    if trimmed.contains('\\') || trimmed.chars().any(|c| c.is_control()) {
        return Err("Base URL geçersiz karakter (ters eğik çizgi / kontrol karakteri) içeriyor.".to_string());
    }
    let parsed = reqwest::Url::parse(trimmed)
        .map_err(|e| format!("Base URL ayrıştırılamadı: {e}"))?;
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("Base URL userinfo (@) içeremez.".to_string());
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return Err("Base URL query veya fragment içeremez.".to_string());
    }
    let scheme = parsed.scheme().to_ascii_lowercase();
    let host_raw = parsed
        .host_str()
        .ok_or_else(|| "Base URL geçerli bir host içermiyor.".to_string())?;
    let host_norm = host_raw.trim_end_matches('.').to_ascii_lowercase();
    if host_norm == "metadata.google.internal" || host_norm.ends_with(".metadata.google.internal") {
        return Err("Base URL bulut metadata adresine işaret edemez.".to_string());
    }
    let is_builtin = matches!(
        provider.trim().to_ascii_lowercase().as_str(),
        "openai" | "anthropic" | "gemini" | "cloudflare"
    );
    let ip_opt = host_norm
        .trim_start_matches('[')
        .trim_end_matches(']')
        .parse::<std::net::IpAddr>()
        .ok();
    let is_v4_blocked_meta = |v4: std::net::Ipv4Addr| {
        let o = v4.octets();
        o[0] == 169 && o[1] == 254
    };
    let is_v4_non_public = |v4: std::net::Ipv4Addr| {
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
    };
    let is_loopback_host = host_norm == "localhost"
        || host_norm.ends_with(".localhost")
        || match ip_opt {
            Some(std::net::IpAddr::V4(v4)) => v4.is_loopback(),
            Some(std::net::IpAddr::V6(v6)) => {
                v6.is_loopback() || v6.to_ipv4_mapped().map(|v4| v4.is_loopback()).unwrap_or(false)
            }
            None => false,
        };
    if let Some(ip) = ip_opt {
        match ip {
            std::net::IpAddr::V4(v4) => {
                if is_v4_blocked_meta(v4) {
                    return Err("Base URL link-local/metadata IP adresine işaret edemez.".to_string());
                }
                if is_builtin && is_v4_non_public(v4) {
                    return Err("Yerleşik bulut sağlayıcısı özel/yerel IP adresine işaret edemez.".to_string());
                }
            }
            std::net::IpAddr::V6(v6) => {
                if let Some(v4) = v6.to_ipv4_mapped() {
                    if is_v4_blocked_meta(v4) {
                        return Err("Base URL IPv4-mapped metadata adresine işaret edemez.".to_string());
                    }
                    if is_builtin && is_v4_non_public(v4) {
                        return Err("Yerleşik bulut sağlayıcısı özel/yerel IPv4-mapped adresine işaret edemez.".to_string());
                    }
                } else {
                    let s0 = v6.segments()[0];
                    let is_ula = (s0 & 0xfe00) == 0xfc00;
                    let is_ll = (s0 & 0xffc0) == 0xfe80;
                    if is_ll || (is_builtin && (v6.is_loopback() || v6.is_unspecified() || is_ula || v6.is_multicast())) {
                        return Err("Base URL yasaklı IPv6 adresine işaret ediyor.".to_string());
                    }
                }
            }
        }
    } else if is_builtin && (host_norm == "localhost" || host_norm.ends_with(".localhost")) {
        return Err("Yerleşik bulut sağlayıcısı localhost adresine işaret edemez.".to_string());
    }

    if scheme == "https" || (scheme == "http" && !is_builtin && is_loopback_host) {
        Ok(parsed)
    } else {
        Err("Bulut sağlayıcı Base URL için yalnızca https:// desteklenir (özel yerel sunucularda http://localhost/127.0.0.1 izinli).".to_string())
    }
}

pub(super) fn cloud_http_client() -> Result<&'static Client, String> {
    static CLIENT: OnceLock<Result<Client, String>> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .connect_timeout(Duration::from_secs(20))
                .pool_max_idle_per_host(8)
                .build()
                .map_err(|e| format!("Bulut HTTP istemcisi oluşturulamadı: {e}"))
        })
        .as_ref()
        .map_err(|e| e.clone())
}

/// DNS rebinding korumalı async base_url doğrulayıcı: alan adını çözümleyip TÜM IP'leri denetler.
pub async fn validate_cloud_base_url_async(base: &str, provider: &str) -> Result<reqwest::Url, String> {
    let parsed = validate_cloud_base_url(base, provider)?;
    let is_builtin = matches!(
        provider.trim().to_ascii_lowercase().as_str(),
        "openai" | "anthropic" | "gemini" | "cloudflare"
    );
    let Some(host_raw) = parsed.host_str() else {
        return Err("Base URL geçerli bir host içermiyor.".to_string());
    };
    let host_clean = host_raw.trim_start_matches('[').trim_end_matches(']');
    if host_clean.parse::<std::net::IpAddr>().is_err() {
        let port = parsed.port_or_known_default().unwrap_or(443);
        let addrs = tokio::time::timeout(
            Duration::from_secs(5),
            tokio::net::lookup_host((host_clean, port)),
        )
        .await
        .map_err(|_| "Base URL DNS çözümlemesi zaman aşımına uğradı.".to_string())?
        .map_err(|e| format!("Base URL DNS çözümlenemedi: {e}"))?;
        let mut saw_any = false;
        for addr in addrs {
            saw_any = true;
            match addr.ip() {
                std::net::IpAddr::V4(v4) => {
                    let o = v4.octets();
                    if o[0] == 169 && o[1] == 254 {
                        return Err("DNS yanıtı link-local/metadata IP adresine çözümlendi.".to_string());
                    }
                    if is_builtin
                        && (v4.is_loopback()
                            || v4.is_private()
                            || v4.is_link_local()
                            || v4.is_unspecified()
                            || v4.is_broadcast()
                            || v4.is_multicast()
                            || (o[0] == 100 && (64..=127).contains(&o[1])))
                    {
                        return Err("Yerleşik bulut sağlayıcısı DNS yanıtı özel/yerel IP adresine çözümlendi.".to_string());
                    }
                }
                std::net::IpAddr::V6(v6) => {
                    let s0 = v6.segments()[0];
                    let is_ll = (s0 & 0xffc0) == 0xfe80;
                    let is_ula = (s0 & 0xfe00) == 0xfc00;
                    if let Some(v4) = v6.to_ipv4_mapped() {
                        let o = v4.octets();
                        if o[0] == 169 && o[1] == 254 {
                            return Err("DNS yanıtı IPv4-mapped metadata adresine çözümlendi.".to_string());
                        }
                        if is_builtin && (v4.is_loopback() || v4.is_private() || v4.is_link_local() || v4.is_unspecified()) {
                            return Err("Yerleşik bulut sağlayıcısı DNS yanıtı özel IPv4-mapped adresine çözümlendi.".to_string());
                        }
                    } else if is_ll || (is_builtin && (v6.is_loopback() || v6.is_unspecified() || is_ula || v6.is_multicast())) {
                        return Err("DNS yanıtı yasaklı IPv6 adresine çözümlendi.".to_string());
                    }
                }
            }
        }
        if !saw_any {
            return Err("Base URL DNS çözümlemesi boş döndü.".to_string());
        }
    }
    Ok(parsed)
}

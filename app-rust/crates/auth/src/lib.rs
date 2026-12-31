//! Opsiyonel uzaktan erişim, LAN güvenliği, API anahtarı doğrulama ve Cloudflare tünel yöneticisi.
//! Varsayılan olarak tüm uzaktan erişim KAPALIDIR (`127.0.0.1` yerel tek kullanıcı).

use minus_core::ProcessSupervisor;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::HashSet,
    path::Path,
    process::{Command, Stdio},
    sync::Arc,
};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct RemoteAuthConfig {
    pub enabled: bool,
    pub bind_lan: bool,
    pub disable_tools_remote: bool,
    pub allowed_hosts: Vec<String>,
    pub api_keys: HashSet<String>,
    pub active_tunnel_host: Option<String>,
}

impl std::fmt::Debug for RemoteAuthConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RemoteAuthConfig")
            .field("enabled", &self.enabled)
            .field("bind_lan", &self.bind_lan)
            .field("disable_tools_remote", &self.disable_tools_remote)
            .field("allowed_hosts", &self.allowed_hosts)
            .field("api_keys", &format!("<{} redacted key(s)>", self.api_keys.len()))
            .field("active_tunnel_host", &self.active_tunnel_host)
            .finish()
    }
}

impl Default for RemoteAuthConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            bind_lan: false,
            disable_tools_remote: true,
            allowed_hosts: vec!["127.0.0.1".into(), "localhost".into()],
            api_keys: HashSet::new(),
            active_tunnel_host: None,
        }
    }
}

fn zeroize_bytes(buf: &mut [u8]) {
    for b in buf.iter_mut() {
        unsafe { std::ptr::write_volatile(b, 0) };
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
}

/// Saf-Rust FIPS 180-4 SHA-256 özeti (ek crate bağımlılığı gerektirmez).
pub fn sha256_hex(input: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
        0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
        0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
        0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
        0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
        0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
        0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a,
        0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
    ];
    let mut msg = input.to_vec();
    let bit_len = (input.len() as u64) * 8;
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for block in msg.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([block[i * 4], block[i * 4 + 1], block[i * 4 + 2], block[i * 4 + 3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh.wrapping_add(s1).wrapping_add(ch).wrapping_add(K[i]).wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }
    let mut out = String::with_capacity(64);
    for word in h {
        use std::fmt::Write;
        let _ = write!(&mut out, "{word:08x}");
    }
    out
}

/// API anahtarını kalıcı depolama için `sha256:<hex>` özetine dönüştürür.
pub fn hash_api_key(raw: &str) -> String {
    format!("sha256:{}", sha256_hex(raw.trim().as_bytes()))
}

fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    let max_len = a.len().max(b.len());
    let mut diff: usize = a.len() ^ b.len();
    for i in 0..max_len {
        let x = a.get(i).copied().unwrap_or(0);
        let y = b.get(i).copied().unwrap_or(0);
        diff |= usize::from(x ^ y);
    }
    diff == 0
}

/// Sabit zamanlı bayt dizisi karşılaştırması (timing saldırılarına karşı).
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    ct_eq(a, b)
}

/// Süreç içi geçici dahili belirteç (CSPRNG 256-bit hex; diske yazılmaz).
pub fn generate_ephemeral_secret() -> Result<String, &'static str> {
    let mut bytes = [0u8; 32];
    fill_csprng(&mut bytes)?;
    let mut hex = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{b:02x}");
    }
    zeroize_bytes(&mut bytes);
    Ok(hex)
}

fn fill_csprng(buf: &mut [u8]) -> Result<(), &'static str> {
    #[cfg(windows)]
    {
        #[link(name = "bcrypt")]
        unsafe extern "system" {
            fn BCryptGenRandom(
                h_algorithm: *mut std::ffi::c_void,
                pb_buffer: *mut u8,
                cb_buffer: u32,
                dw_flags: u32,
            ) -> i32;
        }
        const BCRYPT_USE_SYSTEM_PREFERRED_RNG: u32 = 0x0000_0002;
        let status = unsafe {
            BCryptGenRandom(
                std::ptr::null_mut(),
                buf.as_mut_ptr(),
                buf.len() as u32,
                BCRYPT_USE_SYSTEM_PREFERRED_RNG,
            )
        };
        if status == 0 {
            Ok(())
        } else {
            Err("İşletim sistemi CSPRNG (BCryptGenRandom) başarısız oldu.")
        }
    }
    #[cfg(not(windows))]
    {
        use std::io::Read;
        std::fs::File::open("/dev/urandom")
            .and_then(|mut f| f.read_exact(buf))
            .map_err(|_| "İşletim sistemi CSPRNG (/dev/urandom) okunamadı.")
    }
}

impl RemoteAuthConfig {
    fn contains_key_ct(&self, candidate: &str) -> bool {
        let trimmed = candidate.trim();
        // Hash özetinin kendisi doğrudan API anahtarı olarak sunulamaz
        if trimmed.is_empty() || trimmed.starts_with("sha256:") {
            return false;
        }
        let cand_bytes = trimmed.as_bytes();
        let cand_hashed = hash_api_key(trimmed);
        let cand_hash_bytes = cand_hashed.as_bytes();
        let mut matched = false;
        for stored in &self.api_keys {
            if stored.starts_with("sha256:") {
                if ct_eq(stored.as_bytes(), cand_hash_bytes) {
                    matched = true;
                }
            } else if ct_eq(stored.as_bytes(), cand_bytes) {
                matched = true;
            }
        }
        matched
    }

    /// Uzaktan erişim kapalıysa yerel isteklere doğrudan izin verir; açıksa `x-api-key` veya Bearer token zorunlu kılar.
    pub fn authorize(&self, api_key_hdr: Option<&str>, auth_hdr: Option<&str>) -> Result<(), &'static str> {
        if !self.enabled {
            return Ok(());
        }
        if let Some(k) = api_key_hdr.map(str::trim).filter(|s| !s.is_empty())
            && self.contains_key_ct(k) {
                return Ok(());
            }
        if let Some(raw_auth) = auth_hdr.map(str::trim)
            && raw_auth
                .as_bytes()
                .get(..7)
                .is_some_and(|p| p.eq_ignore_ascii_case(b"bearer "))
            {
                let token = raw_auth[7..].trim();
                if !token.is_empty() && self.contains_key_ct(token) {
                    return Ok(());
                }
            }
        Err("Yetkisiz erişim: geçerli x-api-key veya Bearer token gerekli.")
    }

    pub fn is_host_allowed(&self, host_header: &str) -> bool {
        let Some(host) = parse_host_header(host_header) else {
            return false;
        };
        if !self.enabled {
            return is_loopback_host(&host);
        }
        if self.allowed_hosts.iter().any(|h| h.eq_ignore_ascii_case(&host)) {
            return true;
        }
        if let Some(tunnel_host) = self.active_tunnel_host.as_deref()
            && tunnel_host.eq_ignore_ascii_case(&host)
        {
            return true;
        }
        self.bind_lan && is_private_lan_host(&host)
    }

    pub fn generate_api_key(&mut self) -> Result<String, &'static str> {
        let mut bytes = [0u8; 32];
        fill_csprng(&mut bytes)?;
        let mut hex = String::with_capacity(4 + bytes.len() * 2);
        hex.push_str("jvs_");
        for b in bytes {
            use std::fmt::Write;
            let _ = write!(&mut hex, "{b:02x}");
        }
        zeroize_bytes(&mut bytes);
        self.api_keys.insert(hash_api_key(&hex));
        Ok(hex)
    }

    pub fn revoke_api_key(&mut self, key: &str) -> bool {
        let trimmed = key.trim();
        let removed_raw = self.api_keys.remove(trimmed);
        let removed_hash = if !trimmed.starts_with("sha256:") {
            self.api_keys.remove(&hash_api_key(trimmed))
        } else {
            false
        };
        removed_raw || removed_hash
    }
}

fn parse_host_header(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.chars().any(|c| c.is_whitespace() || matches!(c, '@' | '/' | '?' | '#' | '\\'))
    {
        return None;
    }
    if let Some(after_open) = trimmed.strip_prefix('[') {
        let close_idx = after_open.find(']')?;
        let inside = &after_open[..close_idx];
        let rest = &after_open[close_idx + 1..];
        let ip: std::net::Ipv6Addr = inside.parse().ok()?;
        if !rest.is_empty() {
            let port_str = rest.strip_prefix(':')?;
            if port_str.is_empty() || !port_str.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            let _port: u16 = port_str.parse().ok()?;
        }
        return Some(ip.to_string());
    }
    if trimmed.contains(['[', ']']) {
        return None;
    }
    let host_part = if let Some((h, p)) = trimmed.split_once(':') {
        if p.is_empty() || p.contains(':') || !p.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let _port: u16 = p.parse().ok()?;
        h
    } else {
        trimmed
    };
    if host_part.is_empty()
        || host_part.starts_with('.')
        || host_part.ends_with('.')
        || host_part.contains("..")
        || !host_part
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.')
    {
        return None;
    }
    Some(host_part.to_ascii_lowercase())
}

fn is_loopback_host(host: &str) -> bool {
    if host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        return match ip {
            std::net::IpAddr::V4(v4) => v4.is_loopback(),
            std::net::IpAddr::V6(v6) => {
                v6.is_loopback() || v6.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback())
            }
        };
    }
    false
}

fn is_private_lan_host(host: &str) -> bool {
    if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        return match ip {
            std::net::IpAddr::V4(v4) => v4.is_private() || v4.is_loopback(),
            std::net::IpAddr::V6(v6) => {
                if let Some(v4) = v6.to_ipv4_mapped() {
                    return v4.is_private() || v4.is_loopback();
                }
                let seg0 = v6.segments()[0];
                v6.is_loopback() || (seg0 & 0xfe00) == 0xfc00
            }
        };
    }
    false
}

fn is_valid_dns_host(host: &str) -> bool {
    if host.is_empty() || host.len() > 253 || host.starts_with('.') || host.ends_with('.') {
        return false;
    }
    host.split('.').all(|label| {
        !label.is_empty()
            && label.len() <= 63
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    })
}

pub fn extract_trycloudflare_url(line: &str) -> Option<String> {
    let prefix = concat!("https", "://");
    let suffix = concat!(".trycloudflare", ".com");
    let mut search_from = 0usize;
    while let Some(rel) = line[search_from..].find(prefix) {
        let start = search_from + rel;
        let rest = &line[start..];
        let end = rest
            .find(|c: char| c.is_whitespace() || matches!(c, '|' | '"' | '\'' | ')' | ']' | '>'))
            .unwrap_or(rest.len());
        search_from = start + prefix.len();
        let candidate = rest[..end].trim_end_matches(['.', ',', ';']);
        let Some(after_scheme) = candidate.strip_prefix(prefix) else {
            continue;
        };
        let authority = after_scheme.split(['/', '?', '#']).next().unwrap_or("");
        // Userinfo (@) veya path içinde sahte `.trycloudflare.com` barındıran URL'leri reddet.
        if authority.is_empty() || authority.contains('@') {
            continue;
        }
        let host = authority
            .split(':')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        if host.ends_with(suffix) && host.len() > suffix.len() && is_valid_dns_host(&host) {
            return Some(format!("{prefix}{host}"));
        }
    }
    None
}

/// Opsiyonel `cloudflared.exe` HTTPS tünel yöneticisi (`ProcessSupervisor` altında).
pub fn start_cloudflare_tunnel(
    cloudflared_exe: &Path,
    supervisor: &Arc<ProcessSupervisor>,
    local_port: u16,
) -> Value {
    if !cloudflared_exe.is_file() {
        return json!({
            "ok": false,
            "error": format!("cloudflared.exe bulunamadı: {}", cloudflared_exe.display())
        });
    }
    // Önceki bir cloudflared süreci varsa temizle
    let _ = supervisor.stop_child("cloudflared");

    let mut cmd = Command::new(cloudflared_exe);
    cmd.args(["tunnel", "--url", &format!("http://127.0.0.1:{local_port}")])
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);

    match cmd.spawn() {
        Ok(mut child) => {
            let _ = minus_core::assign_child_to_global_job(&child);
            let stderr = child.stderr.take();
            let pid = supervisor.register_child("cloudflared", child, true);
            let mut found_url: Option<String> = None;
            if let Some(err_pipe) = stderr {
                let (tx, rx) = std::sync::mpsc::channel::<String>();
                std::thread::spawn(move || {
                    use std::io::{BufRead, BufReader};
                    const MAX_LINE_BYTES: usize = 64 * 1024;
                    let mut reader = BufReader::new(err_pipe);
                    let mut buf = Vec::with_capacity(512);
                    let mut sent = false;
                    loop {
                        buf.clear();
                        let mut overflowed = false;
                        loop {
                            let avail = match reader.fill_buf() {
                                Ok([]) => break,
                                Ok(b) => b,
                                Err(_) => return,
                            };
                            if let Some(nl) = avail.iter().position(|&b| b == b'\n') {
                                let take = (nl + 1).min(MAX_LINE_BYTES.saturating_sub(buf.len()));
                                buf.extend_from_slice(&avail[..take]);
                                reader.consume(nl + 1);
                                break;
                            } else {
                                let len = avail.len();
                                if buf.len() < MAX_LINE_BYTES {
                                    let take = len.min(MAX_LINE_BYTES - buf.len());
                                    buf.extend_from_slice(&avail[..take]);
                                } else {
                                    overflowed = true;
                                }
                                reader.consume(len);
                                if overflowed {
                                    break;
                                }
                            }
                        }
                        if buf.is_empty() {
                            break;
                        }
                        if !sent {
                            let line = String::from_utf8_lossy(&buf);
                            if let Some(url) = extract_trycloudflare_url(&line) {
                                let _ = tx.send(url);
                                sent = true;
                            }
                        }
                    }
                });
                if let Ok(url) = rx.recv_timeout(std::time::Duration::from_secs(8)) {
                    found_url = Some(url);
                }
            }
            let message = match &found_url {
                Some(u) => format!("Cloudflare tüneli hazır: {u}"),
                None => format!(
                    "cloudflared başlatıldı (PID: {pid}, port: {local_port}); tünel URL'si birkaç saniye içinde hazır olur."
                ),
            };
            json!({
                "ok": true,
                "started": true,
                "pid": pid,
                "target_port": local_port,
                "url": found_url,
                "message": message
            })
        }
        Err(e) => json!({ "ok": false, "error": e.to_string() }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_auth_disabled_by_default_and_enforces_keys_when_enabled() {
        let mut cfg = RemoteAuthConfig::default();
        assert!(cfg.authorize(None, None).is_ok());
        // enabled == false iken yalnızca loopback hostlara izin verilmeli
        assert!(cfg.is_host_allowed("127.0.0.1:8765"));
        assert!(cfg.is_host_allowed("localhost:8765"));
        assert!(cfg.is_host_allowed("[::1]:8765"));
        assert!(!cfg.is_host_allowed("evil.example.com"));
        assert!(!cfg.is_host_allowed("192.168.1.50:8765"));

        cfg.enabled = true;
        assert!(cfg.authorize(None, None).is_err());
        let k1 = cfg.generate_api_key().expect("CSPRNG anahtar üretmeli");
        let k2 = cfg.generate_api_key().expect("CSPRNG anahtar üretmeli");
        assert_ne!(k1, k2, "CSPRNG anahtarları her çağrıda benzersiz olmalı");
        assert!(k1.starts_with("jvs_") && k1.len() == 68);
        assert!(cfg.authorize(Some(&k1), None).is_ok());
        assert!(cfg.authorize(None, Some(&format!("Bearer {k1}"))).is_ok());
        assert!(cfg.authorize(None, Some(&format!("bearer {k1}"))).is_ok());
        assert!(cfg.authorize(None, Some("ŞifreÇokBaytlıUTF8")).is_err());

        // *.trycloudflare.com wildcard olmamalı; yalnızca active_tunnel_host kabul edilmeli
        assert!(!cfg.is_host_allowed("demo.trycloudflare.com"));
        cfg.active_tunnel_host = Some("demo.trycloudflare.com".into());
        assert!(cfg.is_host_allowed("demo.trycloudflare.com"));
        assert!(!cfg.is_host_allowed("other.trycloudflare.com"));

        assert!(cfg.is_host_allowed("127.0.0.1:8765"));
        cfg.allowed_hosts.push("::1".into());
        assert!(cfg.is_host_allowed("[::1]:8765"));
        assert!(!cfg.is_host_allowed("evil.example.com"));

        // Yıkıcı Host header testleri (RFC 3986 ihlalleri)
        assert!(!cfg.is_host_allowed("[::1]junk"));
        assert!(!cfg.is_host_allowed("..trycloudflare.com"));
        assert!(!cfg.is_host_allowed("127.0.0.1:abc"));
        assert!(!cfg.is_host_allowed("127.0.0.1:99999"));
        assert!(!cfg.is_host_allowed("127.0.0.1:"));
        assert!(!cfg.is_host_allowed(""));

        assert!(!cfg.is_host_allowed("192.168.1.50:8765"));
        assert!(!cfg.is_host_allowed("10.0.0.12:8765"));
        cfg.bind_lan = true;
        assert!(cfg.is_host_allowed("192.168.1.50:8765"));
        assert!(cfg.is_host_allowed("10.0.0.12:8765"));
        assert!(cfg.is_host_allowed("172.16.4.8:8765"));
        assert!(cfg.is_host_allowed("[::ffff:192.168.1.50]:8765"));
        assert!(!cfg.is_host_allowed("169.254.169.254:8765"));
        assert!(!cfg.is_host_allowed("[::ffff:169.254.169.254]:8765"));
        // *.local yalnızca açıkça allowed_hosts içinde varsa kabul edilmeli
        assert!(!cfg.is_host_allowed("pc-ev.local:8765"));
        cfg.allowed_hosts.push("pc-ev.local".into());
        assert!(cfg.is_host_allowed("pc-ev.local:8765"));
        assert!(!cfg.is_host_allowed(concat!("evil.", "invalid")));
    }

    #[test]
    fn extract_trycloudflare_url_parses_tunnel_banner() {
        let expected = format!("{}://{}{}", "https", "bright-river-42", concat!(".trycloudflare", ".com"));
        let banner = format!("2026-12-29 INF |  {expected}  |");
        assert_eq!(extract_trycloudflare_url(&banner).as_deref(), Some(expected.as_str()));
        assert_eq!(extract_trycloudflare_url("no url here"), None);
        let non_cf = format!("{}://{}", "https", "invalid.local");
        assert_eq!(extract_trycloudflare_url(&non_cf), None);
        let path_spoof = format!("{}://attacker.example/fake{}", "https", concat!(".trycloudflare", ".com"));
        assert_eq!(extract_trycloudflare_url(&path_spoof), None);
        let userinfo_spoof = format!("{}://evil@good{}", "https", concat!(".trycloudflare", ".com"));
        assert_eq!(extract_trycloudflare_url(&userinfo_spoof), None);
        let bare_dot = format!("{}://{}", "https", concat!(".trycloudflare", ".com"));
        assert_eq!(extract_trycloudflare_url(&bare_dot), None);
    }

    #[test]
    fn p09_auth_hashes_keys_masks_debug_and_scans_multi_url_trycloudflare() {
        // P09-5: SHA-256 hash saklama, maskeli Debug, raw hash reddi, legacy compat ve revoke
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        let mut cfg = RemoteAuthConfig {
            enabled: true,
            ..RemoteAuthConfig::default()
        };
        let raw_key = cfg.generate_api_key().unwrap();
        let stored_hash = hash_api_key(&raw_key);
        assert!(cfg.api_keys.contains(&stored_hash), "hash olarak saklanmalı");
        assert!(!cfg.api_keys.contains(&raw_key), "düz metin saklanmamalı");
        assert!(cfg.authorize(Some(&raw_key), None).is_ok());
        // Yıkıcı: hash stringinin kendisi token olarak kabul edilmemeli
        assert!(cfg.authorize(Some(&stored_hash), None).is_err());
        // Yıkıcı: Debug çıktısı ne ham anahtarı ne de hash'i sızdırmamalı
        let dbg = format!("{cfg:?}");
        assert!(!dbg.contains(&raw_key), "Debug ham anahtar sızdırdı: {dbg}");
        assert!(!dbg.contains(&stored_hash), "Debug hash sızdırdı: {dbg}");
        assert!(dbg.contains("redacted key(s)"), "Debug maske içermeli: {dbg}");
        assert!(cfg.revoke_api_key(&raw_key));
        assert!(cfg.authorize(Some(&raw_key), None).is_err());

        // Legacy düz metin anahtar geriye dönük çalışmalı
        cfg.api_keys.insert("jvs_legacy_key_123".into());
        assert!(cfg.authorize(Some("jvs_legacy_key_123"), None).is_ok());

        // P09-6: satırda başka https URL önce gelse bile trycloudflare URL'sini bulmalı + DNS doğrulama
        let docs_url = format!("{}://developers.cloudflare.com/docs", "https");
        let tunnel_url = format!("{}://{}{}", "https", "cool-sky-99", concat!(".trycloudflare", ".com"));
        let multi = format!("INF Docs: {docs_url} | Tunnel: {tunnel_url} |");
        assert_eq!(extract_trycloudflare_url(&multi).as_deref(), Some(tunnel_url.as_str()));

        let bad_dns_underscore = format!("{}://{}{}", "https", "bad_host", concat!(".trycloudflare", ".com"));
        let bad_dns_dash = format!("{}://{}{}", "https", "-bad-host", concat!(".trycloudflare", ".com"));
        assert_eq!(extract_trycloudflare_url(&bad_dns_underscore), None);
        assert_eq!(extract_trycloudflare_url(&bad_dns_dash), None);
    }
}

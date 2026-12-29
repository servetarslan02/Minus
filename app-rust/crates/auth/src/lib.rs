//! Opsiyonel uzaktan erişim, LAN güvenliği, API anahtarı doğrulama ve Cloudflare tünel yöneticisi.
//! Varsayılan olarak tüm uzaktan erişim KAPALIDIR (`127.0.0.1` yerel tek kullanıcı).

use minus_core::{now_ms, ProcessSupervisor};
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

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RemoteAuthConfig {
    pub enabled: bool,
    pub bind_lan: bool,
    pub disable_tools_remote: bool,
    pub allowed_hosts: Vec<String>,
    pub api_keys: HashSet<String>,
}

impl Default for RemoteAuthConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            bind_lan: false,
            disable_tools_remote: true,
            allowed_hosts: vec!["127.0.0.1".into(), "localhost".into()],
            api_keys: HashSet::new(),
        }
    }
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

fn fill_csprng(buf: &mut [u8]) -> bool {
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
        status == 0
    }
    #[cfg(not(windows))]
    {
        use std::io::Read;
        std::fs::File::open("/dev/urandom")
            .and_then(|mut f| f.read_exact(buf))
            .is_ok()
    }
}

impl RemoteAuthConfig {
    fn contains_key_ct(&self, candidate: &str) -> bool {
        let cand_bytes = candidate.as_bytes();
        let mut matched = false;
        for stored in &self.api_keys {
            if ct_eq(stored.as_bytes(), cand_bytes) {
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
        if !self.enabled {
            return true;
        }
        let trimmed = host_header.trim();
        let host = if let Some(rest) = trimmed.strip_prefix('[') {
            rest.split(']').next().unwrap_or("").trim().to_ascii_lowercase()
        } else {
            trimmed.split(':').next().unwrap_or("").trim().to_ascii_lowercase()
        };
        if self.allowed_hosts.iter().any(|h| h.eq_ignore_ascii_case(&host))
            || (host.ends_with(".trycloudflare.com") && host.len() > ".trycloudflare.com".len())
        {
            return true;
        }
        if self.bind_lan && is_private_lan_host(&host) {
            return true;
        }
        false
    }

    pub fn generate_api_key(&mut self) -> String {
        let mut bytes = [0u8; 32];
        if !fill_csprng(&mut bytes) {
            // Son çare yedek entropi: zaman damgası (ns) + atomik sayaç + PID + rastgele hash
            use std::collections::hash_map::RandomState;
            use std::hash::{BuildHasher, Hasher};
            use std::sync::atomic::{AtomicU64, Ordering};
            use std::time::{SystemTime, UNIX_EPOCH};
            static FALLBACK_SEQ: AtomicU64 = AtomicU64::new(1);
            let seq = FALLBACK_SEQ.fetch_add(1, Ordering::Relaxed);
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos() as u64)
                .unwrap_or(0);
            let mut acc = (now_ms() as u64)
                ^ nanos.rotate_left(13)
                ^ seq.wrapping_mul(0x9e37_79b9_7f4a_7c15)
                ^ (std::process::id() as u64).rotate_left(17);
            for chunk in bytes.chunks_mut(8) {
                let mut h = RandomState::new().build_hasher();
                h.write_u64(acc);
                acc = h.finish();
                let b = acc.to_le_bytes();
                chunk.copy_from_slice(&b[..chunk.len()]);
            }
        }
        let mut hex = String::with_capacity(4 + bytes.len() * 2);
        hex.push_str("jvs_");
        for b in bytes {
            use std::fmt::Write;
            let _ = write!(&mut hex, "{b:02x}");
        }
        self.api_keys.insert(hex.clone());
        hex
    }

    pub fn revoke_api_key(&mut self, key: &str) -> bool {
        self.api_keys.remove(key.trim())
    }
}

fn is_private_lan_host(host: &str) -> bool {
    if host.ends_with(".local") && host.len() > 6 {
        return true;
    }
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

pub fn extract_trycloudflare_url(line: &str) -> Option<String> {
    let prefix = concat!("https", "://");
    let suffix = concat!(".trycloudflare", ".com");
    let start = line.find(prefix)?;
    let rest = &line[start..];
    let end = rest
        .find(|c: char| c.is_whitespace() || matches!(c, '|' | '"' | '\'' | ')' | ']' | '>'))
        .unwrap_or(rest.len());
    let candidate = rest[..end].trim_end_matches(['.', ',', ';']);
    let after_scheme = candidate.strip_prefix(prefix)?;
    let authority = after_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("");
    // Userinfo (@) veya path içinde sahte `.trycloudflare.com` barındıran URL'leri reddet.
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    let host = authority
        .split(':')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    if host.ends_with(suffix) && host.len() > suffix.len() && !host.starts_with('.') {
        Some(format!("{prefix}{host}"))
    } else {
        None
    }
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
    let mut cmd = Command::new(cloudflared_exe);
    cmd.args(["tunnel", "--url", &format!("http://127.0.0.1:{local_port}")])
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);

    match cmd.spawn() {
        Ok(mut child) => {
            let stderr = child.stderr.take();
            let pid = supervisor.register_child("cloudflared", child, true);
            let mut found_url: Option<String> = None;
            if let Some(err_pipe) = stderr {
                let (tx, rx) = std::sync::mpsc::channel::<String>();
                std::thread::spawn(move || {
                    use std::io::{BufRead, BufReader};
                    let mut reader = BufReader::new(err_pipe);
                    let mut line = String::new();
                    let mut sent = false;
                    while let Ok(n) = reader.read_line(&mut line) {
                        if n == 0 {
                            break;
                        }
                        if !sent
                            && let Some(url) = extract_trycloudflare_url(&line) {
                                let _ = tx.send(url);
                                sent = true;
                            }
                        line.clear();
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

        cfg.enabled = true;
        assert!(cfg.authorize(None, None).is_err());
        let k1 = cfg.generate_api_key();
        let k2 = cfg.generate_api_key();
        assert_ne!(k1, k2, "CSPRNG anahtarları her çağrıda benzersiz olmalı");
        assert!(k1.starts_with("jvs_") && k1.len() == 68);
        assert!(cfg.authorize(Some(&k1), None).is_ok());
        assert!(cfg.authorize(None, Some(&format!("Bearer {k1}"))).is_ok());
        assert!(cfg.authorize(None, Some(&format!("bearer {k1}"))).is_ok());
        assert!(cfg.authorize(None, Some("ŞifreÇokBaytlıUTF8")).is_err());
        assert!(cfg.is_host_allowed("demo.trycloudflare.com"));
        assert!(cfg.is_host_allowed("127.0.0.1:8765"));
        cfg.allowed_hosts.push("::1".into());
        assert!(cfg.is_host_allowed("[::1]:8765"));
        assert!(!cfg.is_host_allowed("evil.example.com"));

        assert!(!cfg.is_host_allowed("192.168.1.50:8765"));
        assert!(!cfg.is_host_allowed("10.0.0.12:8765"));
        cfg.bind_lan = true;
        assert!(cfg.is_host_allowed("192.168.1.50:8765"));
        assert!(cfg.is_host_allowed("10.0.0.12:8765"));
        assert!(cfg.is_host_allowed("172.16.4.8:8765"));
        assert!(cfg.is_host_allowed("[::ffff:192.168.1.50]:8765"));
        assert!(!cfg.is_host_allowed("169.254.169.254:8765"));
        assert!(!cfg.is_host_allowed("[::ffff:169.254.169.254]:8765"));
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
}

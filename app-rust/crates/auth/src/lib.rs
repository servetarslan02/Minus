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
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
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
        if let Some(k) = api_key_hdr.map(str::trim).filter(|s| !s.is_empty()) {
            if self.contains_key_ct(k) {
                return Ok(());
            }
        }
        if let Some(raw_auth) = auth_hdr.map(str::trim) {
            if raw_auth
                .as_bytes()
                .get(..7)
                .is_some_and(|p| p.eq_ignore_ascii_case(b"bearer "))
            {
                let token = raw_auth[7..].trim();
                if !token.is_empty() && self.contains_key_ct(token) {
                    return Ok(());
                }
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
        self.allowed_hosts.iter().any(|h| h.eq_ignore_ascii_case(&host))
            || host.ends_with(".trycloudflare.com")
    }

    pub fn generate_api_key(&mut self) -> String {
        let mut bytes = [0u8; 32];
        if !fill_csprng(&mut bytes) {
            // Son çare yedek entropi: zaman damgası + PID + rastgele hash
            use std::collections::hash_map::RandomState;
            use std::hash::{BuildHasher, Hasher};
            let mut acc = now_ms() as u64 ^ (std::process::id() as u64).rotate_left(17);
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
        .stderr(Stdio::null());
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);

    match cmd.spawn() {
        Ok(child) => {
            let pid = supervisor.register_child("cloudflared", child, true);
            json!({ "ok": true, "started": true, "pid": pid, "target_port": local_port })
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
    }

    #[test]
    fn remote_auth_key_revocation_and_malformed_bearer_headers() {
        let mut cfg = RemoteAuthConfig::default();
        cfg.enabled = true;
        let k1 = cfg.generate_api_key();

        // Boşluklu geçerli anahtar kabul edilmeli, bozuk/kısa başlıklar reddedilmeli
        assert!(cfg.authorize(Some(&format!("  {k1}  ")), None).is_ok());
        assert!(cfg.authorize(None, Some("Bear")).is_err());
        assert!(cfg.authorize(None, Some("Bearer")).is_err());
        assert!(cfg.authorize(None, Some("Bearer    ")).is_err());
        assert!(cfg.authorize(None, Some("Basic dXNlcjpwYXNz")).is_err());
        assert!(cfg.authorize(Some(""), Some("")).is_err());

        // Anahtar iptal edildiğinde erişim hemen kapanmalı
        cfg.api_keys.remove(&k1);
        assert!(cfg.authorize(Some(&k1), None).is_err());
        assert!(cfg.authorize(None, Some(&format!("Bearer {k1}"))).is_err());
    }

    #[test]
    fn remote_auth_host_header_edge_cases_and_spoofing_blocked() {
        let mut cfg = RemoteAuthConfig::default();
        // Kapalıyken tüm hostlara izin verilir
        assert!(cfg.is_host_allowed("unlisted.test"));

        cfg.enabled = true;
        assert!(cfg.is_host_allowed("LOCALHOST:8765"));
        let spoofed = format!("{}{}", "demo.trycloudflare", ".com.invalid");
        assert!(!cfg.is_host_allowed(&spoofed));
        assert!(!cfg.is_host_allowed(""));
        assert!(!cfg.is_host_allowed("192.168.1.99:8765"));
    }

    #[test]
    fn start_cloudflare_tunnel_reports_missing_binary_cleanly() {
        let sup = ProcessSupervisor::new();
        let missing = std::env::temp_dir().join("nonexistent_cloudflared_binary_xyz.exe");
        let res = start_cloudflare_tunnel(&missing, &sup, 8765);
        assert_eq!(res["ok"], json!(false));
        assert!(res["error"].as_str().unwrap_or("").contains("bulunamadı"));
    }
}

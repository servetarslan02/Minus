//! Port çakışma tespiti, RAII PID kilidi, `self_kill_guard` ve dürüst ilerleme fazları.
//! Dış crate bağımlılığı yoktur; tamamen standart kütüphane ile çalışır.

use std::{
    collections::BTreeSet,
    fs,
    net::TcpListener,
    path::{Path, PathBuf},
    process::Command,
};

/// Tarayıcıların güvenlik nedeniyle engellediği bilinen loopback portları.
pub fn is_browser_restricted_port(port: u16) -> bool {
    matches!(
        port,
        1 | 7 | 9 | 11 | 13 | 15 | 17 | 19 | 20 | 21 | 22 | 23 | 25 | 37 | 42 | 43 | 53 | 69 | 77
            | 79 | 87 | 95 | 101..=104 | 109..=111 | 113 | 115 | 117 | 119 | 123 | 135 | 137
            | 139 | 143 | 161 | 179 | 389 | 427 | 465 | 512..=515 | 526 | 530..=532 | 540
            | 548 | 554 | 556 | 563 | 587 | 601 | 636 | 989 | 990 | 993 | 995 | 1719 | 1720
            | 1723 | 2049 | 3659 | 4045 | 5060 | 5061 | 6000 | 6566 | 6665..=6669 | 6697
            | 10080
    )
}

/// Tercih edilen porttan başlayarak `span` aralığında boş ve tarayıcı-güvenli loopback portu bulur.
pub fn find_available_port(preferred: u16, span: u16) -> Option<u16> {
    let max_offset = span.max(1);
    for offset in 0..max_offset {
        let Some(candidate) = preferred.checked_add(offset) else {
            break;
        };
        if candidate < 1024 || is_browser_restricted_port(candidate) {
            continue;
        }
        if TcpListener::bind(("127.0.0.1", candidate)).is_ok() {
            return Some(candidate);
        }
    }
    None
}

/// Windows üzerinde belirtilen TCP portunu `LISTENING` durumunda tutan PID'i bulur.
pub fn find_blocking_pid_windows(port: u16) -> Option<u32> {
    let mut cmd = Command::new("netstat");
    cmd.args(["-ano", "-p", "TCP"]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    parse_netstat_listening_pid(&text, port)
}

pub fn parse_netstat_listening_pid(netstat_out: &str, port: u16) -> Option<u32> {
    let suffix = format!(":{port}");
    for line in netstat_out.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() < 5 {
            continue;
        }
        let proto = parts[0];
        let local = parts[1];
        let state = parts[3];
        let pid_str = parts[4];
        let is_listening = state.eq_ignore_ascii_case("LISTENING")
            || state.eq_ignore_ascii_case("DINLIYOR")
            || state.eq_ignore_ascii_case("DİNLİYOR");
        if proto.eq_ignore_ascii_case("TCP") && is_listening && local.ends_with(&suffix)
        {
            if let Ok(pid) = pid_str.parse::<u32>() {
                return Some(pid);
            }
        }
    }
    None
}

/// Tek süreç kilidi sağlayan RAII PID dosyası.
pub struct PidLock {
    path: PathBuf,
    pid: u32,
}

impl PidLock {
    pub fn acquire(path: &Path) -> Result<Self, String> {
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let current_pid = std::process::id();
        if let Ok(existing) = fs::read_to_string(path) {
            if let Ok(old_pid) = existing.trim().parse::<u32>() {
                if old_pid != current_pid && is_pid_alive_windows(old_pid) {
                    return Err(format!(
                        "Uygulama zaten çalışıyor olabilir (PID: {old_pid}, kilit: {})",
                        path.display()
                    ));
                }
            }
        }
        fs::write(path, format!("{current_pid}\n"))
            .map_err(|e| format!("PID dosyası yazılamadı ({}): {e}", path.display()))?;
        Ok(Self {
            path: path.to_path_buf(),
            pid: current_pid,
        })
    }

    pub fn pid(&self) -> u32 {
        self.pid
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for PidLock {
    fn drop(&mut self) {
        if let Ok(raw) = fs::read_to_string(&self.path) {
            if raw.trim().parse::<u32>().ok() == Some(self.pid) {
                let _ = fs::remove_file(&self.path);
            }
        }
    }
}

#[cfg(windows)]
fn is_pid_alive_windows(pid: u32) -> bool {
    use std::os::windows::process::CommandExt;
    let filter = format!("PID eq {pid}");
    let Ok(out) = Command::new("tasklist")
        .args(["/FI", &filter, "/NH"])
        .creation_flags(0x0800_0000)
        .output()
    else {
        return false;
    };
    let text = String::from_utf8_lossy(&out.stdout);
    let pid_str = pid.to_string();
    text.lines()
        .any(|line| line.split_whitespace().any(|tok| tok == pid_str))
}

#[cfg(not(windows))]
fn is_pid_alive_windows(_pid: u32) -> bool {
    false
}

/// Ajan kabuk komutlarının Jarvis'i veya bağlı motor süreçlerini öldürmesini engeller.
#[derive(Clone, Debug)]
pub struct SelfKillGuard {
    protected_pids: BTreeSet<u32>,
}

impl SelfKillGuard {
    pub fn new() -> Self {
        let mut protected_pids = BTreeSet::new();
        protected_pids.insert(std::process::id());
        Self { protected_pids }
    }

    pub fn protect_pid(&mut self, pid: u32) {
        if pid > 0 {
            self.protected_pids.insert(pid);
        }
    }

    pub fn unprotect_pid(&mut self, pid: u32) {
        if pid != std::process::id() {
            self.protected_pids.remove(&pid);
        }
    }

    pub fn is_protected_pid(&self, pid: u32) -> bool {
        self.protected_pids.contains(&pid)
    }

    /// Komut satırının korumalı süreç adını veya PID'ini hedef alıp almadığını denetler.
    pub fn check_shell_command(&self, command: &str) -> Result<(), String> {
        let lower = command.to_lowercase();
        let has_kill_token = lower
            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'))
            .any(|tok| {
                matches!(
                    tok,
                    "taskkill" | "stop-process" | "spps" | "kill" | "kill-process" | "terminate"
                )
            });
        let kill_verb = has_kill_token
            || (lower.contains("wmic") && lower.contains("delete"));
        if !kill_verb {
            return Ok(());
        }

        const PROTECTED_IMAGES: &[&str] = &[
            "minus",
            "minus",
            "llama-server",
            "whisper-server",
            "audiocpp_server",
            "qwen4-hiz-rust",
            "strata",
        ];
        for img in PROTECTED_IMAGES {
            if lower.contains(img) {
                return Err(format!(
                    "Engellendi (`self_kill_guard`): '{img}' korumalı sistem sürecidir."
                ));
            }
        }

        for pid in &self.protected_pids {
            let pid_str = pid.to_string();
            if lower
                .split(|c: char| !c.is_ascii_digit())
                .any(|tok| tok == pid_str)
            {
                return Err(format!(
                    "Engellendi (`self_kill_guard`): PID {pid} korumalı sistem sürecidir."
                ));
            }
        }
        Ok(())
    }
}

impl Default for SelfKillGuard {
    fn default() -> Self {
        Self::new()
    }
}

/// Bilinmeyen toplam bayt durumunda sahte `%` üretmeyen dürüst ilerleme yapısı.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProgressPhase {
    Indeterminate {
        phase: String,
        detail: Option<String>,
    },
    Known {
        phase: String,
        current: u64,
        total: u64,
    },
}

impl ProgressPhase {
    pub fn percent(&self) -> Option<u8> {
        match self {
            ProgressPhase::Indeterminate { .. } => None,
            ProgressPhase::Known { current, total, .. } if *total > 0 => {
                let pct = ((*current as f64 / *total as f64) * 100.0).clamp(0.0, 100.0);
                Some(pct.round() as u8)
            }
            ProgressPhase::Known { .. } => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn port_selection_skips_restricted() {
        assert!(is_browser_restricted_port(6000));
        assert!(!is_browser_restricted_port(8765));
        let p = find_available_port(19850, 20).expect("boş port bulunamadı");
        assert!(p >= 19850 && p < 19870);
    }

    #[test]
    fn parse_netstat_extracts_listening_pid() {
        let sample = "  Proto  Local Address          Foreign Address        State           PID\n\
                      TCP    127.0.0.1:8765         0.0.0.0:0              LISTENING       12345\n\
                      TCP    127.0.0.1:8765         127.0.0.1:50000        ESTABLISHED     99999\n";
        assert_eq!(parse_netstat_listening_pid(sample, 8765), Some(12345));
        assert_eq!(parse_netstat_listening_pid(sample, 9999), None);
    }

    #[test]
    fn pid_lock_creates_and_cleans_up() {
        let tmp = std::env::temp_dir().join(format!("jarvis_pid_lock_{}.pid", std::process::id()));
        let _ = fs::remove_file(&tmp);
        {
            let lock = PidLock::acquire(&tmp).expect("PID kilidi alınamadı");
            assert_eq!(lock.pid(), std::process::id());
            assert!(tmp.exists());
        }
        assert!(!tmp.exists(), "Drop sonrası PID dosyası silinmeli");
    }

    #[test]
    fn self_kill_guard_blocks_protected_targets() {
        let mut guard = SelfKillGuard::new();
        guard.protect_pid(4242);
        assert!(guard.check_shell_command("dir C:\\Users").is_ok());
        assert!(guard.check_shell_command("taskkill /F /IM llama-server.exe").is_err());
        assert!(guard.check_shell_command("Stop-Process -Id 4242 -Force").is_err());
        assert!(guard.check_shell_command("spps -Name strata").is_err());
        assert!(guard.check_shell_command("wmic process where name='qwen4-hiz-rust.exe' delete").is_err());
        assert!(guard.check_shell_command("taskkill /PID 7777 /F").is_ok());
    }

    #[test]
    fn parse_netstat_supports_turkish_listening_state() {
        let tr_sample = "  TCP    127.0.0.1:18081        0.0.0.0:0              DİNLİYOR       54321\n";
        assert_eq!(parse_netstat_listening_pid(tr_sample, 18081), Some(54321));
    }

    #[test]
    fn progress_phase_never_fakes_percent() {
        let ind = ProgressPhase::Indeterminate {
            phase: "İndiriliyor".into(),
            detail: None,
        };
        assert_eq!(ind.percent(), None);
        let known = ProgressPhase::Known {
            phase: "İndiriliyor".into(),
            current: 25,
            total: 100,
        };
        assert_eq!(known.percent(), Some(25));
    }
}

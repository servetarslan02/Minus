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

#[cfg(windows)]
fn find_blocking_pid_iphlpapi(port: u16) -> Option<Option<u32>> {
    use std::ffi::c_void;
    use std::sync::OnceLock;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct MibTcpRowOwnerPid {
        dw_state: u32,
        dw_local_addr: u32,
        dw_local_port: u32,
        dw_remote_addr: u32,
        dw_remote_port: u32,
        dw_owning_pid: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct MibTcp6RowOwnerPid {
        uc_local_addr: [u8; 16],
        dw_local_scope_id: u32,
        dw_local_port: u32,
        uc_remote_addr: [u8; 16],
        dw_remote_scope_id: u32,
        dw_remote_port: u32,
        dw_state: u32,
        dw_owning_pid: u32,
    }

    type GetExtendedTcpTableFn = unsafe extern "system" fn(
        p_tcp_table: *mut c_void,
        pdw_size: *mut u32,
        b_order: i32,
        ul_af: u32,
        table_class: u32,
        reserved: u32,
    ) -> u32;

    unsafe extern "system" {
        fn LoadLibraryA(lp_lib_file_name: *const u8) -> *mut c_void;
        fn GetProcAddress(h_module: *mut c_void, lp_proc_name: *const u8) -> *mut c_void;
    }

    static FN_CELL: OnceLock<Option<GetExtendedTcpTableFn>> = OnceLock::new();
    let func = (*FN_CELL.get_or_init(|| unsafe {
        let h = LoadLibraryA(c"iphlpapi.dll".as_ptr().cast::<u8>());
        if h.is_null() {
            return None;
        }
        let p = GetProcAddress(h, c"GetExtendedTcpTable".as_ptr().cast::<u8>());
        if p.is_null() {
            return None;
        }
        Some(std::mem::transmute::<*mut c_void, GetExtendedTcpTableFn>(p))
    }))?;

    const AF_INET: u32 = 2;
    const AF_INET6: u32 = 23;
    const TCP_TABLE_OWNER_PID_LISTENER: u32 = 3;
    const ERROR_INSUFFICIENT_BUFFER: u32 = 122;

    let query_table = |af: u32| -> Option<Vec<u8>> {
        let mut size: u32 = 0;
        let rc = unsafe {
            func(
                std::ptr::null_mut(),
                &mut size,
                0,
                af,
                TCP_TABLE_OWNER_PID_LISTENER,
                0,
            )
        };
        if rc != ERROR_INSUFFICIENT_BUFFER || size < 4 {
            return Some(Vec::new());
        }
        let mut slack = 256usize;
        for _ in 0..2 {
            let mut buf = vec![0u8; size as usize + slack];
            let mut buf_size = buf.len() as u32;
            let rc2 = unsafe {
                func(
                    buf.as_mut_ptr() as *mut c_void,
                    &mut buf_size,
                    0,
                    af,
                    TCP_TABLE_OWNER_PID_LISTENER,
                    0,
                )
            };
            if rc2 == 0 {
                return Some(buf);
            }
            if rc2 != ERROR_INSUFFICIENT_BUFFER {
                return None;
            }
            size = buf_size;
            slack *= 4;
        }
        None
    };

    // Önce IPv4 (AF_INET) tara
    let buf4 = query_table(AF_INET)?;
    if buf4.len() >= 4 {
        let count = u32::from_ne_bytes([buf4[0], buf4[1], buf4[2], buf4[3]]) as usize;
        let row_size = std::mem::size_of::<MibTcpRowOwnerPid>();
        if 4usize.saturating_add(count.saturating_mul(row_size)) > buf4.len() {
            return None;
        }
        for i in 0..count {
            let row = unsafe {
                std::ptr::read_unaligned(
                    buf4.as_ptr().add(4 + i * row_size) as *const MibTcpRowOwnerPid
                )
            };
            let local_port = u16::from_be((row.dw_local_port & 0xFFFF) as u16);
            if local_port == port && row.dw_owning_pid != 0 {
                return Some(Some(row.dw_owning_pid));
            }
        }
    }

    // Ardından IPv6 (AF_INET6) tara ([::]:port dinleyicilerini kaçırma)
    let buf6 = query_table(AF_INET6)?;
    if buf6.len() >= 4 {
        let count = u32::from_ne_bytes([buf6[0], buf6[1], buf6[2], buf6[3]]) as usize;
        let row_size = std::mem::size_of::<MibTcp6RowOwnerPid>();
        if 4usize.saturating_add(count.saturating_mul(row_size)) > buf6.len() {
            return None;
        }
        for i in 0..count {
            let row = unsafe {
                std::ptr::read_unaligned(
                    buf6.as_ptr().add(4 + i * row_size) as *const MibTcp6RowOwnerPid
                )
            };
            let local_port = u16::from_be((row.dw_local_port & 0xFFFF) as u16);
            if local_port == port && row.dw_owning_pid != 0 {
                return Some(Some(row.dw_owning_pid));
            }
        }
    }
    Some(None)
}

/// Windows üzerinde belirtilen TCP portunu `LISTENING` durumunda tutan PID'i bulur.
pub fn find_blocking_pid_windows(port: u16) -> Option<u32> {
    #[cfg(windows)]
    if let Some(res) = find_blocking_pid_iphlpapi(port) {
        return res;
    }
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
        if proto.eq_ignore_ascii_case("TCP")
            && is_listening
            && local.ends_with(&suffix)
            && let Ok(pid) = pid_str.parse::<u32>()
        {
            return Some(pid);
        }
    }
    None
}

/// Tek süreç kilidi sağlayan RAII PID dosyası.
/// Windows üzerinde çekirdek düzeyi `LockFileEx` (exclusive, non-blocking) kullanır:
/// süreç çökse veya elektrik kesilse bile işletim sistemi kilidi anında serbest bırakır;
/// PID yeniden kullanımı (PID reuse) kaynaklı yanlış pozitif oluşmaz.
pub struct PidLock {
    path: PathBuf,
    pid: u32,
    #[cfg(windows)]
    _file: Option<fs::File>,
}

#[cfg(windows)]
fn lock_file_exclusive_nonblocking(file: &fs::File) -> bool {
    use std::ffi::c_void;
    use std::os::windows::io::AsRawHandle;

    const LOCKFILE_FAIL_IMMEDIATELY: u32 = 0x0000_0001;
    const LOCKFILE_EXCLUSIVE_LOCK: u32 = 0x0000_0002;

    #[repr(C)]
    struct Overlapped {
        internal: usize,
        internal_high: usize,
        offset: u32,
        offset_high: u32,
        h_event: *mut c_void,
    }

    unsafe extern "system" {
        fn LockFileEx(
            h_file: *mut c_void,
            dw_flags: u32,
            dw_reserved: u32,
            n_number_of_bytes_to_lock_low: u32,
            n_number_of_bytes_to_lock_high: u32,
            lp_overlapped: *mut Overlapped,
        ) -> i32;
    }

    let mut ov = Overlapped {
        internal: 0,
        internal_high: 0,
        offset: 0,
        offset_high: 0,
        h_event: std::ptr::null_mut(),
    };
    unsafe {
        LockFileEx(
            file.as_raw_handle(),
            LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY,
            0,
            u32::MAX,
            u32::MAX,
            &mut ov,
        ) != 0
    }
}

impl PidLock {
    pub fn acquire(path: &Path) -> Result<Self, String> {
        use std::io::{Seek, SeekFrom, Write};
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let current_pid = std::process::id();

        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            const FILE_SHARE_READ: u32 = 0x0000_0001;
            const FILE_SHARE_WRITE: u32 = 0x0000_0002;
            const FILE_SHARE_DELETE: u32 = 0x0000_0004;

            let mut file = fs::OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
                .open(path)
                .map_err(|e| format!("PID dosyası açılamadı ({}): {e}", path.display()))?;

            if !lock_file_exclusive_nonblocking(&file) {
                let owner = fs::read_to_string(path)
                    .ok()
                    .and_then(|s| s.trim().parse::<u32>().ok())
                    .map(|p| format!("PID: {p}"))
                    .unwrap_or_else(|| "başka bir süreç".to_string());
                return Err(format!(
                    "Uygulama zaten çalışıyor ({owner}, kilit: {})",
                    path.display()
                ));
            }

            let _ = file.set_len(0);
            let _ = file.seek(SeekFrom::Start(0));
            writeln!(file, "{current_pid}")
                .map_err(|e| format!("PID dosyası yazılamadı ({}): {e}", path.display()))?;
            let _ = file.flush();
            Ok(Self {
                path: path.to_path_buf(),
                pid: current_pid,
                _file: Some(file),
            })
        }

        #[cfg(not(windows))]
        {
            for _ in 0..3 {
                match fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(path)
                {
                    Ok(mut f) => {
                        writeln!(f, "{current_pid}")
                            .map_err(|e| format!("PID dosyası yazılamadı ({}): {e}", path.display()))?;
                        return Ok(Self {
                            path: path.to_path_buf(),
                            pid: current_pid,
                        });
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                        if let Ok(existing) = fs::read_to_string(path)
                            && let Ok(old_pid) = existing.trim().parse::<u32>()
                        {
                            if old_pid == current_pid {
                                return Ok(Self {
                                    path: path.to_path_buf(),
                                    pid: current_pid,
                                });
                            }
                            if is_pid_alive_windows(old_pid) {
                                return Err(format!(
                                    "Uygulama zaten çalışıyor olabilir (PID: {old_pid}, kilit: {})",
                                    path.display()
                                ));
                            }
                        }
                        let _ = fs::remove_file(path);
                    }
                    Err(e) => {
                        return Err(format!("PID dosyası oluşturulamadı ({}): {e}", path.display()));
                    }
                }
            }
            Err(format!(
                "PID kilidi eşzamanlı çakışma nedeniyle alınamadı ({})",
                path.display()
            ))
        }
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
        #[cfg(windows)]
        {
            // Önce dosya tanıtıcısını kapat (çekirdek kilidi serbest kalsın), sonra sil
            self._file.take();
        }
        if let Ok(raw) = fs::read_to_string(&self.path)
            && raw.trim().parse::<u32>().ok() == Some(self.pid)
        {
            let _ = fs::remove_file(&self.path);
        }
    }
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
    /// PowerShell backtick, tırnak birleştirme, Türkçe `İ`, `-EncodedCommand` ve `FromBase64String` gizlemelerine dayanıklıdır.
    pub fn check_shell_command(&self, command: &str) -> Result<(), String> {
        self.check_normalized_command(command)?;
        for decoded in extract_encoded_powershell_payloads(command) {
            self.check_normalized_command(&decoded)?;
        }
        Ok(())
    }

    fn check_normalized_command(&self, command: &str) -> Result<(), String> {
        let normalized = normalize_shell_for_guard(command);
        let has_kill_token = normalized
            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'))
            .any(|tok| {
                matches!(
                    tok,
                    "taskkill"
                        | "tskill"
                        | "pskill"
                        | "stop-process"
                        | "spps"
                        | "kill"
                        | "kill-process"
                        | "pkill"
                        | "killall"
                        | "terminate"
                )
            });
        let kill_verb = has_kill_token
            || (normalized.contains("wmic") && normalized.contains("delete"))
            || normalized.contains("remove-ciminstance");
        if !kill_verb {
            return Ok(());
        }

        const PROTECTED_IMAGES: &[&str] = &[
            "minus",
            "llama-server",
            "whisper-server",
            "audiocpp_server",
            "audiocpp-server",
            "qwen4-hiz-rust",
            "strata",
            "docker-agent",
            "cloudflared",
            "embed-server",
        ];
        for img in PROTECTED_IMAGES {
            if normalized.contains(img) {
                return Err(format!(
                    "Engellendi (`self_kill_guard`): '{img}' korumalı sistem sürecidir."
                ));
            }
        }

        for pid in &self.protected_pids {
            let pid_str = pid.to_string();
            if normalized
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

/// PowerShell backtick (`` ` ``), cmd caret (`^`), tırnak/birleştirme (`'task'+'kill'`) ve
/// Türkçe `İ` birleştirme noktasını (`\u{307}`) temizleyerek tutarlı küçük harfe indirger.
fn normalize_shell_for_guard(command: &str) -> String {
    let folded: String = command
        .to_lowercase()
        .chars()
        .filter(|&c| c != '\u{307}' && c != '`' && c != '^' && c != '\0')
        .collect();
    // 'task'+'kill' veya "mi" + "nus" gibi tırnaklı string birleştirmelerini çöz
    let mut out = String::with_capacity(folded.len());
    let chars: Vec<char> = folded.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '\'' || c == '"' {
            // Tırnak sonrası opsiyonel boşluk + '+' + opsiyonel boşluk + tırnak varsa hepsini atla
            let mut j = i + 1;
            while j < chars.len() && chars[j].is_ascii_whitespace() {
                j += 1;
            }
            if j < chars.len() && chars[j] == '+' {
                j += 1;
                while j < chars.len() && chars[j].is_ascii_whitespace() {
                    j += 1;
                }
                if j < chars.len() && (chars[j] == '\'' || chars[j] == '"') {
                    i = j + 1;
                    continue;
                }
            }
            // Yalnız tırnak: atla (task""kill gibi kaçışları da birleştirir)
            i += 1;
            continue;
        }
        out.push(c);
        i += 1;
    }
    out
}

fn decode_ps_base64_text(b64: &str) -> Option<String> {
    let bytes = decode_base64_std(b64)?;
    if bytes.len() >= 2 && bytes.len().is_multiple_of(2) {
        let u16s: Vec<u16> = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&c| u16::from_le_bytes(c))
            .collect();
        if let Ok(s) = String::from_utf16(&u16s) {
            // UTF-16LE metinde ASCII karakterlerin çoğunlukla yüksek baytı 0'dır
            let ascii_ratio = s.chars().filter(|c| c.is_ascii()).count();
            if ascii_ratio * 2 >= s.chars().count() {
                return Some(s);
            }
        }
    }
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// `powershell -EncodedCommand <b64>` / `-enc <b64>` / `FromBase64String('<b64>')` yüklerini çözer.
fn extract_encoded_powershell_payloads(command: &str) -> Vec<String> {
    let mut out = Vec::new();
    let tokens: Vec<&str> = command.split_whitespace().collect();
    for (idx, tok) in tokens.iter().enumerate() {
        let clean = tok
            .trim_matches(['\'', '"'])
            .to_ascii_lowercase()
            .replace('`', "");
        let is_enc_flag = matches!(
            clean.as_str(),
            "-e" | "-ec"
                | "-en"
                | "-enc"
                | "-enco"
                | "-encod"
                | "-encode"
                | "-encoded"
                | "-encodedc"
                | "-encodedco"
                | "-encodedcom"
                | "-encodedcomm"
                | "-encodedcomma"
                | "-encodedcomman"
                | "-encodedcommand"
                | "/e"
                | "/enc"
                | "/encodedcommand"
        );
        if is_enc_flag
            && let Some(b64_raw) = tokens.get(idx + 1)
        {
            let b64 = b64_raw.trim_matches(['\'', '"', ';']);
            if let Some(decoded) = decode_ps_base64_text(b64) {
                out.push(decoded);
            }
        }
    }

    // Satır içi `[Convert]::FromBase64String('...')` çağrılarını da yakala
    let lower = command.to_ascii_lowercase();
    let needle = "frombase64string(";
    let mut search_from = 0usize;
    while let Some(pos) = lower[search_from..].find(needle) {
        let start = search_from + pos + needle.len();
        if let Some(end_rel) = command[start..].find(')') {
            let arg = command[start..start + end_rel].trim().trim_matches(['\'', '"']);
            if let Some(decoded) = decode_ps_base64_text(arg) {
                out.push(decoded);
            }
            search_from = start + end_rel + 1;
        } else {
            break;
        }
    }
    out
}

fn decode_base64_std(input: &str) -> Option<Vec<u8>> {
    let mut vals = Vec::with_capacity(input.len());
    for b in input.bytes() {
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' | b'\r' | b'\n' | b' ' => continue,
            _ => return None,
        };
        vals.push(v);
    }
    if vals.is_empty() {
        return None;
    }
    let mut out = Vec::with_capacity((vals.len() * 3) / 4);
    let mut i = 0;
    while i + 1 < vals.len() {
        let a = vals[i];
        let b = vals[i + 1];
        out.push((a << 2) | (b >> 4));
        if i + 2 < vals.len() {
            let c = vals[i + 2];
            out.push((b << 4) | (c >> 2));
            if i + 3 < vals.len() {
                let d = vals[i + 3];
                out.push((c << 6) | d);
            }
        }
        i += 4;
    }
    Some(out)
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
        assert!((19850..19870).contains(&p));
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

        // P0-2 regresyon: backtick, tırnak birleştirme, caret, Türkçe İ ve -EncodedCommand bypass'ları
        assert!(guard.check_shell_command("ta`skkill /F /IM mi`nus.exe").is_err());
        assert!(guard.check_shell_command("& ('task'+'kill') /F /IM ('mi'+'nus.exe')").is_err());
        assert!(guard.check_shell_command("task^kill /F /IM llama^-server.exe").is_err());
        assert!(guard.check_shell_command("KİLL -Id 4242").is_err());
        assert!(guard.check_shell_command("tskill minus").is_err());
        assert!(guard.check_shell_command("taskkill /F /IM docker-agent.exe").is_err());
        assert!(guard.check_shell_command("Stop-Process -Name cloudflared -Force").is_err());

        // UTF-16LE Base64: "Stop-Process -Name Minus -Force"
        let malicious_b64 = "UwB0AG8AcAAtAFAAcgBvAGMAZQBzAHMAIAAtAE4AYQBtAGUAIABNAGkAbgB1AHMAIAAtAEYAbwByAGMAZQAA";
        assert!(guard
            .check_shell_command(&format!("powershell -EncodedCommand {malicious_b64}"))
            .is_err());
        // UTF-16LE Base64: "Get-Date" (zararsız komut -> yanlış pozitif olmamalı)
        let benign_b64 = "RwBlAHQALQBEAGEAdABlAA==";
        assert!(guard
            .check_shell_command(&format!("powershell -enc {benign_b64}"))
            .is_ok());
        // Satır içi FromBase64String('...') | iex bypass testi (UTF-8: "Stop-Process -Name Minus -Force")
        let utf8_b64 = "U3RvcC1Qcm9jZXNzIC1OYW1lIE1pbnVzIC1Gb3JjZQ==";
        assert!(guard
            .check_shell_command(&format!(
                "[Text.Encoding]::UTF8.GetString([Convert]::FromBase64String('{utf8_b64}')) | iex"
            ))
            .is_err());
    }

    #[test]
    fn pid_lock_reclaims_stale_pid_and_enforces_kernel_exclusivity() {
        let tmp = std::env::temp_dir().join(format!("jarvis_pid_stale_{}.pid", std::process::id()));
        let _ = fs::remove_file(&tmp);
        fs::write(&tmp, "9999999\n").unwrap();
        let lock = PidLock::acquire(&tmp).expect("bayat PID kilidi devralınmalı");
        assert_eq!(lock.pid(), std::process::id());
        // Kilit tutulurken ikinci alma girişimi çekirdek düzeyi LockFileEx ile reddedilmeli
        #[cfg(windows)]
        assert!(
            PidLock::acquire(&tmp).is_err(),
            "Aktif LockFileEx kilidi ikinci edinimi engellemeli"
        );
        drop(lock);
        assert!(!tmp.exists());
        // Drop sonrası yeniden alınabilmeli
        let lock2 = PidLock::acquire(&tmp).expect("Drop sonrası kilit yeniden alınabilmeli");
        drop(lock2);
        assert!(!tmp.exists());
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

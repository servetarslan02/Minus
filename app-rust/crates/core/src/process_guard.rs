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

/// Belirtilen portun hem IPv4 (`127.0.0.1`) hem IPv6 (`[::1]`) loopback üzerinde boş olup olmadığını kontrol eder.
/// IPv6 desteklemeyen ortamlarda (`AddrNotAvailable` vb.) yalnızca IPv4 sonucu esas alınır.
fn is_loopback_port_available(candidate: u16) -> bool {
    if TcpListener::bind(("127.0.0.1", candidate)).is_err() {
        return false;
    }
    match TcpListener::bind(("::1", candidate)) {
        Ok(_) => true,
        Err(e) => !matches!(
            e.kind(),
            std::io::ErrorKind::AddrInUse | std::io::ErrorKind::PermissionDenied
        ),
    }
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
        if is_loopback_port_available(candidate) {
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

    const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x0000_0800;

    unsafe extern "system" {
        fn LoadLibraryExA(
            lp_lib_file_name: *const u8,
            h_file: *mut c_void,
            dw_flags: u32,
        ) -> *mut c_void;
        fn GetProcAddress(h_module: *mut c_void, lp_proc_name: *const u8) -> *mut c_void;
    }

    static FN_CELL: OnceLock<Option<GetExtendedTcpTableFn>> = OnceLock::new();
    let func = (*FN_CELL.get_or_init(|| unsafe {
        let h = LoadLibraryExA(
            c"iphlpapi.dll".as_ptr().cast::<u8>(),
            std::ptr::null_mut(),
            LOAD_LIBRARY_SEARCH_SYSTEM32,
        );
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
        let mut needed = match classify_iphlpapi_probe(rc, size) {
            TcpTableProbe::Empty => return Some(Vec::new()),
            TcpTableProbe::NeedBuffer(n) => n,
            TcpTableProbe::Error => return None,
        };
        let mut slack = 256usize;
        for _ in 0..2 {
            let alloc_len = needed.saturating_add(slack);
            let mut buf_size = u32::try_from(alloc_len).ok()?;
            let mut buf = vec![0u8; alloc_len];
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
            needed = buf_size as usize;
            slack = slack.saturating_mul(4);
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
            let offset = 4usize.checked_add(i.checked_mul(row_size)?)?;
            let row = unsafe {
                std::ptr::read_unaligned(
                    buf4.as_ptr().add(offset) as *const MibTcpRowOwnerPid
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
            let offset = 4usize.checked_add(i.checked_mul(row_size)?)?;
            let row = unsafe {
                std::ptr::read_unaligned(
                    buf6.as_ptr().add(offset) as *const MibTcp6RowOwnerPid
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TcpTableProbe {
    Empty,
    NeedBuffer(usize),
    Error,
}

/// `GetExtendedTcpTable` ilk boyut sorgusu sonucunu sınıflandırır.
/// Hata kodlarını asla "tablo boş" sanmaz; fallback tetiklenmesi için `Error` döner.
fn classify_iphlpapi_probe(rc: u32, size: u32) -> TcpTableProbe {
    const NO_ERROR: u32 = 0;
    const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
    const ERROR_NO_DATA: u32 = 232;
    match rc {
        NO_ERROR | ERROR_NO_DATA => TcpTableProbe::Empty,
        ERROR_INSUFFICIENT_BUFFER if size >= 4 => TcpTableProbe::NeedBuffer(size as usize),
        _ => TcpTableProbe::Error,
    }
}

/// Ham `netstat` çıktısını UTF-8 veya Türkçe Windows OEM (CP857 / CP1254) kod sayfasından çözer.
pub fn decode_netstat_bytes(bytes: &[u8]) -> String {
    if let Ok(utf8) = std::str::from_utf8(bytes) {
        return utf8.to_string();
    }
    #[cfg(windows)]
    if let Some(decoded) = decode_windows_oem_bytes(bytes) {
        return decoded;
    }
    decode_turkish_oem_bytes(bytes)
}

#[cfg(windows)]
fn decode_windows_oem_bytes(bytes: &[u8]) -> Option<String> {
    const CP_OEMCP: u32 = 1;
    unsafe extern "system" {
        fn MultiByteToWideChar(
            code_page: u32,
            dw_flags: u32,
            lp_multi_byte_str: *const u8,
            cb_multi_byte: i32,
            lp_wide_char_str: *mut u16,
            cch_wide_char: i32,
        ) -> i32;
    }
    let len = i32::try_from(bytes.len()).ok()?;
    if len == 0 {
        return Some(String::new());
    }
    let needed = unsafe {
        MultiByteToWideChar(CP_OEMCP, 0, bytes.as_ptr(), len, std::ptr::null_mut(), 0)
    };
    if needed <= 0 {
        return None;
    }
    let mut wide = vec![0u16; needed as usize];
    let written = unsafe {
        MultiByteToWideChar(
            CP_OEMCP,
            0,
            bytes.as_ptr(),
            len,
            wide.as_mut_ptr(),
            needed,
        )
    };
    if written <= 0 {
        return None;
    }
    Some(String::from_utf16_lossy(&wide[..written as usize]))
}

/// UTF-8 olmayan Türkçe CP857 / CP1254 baytlarını Unicode'a dönüştürür (platform bağımsız fallback).
fn decode_turkish_oem_bytes(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    for &b in bytes {
        if b < 0x80 {
            out.push(b as char);
        } else {
            let ch = match b {
                0x98 => 'İ',
                0x8D => 'ı',
                0x9E => 'Ş',
                0x9F => 'ş',
                0xA6 => 'Ğ',
                0xA7 => 'ğ',
                0x80 => 'Ç',
                0x87 => 'ç',
                0x99 => 'Ö',
                0x94 => 'ö',
                0x9A => 'Ü',
                0x81 => 'ü',
                0xDD => 'İ',
                0xFD => 'ı',
                0xDE => 'Ş',
                0xFE => 'ş',
                0xD0 => 'Ğ',
                0xF0 => 'ğ',
                0xC7 => 'Ç',
                0xE7 => 'ç',
                0xD6 => 'Ö',
                0xF6 => 'ö',
                0xDC => 'Ü',
                0xFC => 'ü',
                _ => '\u{FFFD}',
            };
            out.push(ch);
        }
    }
    out
}

fn normalize_netstat_state(state: &str) -> String {
    let mut out = String::with_capacity(state.len());
    for ch in state.chars() {
        match ch {
            '\u{0307}' => {}
            'İ' | 'I' | 'ı' | 'i' => out.push('i'),
            c => {
                for lc in c.to_lowercase() {
                    if lc != '\u{0307}' {
                        out.push(lc);
                    }
                }
            }
        }
    }
    out
}

/// Windows üzerinde belirtilen TCP portunu `LISTENING` durumunda tutan PID'i bulur.
pub fn find_blocking_pid_windows(port: u16) -> Option<u32> {
    #[cfg(windows)]
    if let Some(res) = find_blocking_pid_iphlpapi(port) {
        return res;
    }
    #[cfg(windows)]
    let netstat_bin = {
        let sys_root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_string());
        let abs = std::path::PathBuf::from(sys_root).join("System32").join("netstat.exe");
        if abs.is_file() { abs } else { std::path::PathBuf::from("netstat.exe") }
    };
    #[cfg(not(windows))]
    let netstat_bin = std::path::PathBuf::from("netstat");
    let mut cmd = Command::new(netstat_bin);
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
    parse_netstat_listening_pid_bytes(&out.stdout, port)
}

/// Ham `netstat` stdout baytlarından (UTF-8, Windows OEM/CP857 veya CP1254) `LISTENING`/`DİNLİYOR` PID'ini çıkarır.
pub fn parse_netstat_listening_pid_bytes(netstat_bytes: &[u8], port: u16) -> Option<u32> {
    let text = decode_netstat_bytes(netstat_bytes);
    if let Some(pid) = parse_netstat_listening_pid(&text, port) {
        return Some(pid);
    }
    if std::str::from_utf8(netstat_bytes).is_err() {
        let fallback = decode_turkish_oem_bytes(netstat_bytes);
        return parse_netstat_listening_pid(&fallback, port);
    }
    None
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
        let state_norm = normalize_netstat_state(parts[3]);
        let pid_str = parts[4];
        let is_listening = state_norm == "listening"
            || state_norm == "dinliyor"
            || state_norm == "d\u{fffd}nl\u{fffd}yor";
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

/// Returns a unique on-volume identity (volume serial + 64-bit file index)
/// for an open file handle via `GetFileInformationByHandle`.
/// Used to detect that a locked file was unlinked and recreated by a
/// concurrent drop (the path would then resolve to a different file).
#[cfg(windows)]
fn file_identity_of(file: &fs::File) -> Option<(u32, u32, u32)> {
    use std::ffi::c_void;
    use std::os::windows::io::AsRawHandle;

    #[repr(C)]
    struct ByHandleFileInformation {
        file_attributes: u32,
        creation_time: [u32; 2],
        last_access_time: [u32; 2],
        last_write_time: [u32; 2],
        volume_serial_number: u32,
        file_size_high: u32,
        file_size_low: u32,
        number_of_links: u32,
        file_index_high: u32,
        file_index_low: u32,
    }

    unsafe extern "system" {
        fn GetFileInformationByHandle(
            h_file: *mut c_void,
            lp_file_information: *mut ByHandleFileInformation,
        ) -> i32;
    }

    let mut info = std::mem::MaybeUninit::<ByHandleFileInformation>::uninit();
    let ok = unsafe {
        GetFileInformationByHandle(file.as_raw_handle(), info.as_mut_ptr())
    };
    if ok == 0 {
        return None;
    }
    let info = unsafe { info.assume_init() };
    Some((
        info.volume_serial_number,
        info.file_index_high,
        info.file_index_low,
    ))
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

            // Verify the locked file is still the file at `path`.
            // If a concurrent drop unlinked and recreated it (different file
            // identity), release the lock and fail; otherwise two processes
            // could lock different files and lose mutual exclusion.
            {
                let locked_id = file_identity_of(&file);
                let path_id = fs::File::open(path).ok().and_then(|f| file_identity_of(&f));
                if locked_id != path_id {
                    drop(file);
                    return Err(format!(
                        "Kilit dosyası eşzamanlı temizlikle değişti, yeniden deneyin ({})",
                        path.display()
                    ));
                }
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
            // 1) Release the lock first (close the handle).
            self._file.take();
            // 2) Only delete the file if we can re-acquire the lock exclusively:
            //    this guarantees no other thread/process holds the new lock, so
            //    an active lock file is never deleted by mistake.
            //    (Old behavior: remove_file while still holding the lock →
            //    unlink race let two processes lock different files and lose
            //    mutual exclusion; see test p1_02.)
            use std::os::windows::fs::OpenOptionsExt;
            const FILE_SHARE_READ: u32 = 0x0000_0001;
            const FILE_SHARE_WRITE: u32 = 0x0000_0002;
            const FILE_SHARE_DELETE: u32 = 0x0000_0004;
            if let Ok(f) = fs::OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
                .open(&self.path)
                && lock_file_exclusive_nonblocking(&f) {
                    let _ = fs::remove_file(&self.path);
                }
                // Handle drops here, releasing the re-acquired lock.
        }
        #[cfg(not(windows))]
        if let Ok(raw) = fs::read_to_string(&self.path)
            && raw.trim().parse::<u32>().ok() == Some(self.pid)
        {
            let _ = fs::remove_file(&self.path);
        }
    }
}

#[cfg(unix)]
fn is_pid_alive_windows(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    unsafe extern "C" {
        fn kill(pid: i32, sig: i32) -> i32;
    }
    let rc = unsafe { kill(pid as i32, 0) };
    if rc == 0 {
        return true;
    }
    // EPERM (1) => süreç var ama sinyal iznimiz yok
    std::io::Error::last_os_error().raw_os_error() == Some(1)
}

#[cfg(not(any(windows, unix)))]
fn is_pid_alive_windows(_pid: u32) -> bool {
    // Bilinmeyen platformda canlı kilidi bayat sayıp silme (fail-closed)
    true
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
    /// PowerShell backtick, tırnak birleştirme, Türkçe `İ`, çok katmanlı (derinlik=2) `-EncodedCommand`/`-enc=` ve `FromBase64String` gizlemelerine dayanıklıdır.
    pub fn check_shell_command(&self, command: &str) -> Result<(), String> {
        const MAX_DECODE_DEPTH: usize = 2;
        const MAX_INSPECTED_PAYLOADS: usize = 16;

        self.check_normalized_command(command)?;
        let mut frontier = extract_encoded_powershell_payloads(command);
        let mut seen = BTreeSet::new();
        let mut inspected = 0usize;

        for _depth in 0..MAX_DECODE_DEPTH {
            if frontier.is_empty() || inspected >= MAX_INSPECTED_PAYLOADS {
                break;
            }
            let mut next_frontier = Vec::new();
            for decoded in frontier {
                if inspected >= MAX_INSPECTED_PAYLOADS {
                    break;
                }
                if !seen.insert(decoded.clone()) {
                    continue;
                }
                inspected += 1;
                self.check_normalized_command(&decoded)?;
                for nested in extract_encoded_powershell_payloads(&decoded) {
                    if !seen.contains(&nested) {
                        next_frontier.push(nested);
                    }
                }
            }
            frontier = next_frontier;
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
            if matches_protected_image_token(&normalized, img) {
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

/// Basit glob (`*`, `?`) eşleştirici; `minu*`, `mi?us`, `llama*` gibi joker gizlemelerini yakalar.
fn wildcard_matches(pattern: &str, target: &str) -> bool {
    let p = pattern.as_bytes();
    let t = target.as_bytes();
    let (mut pi, mut ti) = (0usize, 0usize);
    let mut star_idx: Option<usize> = None;
    let mut match_idx = 0usize;
    while ti < t.len() {
        if pi < p.len() && (p[pi] == b'?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == b'*' {
            star_idx = Some(pi);
            match_idx = ti;
            pi += 1;
        } else if let Some(s) = star_idx {
            pi = s + 1;
            match_idx += 1;
            ti = match_idx;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == b'*' {
        pi += 1;
    }
    pi == p.len()
}

/// Korumalı süreç adını token sınırlarıyla eşleştirir (örn. `minus.exe`, `C:\app\minus.exe`, `minu*`, `mi?us` engellenir;
/// `terminus.exe` veya `minuscule` gibi alakasız alt-dize eşleşmeleri yanlış pozitif üretmez).
fn matches_protected_image_token(normalized: &str, img: &str) -> bool {
    normalized
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '*' || c == '?'))
        .filter(|tok| !tok.is_empty())
        .any(|tok| {
            if tok == img {
                return true;
            }
            if tok.contains('*') || tok.contains('?') {
                let literal_count = tok.chars().filter(|&c| c != '*' && c != '?').count();
                if literal_count >= 3 && wildcard_matches(tok, img) {
                    return true;
                }
            }
            false
        })
}

fn is_powershell_encoded_flag(flag: &str) -> bool {
    matches!(
        flag,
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
            | "/ec"
            | "/en"
            | "/enc"
            | "/encodedcommand"
    )
}

/// `powershell -EncodedCommand <b64>` / `-enc=<b64>` / `-enc:<b64>` / `FromBase64String('<b64>')` yüklerini çözer.
fn extract_encoded_powershell_payloads(command: &str) -> Vec<String> {
    let mut out = Vec::new();
    let tokens: Vec<&str> = command.split_whitespace().collect();
    for (idx, tok) in tokens.iter().enumerate() {
        let trimmed = tok.trim_matches(['\'', '"', ';']);
        if let Some(sep_idx) = trimmed.find(['=', ':']) {
            let flag = trimmed[..sep_idx]
                .to_ascii_lowercase()
                .replace(['`', '^'], "");
            if is_powershell_encoded_flag(&flag) {
                let b64 = trimmed[sep_idx + 1..]
                    .trim_matches(['\'', '"', ';'])
                    .replace(['`', '^'], "");
                if let Some(decoded) = decode_ps_base64_text(&b64) {
                    out.push(decoded);
                }
                continue;
            }
        }
        let clean = trimmed.to_ascii_lowercase().replace(['`', '^'], "");
        if is_powershell_encoded_flag(&clean)
            && let Some(b64_raw) = tokens.get(idx + 1)
        {
            let b64 = b64_raw.trim_matches(['\'', '"', ';']).replace(['`', '^'], "");
            if let Some(decoded) = decode_ps_base64_text(&b64) {
                out.push(decoded);
            }
        }
    }

    // Satır içi `[Convert]::FromBase64String('...')` çağrılarını (backtick/caret gizlemeli dahil) yakala
    let cleaned_cmd: String = command.chars().filter(|&c| c != '`' && c != '^').collect();
    let lower = cleaned_cmd.to_ascii_lowercase();
    let needle = "frombase64string(";
    let mut search_from = 0usize;
    while let Some(pos) = lower[search_from..].find(needle) {
        let start = search_from + pos + needle.len();
        if let Some(end_rel) = cleaned_cmd[start..].find(')') {
            let arg = cleaned_cmd[start..start + end_rel].trim().trim_matches(['\'', '"']);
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

    // === Paket 01 P2 Regresyon & Yıkıcı Testler (#7, #8, #9, #15) ===

    #[test]
    fn p2_07_parse_netstat_cp857_cp1254_unicode_and_destructive_inputs() {
        // CP857: 'İ' = 0x98 -> "D\x98NL\x98YOR"
        let cp857 = b"  TCP    127.0.0.1:18081        0.0.0.0:0              D\x98NL\x98YOR       54321\r\n";
        assert_eq!(parse_netstat_listening_pid_bytes(cp857, 18081), Some(54321));

        // CP1254: 'İ' = 0xDD -> "D\xDDNL\xDDYOR"
        let cp1254 = b"  TCP    127.0.0.1:18082        0.0.0.0:0              D\xDDNL\xDDYOR       54322\r\n";
        assert_eq!(parse_netstat_listening_pid_bytes(cp1254, 18082), Some(54322));

        // Ayrışık Unicode (NFD) "DI\u{0307}NLI\u{0307}YOR" ve küçük harf "dinliyor"
        let nfd = "  TCP    127.0.0.1:18083        0.0.0.0:0              DI\u{0307}NLI\u{0307}YOR       54323\n";
        assert_eq!(parse_netstat_listening_pid(nfd, 18083), Some(54323));
        let lower = "  TCP    127.0.0.1:18084        0.0.0.0:0              dinliyor       54324\n";
        assert_eq!(parse_netstat_listening_pid(lower, 18084), Some(54324));

        // Önceden from_utf8_lossy ile bozulmuş U+FFFD dizisi
        let lossy = "  TCP    127.0.0.1:18085        0.0.0.0:0              D\u{FFFD}NL\u{FFFD}YOR       54325\n";
        assert_eq!(parse_netstat_listening_pid(lossy, 18085), Some(54325));

        // Yıkıcı test: bozuk ikili çöp, kesik satır, geçersiz PID, port sonek çakışması
        let garbage: Vec<u8> = vec![0xFF, 0xFE, 0x00, 0x80, 0x98, b'\n', b'T', b'C', b'P'];
        assert_eq!(parse_netstat_listening_pid_bytes(&garbage, 8081), None);
        let suffix_trap = "  TCP    127.0.0.1:18081        0.0.0.0:0              LISTENING      9999\n";
        assert_eq!(parse_netstat_listening_pid(suffix_trap, 8081), None);
        let bad_pid = "  TCP    127.0.0.1:8081         0.0.0.0:0              LISTENING      not_a_pid\n";
        assert_eq!(parse_netstat_listening_pid(bad_pid, 8081), None);
    }

    #[test]
    fn p2_08_iphlpapi_probe_classifies_errors_without_false_empty() {
        // NO_ERROR (0) ve ERROR_NO_DATA (232) gerçek boş tablo
        assert_eq!(classify_iphlpapi_probe(0, 0), TcpTableProbe::Empty);
        assert_eq!(classify_iphlpapi_probe(232, 0), TcpTableProbe::Empty);
        // ERROR_INSUFFICIENT_BUFFER (122) + yeterli boyut -> bellek ayır
        assert_eq!(classify_iphlpapi_probe(122, 64), TcpTableProbe::NeedBuffer(64));
        // Yıkıcı: erişim reddi, geçersiz parametre, yetersiz boyut (<4) ve taşma değerleri
        // ASLA Empty (port boş) olarak yorumlanmamalı, Error dönüp netstat fallback'e düşmeli
        assert_eq!(classify_iphlpapi_probe(5, 0), TcpTableProbe::Error);
        assert_eq!(classify_iphlpapi_probe(87, 0), TcpTableProbe::Error);
        assert_eq!(classify_iphlpapi_probe(122, 3), TcpTableProbe::Error);
        assert_eq!(classify_iphlpapi_probe(122, 0), TcpTableProbe::Error);
        assert_eq!(classify_iphlpapi_probe(u32::MAX, u32::MAX), TcpTableProbe::Error);
    }

    #[test]
    fn p2_09_self_kill_guard_token_boundaries_inline_enc_and_depth2_base64() {
        let guard = SelfKillGuard::new();

        // Regresyon: alt-dize yanlış pozitifleri engellenmemeli
        assert!(guard.check_shell_command("taskkill /F /IM terminus.exe").is_ok());
        assert!(guard.check_shell_command("Stop-Process -Name minuscule -Force").is_ok());
        assert!(guard.check_shell_command("taskkill /F /IM demonstrator.exe").is_ok());

        // Regresyon: gerçek hedefler (yol içi, jokerli, uzantılı) hala engellenmeli
        assert!(guard.check_shell_command(r"taskkill /F /IM C:\Users\x\minus.exe").is_err());
        assert!(guard.check_shell_command("taskkill /F /IM minus*.exe").is_err());
        assert!(guard.check_shell_command("Stop-Process -Name *minus* -Force").is_err());

        // Regresyon: -enc=<b64> ve -EncodedCommand:<b64> bitişik biçimleri
        // UTF-8 Base64: "Stop-Process -Name Minus -Force"
        let layer1_b64 = "U3RvcC1Qcm9jZXNzIC1OYW1lIE1pbnVzIC1Gb3JjZQ==";
        assert!(guard
            .check_shell_command(&format!("powershell -enc={layer1_b64}"))
            .is_err());
        assert!(guard
            .check_shell_command(&format!("powershell -EncodedCommand:{layer1_b64}"))
            .is_err());

        // Yıkıcı: 2 katmanlı iç içe Base64 (powershell -enc=<b64("powershell -enc=<layer1_b64>")>)
        // "powershell -enc=U3RvcC1Qcm9jZXNzIC1OYW1lIE1pbnVzIC1Gb3JjZQ==" -> Base64
        let layer2_b64 = "cG93ZXJzaGVsbCAtZW5jPVUzUnZjQzFRY205alpYTnpJQzFPWVcxbElFMXBiblZ6SUMxR2IzSmpaUT09";
        assert!(
            guard
                .check_shell_command(&format!("powershell -enc {layer2_b64}"))
                .is_err(),
            "2 katmanlı iç içe Base64 bypass'ı yakalanmalı"
        );

        // Yıkıcı: bozuk/devasa base64 ve tekrarlı yüklerde panik veya sonsuz döngü olmamalı
        let malformed = format!("powershell -enc={} -enc:!!!invalid!!!", "A".repeat(4096));
        assert!(guard.check_shell_command(&malformed).is_ok());

        // Yıkıcı: joker glob gizlemeleri (`minu*`, `mi?us`, `llama*`) ve backtick'li FromBase64String engellenmeli
        assert!(guard.check_shell_command("taskkill /F /IM minu*").is_err());
        assert!(guard.check_shell_command("Stop-Process -Name mi?us -Force").is_err());
        assert!(guard.check_shell_command("Stop-Process -Name llama* -Force").is_err());
        assert!(guard
            .check_shell_command(&format!(
                "[Convert]::From`Base64`String('{layer1_b64}') | iex"
            ))
            .is_err());
        assert!(guard
            .check_shell_command(&format!(
                "[Convert]::From^Base64^String('{layer1_b64}') | iex"
            ))
            .is_err());
        assert!(guard
            .check_shell_command(&format!("powershell -e^n^c {layer1_b64}"))
            .is_err());
        // Kısa alakasız joker desenleri yanlış pozitif üretmemeli
        assert!(guard.check_shell_command("taskkill /F /IM note*.exe").is_ok());
    }

    #[test]
    fn p2_08_live_iphlpapi_detects_own_ipv4_and_ipv6_listeners() {
        #[cfg(windows)]
        {
            let v4 = TcpListener::bind(("127.0.0.1", 0)).expect("IPv4 dinleyici açılamadı");
            let port4 = v4.local_addr().unwrap().port();
            // Kısıtlı/sandboxed token altında GetExtendedTcpTable ERROR_ACCESS_DENIED (5) döner:
            // Bu durumda asla Some(None) ("port boş") dönmemeli, None dönüp fallback tetiklemeli.
            // Normal yetkili ortamda ise Some(Some(current_pid)) dönmeli.
            if let Some(pid) = find_blocking_pid_iphlpapi(port4) { assert_eq!(
                pid,
                Some(std::process::id()),
                "LoadLibraryExA(SYSTEM32) + GetExtendedTcpTable canlı IPv4 PID'imizi bulmalı"
            ) }
            drop(v4);

            if let Ok(v6) = TcpListener::bind(("::1", 0)) {
                let port6 = v6.local_addr().unwrap().port();
                if let Some(pid) = find_blocking_pid_iphlpapi(port6) { assert_eq!(
                    pid,
                    Some(std::process::id()),
                    "LoadLibraryExA(SYSTEM32) + GetExtendedTcpTable canlı IPv6 PID'imizi bulmalı"
                ) }
            }
        }
    }

    #[test]
    fn p2_15_find_available_port_respects_ipv6_loopback_and_overflow() {
        // Yıkıcı: u16::MAX taşma testi (panik olmamalı)
        let _ = find_available_port(u16::MAX, 10);
        assert_eq!(find_available_port(10, 5), None);

        // IPv6 loopback destekleniyorsa [::1] üzerinde meşgul port atlanmalı
        if let Ok(v6_listener) = TcpListener::bind(("::1", 0)) {
            let busy_port = v6_listener.local_addr().unwrap().port();
            if (1024..u16::MAX - 5).contains(&busy_port) && !is_browser_restricted_port(busy_port) {
                let picked = find_available_port(busy_port, 10);
                assert_ne!(
                    picked,
                    Some(busy_port),
                    "IPv6 [::1] üzerinde meşgul olan port boş gibi döndürülmemeli"
                );
            }
        }
    }

    #[test]
    fn p1_02_pid_lock_concurrent_acquire_drop_never_deletes_active_lock() {
        use std::sync::{
            atomic::{AtomicUsize, Ordering},
            Arc,
        };
        let dir = std::env::temp_dir().join(format!("minus_p1_02_pidlock_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let lock_path = dir.join("app.pid");

        let active = Arc::new(AtomicUsize::new(0));
        let max_active = Arc::new(AtomicUsize::new(0));
        let acquired_total = Arc::new(AtomicUsize::new(0));
        let missing_while_held = Arc::new(AtomicUsize::new(0));

        let mut handles = Vec::new();
        for _ in 0..8 {
            let p = lock_path.clone();
            let active = Arc::clone(&active);
            let max_active = Arc::clone(&max_active);
            let acquired_total = Arc::clone(&acquired_total);
            let missing_while_held = Arc::clone(&missing_while_held);
            handles.push(std::thread::spawn(move || {
                for _ in 0..25 {
                    if let Ok(guard) = PidLock::acquire(&p) {
                        let cur = active.fetch_add(1, Ordering::SeqCst) + 1;
                        max_active.fetch_max(cur, Ordering::SeqCst);
                        acquired_total.fetch_add(1, Ordering::SeqCst);
                        if !p.exists() {
                            missing_while_held.fetch_add(1, Ordering::SeqCst);
                        }
                        std::thread::sleep(std::time::Duration::from_millis(2));
                        if !p.exists() {
                            missing_while_held.fetch_add(1, Ordering::SeqCst);
                        }
                        active.fetch_sub(1, Ordering::SeqCst);
                        drop(guard);
                    } else {
                        std::thread::yield_now();
                    }
                }
            }));
        }
        for h in handles {
            h.join().unwrap();
        }
        assert!(acquired_total.load(Ordering::SeqCst) > 0);
        assert_eq!(
            max_active.load(Ordering::SeqCst),
            1,
            "PidLock aynı anda birden fazla iş parçacığına verilmemeli"
        );
        assert_eq!(
            missing_while_held.load(Ordering::SeqCst),
            0,
            "Kilit aktifken PID dosyası Drop yarışı ile silinmemeli"
        );
        assert!(!lock_path.exists(), "Son Drop sonrası kilit dosyası temizlenmeli");
        let _ = fs::remove_dir_all(&dir);
    }
}

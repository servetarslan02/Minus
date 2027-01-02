use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::sync::OnceLock;

type Handle = *mut c_void;
const INVALID_HANDLE_VALUE: Handle = -1isize as Handle;
const TH32CS_SNAPPROCESS: u32 = 0x0000_0002;
const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
const PROCESS_SUSPEND_RESUME: u32 = 0x0800;

#[repr(C)]
struct ProcessEntry32W {
    dw_size: u32,
    cnt_usage: u32,
    th32_process_id: u32,
    th32_default_heap_id: usize,
    th32_module_id: u32,
    cnt_threads: u32,
    th32_parent_process_id: u32,
    pc_pri_class_base: i32,
    dw_flags: u32,
    sz_exe_file: [u16; 260],
}

#[repr(C)]
#[derive(Default)]
struct IoCounters {
    read_operation_count: u64,
    write_operation_count: u64,
    other_operation_count: u64,
    read_transfer_count: u64,
    write_transfer_count: u64,
    other_transfer_count: u64,
}

#[repr(C)]
#[derive(Default)]
struct ProcessMemoryCounters {
    cb: u32,
    page_fault_count: u32,
    sizes: [usize; 8],
}

#[repr(C)]
struct MibTcpRowOwnerPid {
    dw_state: u32,
    dw_local_addr: u32,
    dw_local_port: u32,
    dw_remote_addr: u32,
    dw_remote_port: u32,
    dw_owning_pid: u32,
}

#[repr(C)]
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

const AF_INET: u32 = 2;
const AF_INET6: u32 = 23;
const TCP_TABLE_OWNER_PID_LISTENER: u32 = 3;
const ERROR_INSUFFICIENT_BUFFER: u32 = 122;

#[link(name = "iphlpapi")]
unsafe extern "system" {
    fn GetExtendedTcpTable(
        p_tcp_table: *mut c_void,
        pdw_size: *mut u32,
        b_order: i32,
        ul_af: u32,
        table_class: u32,
        reserved: u32,
    ) -> u32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateToolhelp32Snapshot(dw_flags: u32, th32_process_id: u32) -> Handle;
    fn Process32FirstW(h_snapshot: Handle, lppe: *mut ProcessEntry32W) -> i32;
    fn Process32NextW(h_snapshot: Handle, lppe: *mut ProcessEntry32W) -> i32;
    fn OpenProcess(dw_desired_access: u32, b_inherit_handle: i32, dw_process_id: u32) -> Handle;
    fn CloseHandle(h_object: Handle) -> i32;
    fn GetProcessIoCounters(h_process: Handle, lp_io_counters: *mut IoCounters) -> i32;
    fn K32GetProcessMemoryInfo(h_process: Handle, counters: *mut ProcessMemoryCounters, cb: u32) -> i32;
    fn GetModuleHandleA(lp_module_name: *const u8) -> Handle;
    fn GetProcAddress(h_module: Handle, lp_proc_name: *const u8) -> *const c_void;
}

type NtProcessFn = unsafe extern "system" fn(Handle) -> i32;

struct NtApi {
    suspend: Option<NtProcessFn>,
    resume: Option<NtProcessFn>,
}

unsafe impl Send for NtApi {}
unsafe impl Sync for NtApi {}

fn nt_api() -> &'static NtApi {
    static API: OnceLock<NtApi> = OnceLock::new();
    API.get_or_init(|| unsafe {
        let ntdll = GetModuleHandleA(c"ntdll.dll".as_ptr().cast());
        if ntdll.is_null() {
            return NtApi {
                suspend: None,
                resume: None,
            };
        }
        let p_sus = GetProcAddress(ntdll, c"NtSuspendProcess".as_ptr().cast());
        let p_res = GetProcAddress(ntdll, c"NtResumeProcess".as_ptr().cast());
        NtApi {
            suspend: if p_sus.is_null() {
                None
            } else {
                Some(std::mem::transmute::<*const c_void, NtProcessFn>(p_sus))
            },
            resume: if p_res.is_null() {
                None
            } else {
                Some(std::mem::transmute::<*const c_void, NtProcessFn>(p_res))
            },
        }
    })
}

/// Harici veya Minus yeniden başlatmasından önce açılmış Strata ve llama-server süreçlerini dinamik portlarla keşfeder.
pub fn discover_external_engine_pids(strata_port: u16, llama_port: u16) -> Vec<(u32, String)> {
    let mut found: Vec<(u32, String)> = Vec::new();
    let mut seen: HashSet<u32> = HashSet::new();
    let self_pid = std::process::id();

    // 1. TCP dinleyici tablosundan (IPv4 + IPv6) 18500 (strata-server) ve 18081 (llama-server) sahiplerini al
    add_port_owners(strata_port, llama_port, self_pid, &mut found, &mut seen);

    // 2. Doğrudan strata.exe / llama-server.exe isimli süreçleri de tara
    add_named_engines(self_pid, &mut found, &mut seen);

    found
}

/// Motor kapılarını dinleyen süreçler (IPv4 ve IPv6).
fn add_port_owners(strata_port: u16, llama_port: u16, self_pid: u32, found: &mut Vec<(u32, String)>, seen: &mut HashSet<u32>) {
    unsafe {
        let mut record_listener = |port: u16, pid: u32| {
            if pid == 0 || pid == self_pid {
                return;
            }
            if (port == strata_port || port == 18500 || port == 47831) && seen.insert(pid) {
                found.push((pid, "strata-server".to_string()));
            } else if (port == llama_port || port == 18081) && seen.insert(pid) {
                found.push((pid, "llama-server".to_string()));
            }
        };

        let fetch_tcp_table = |af: u32| -> Option<Vec<u8>> {
            let mut size: u32 = 0;
            let rc0 = GetExtendedTcpTable(
                std::ptr::null_mut(),
                &mut size,
                0,
                af,
                TCP_TABLE_OWNER_PID_LISTENER,
                0,
            );
            if rc0 != 0 && rc0 != ERROR_INSUFFICIENT_BUFFER {
                return None;
            }
            for _ in 0..4 {
                if size <= 4 {
                    return None;
                }
                let mut buf = vec![0u8; size as usize];
                let rc = GetExtendedTcpTable(
                    buf.as_mut_ptr().cast::<c_void>(),
                    &mut size,
                    0,
                    af,
                    TCP_TABLE_OWNER_PID_LISTENER,
                    0,
                );
                if rc == 0 {
                    return Some(buf);
                }
                if rc != ERROR_INSUFFICIENT_BUFFER {
                    return None;
                }
            }
            None
        };

        if let Some(buf) = fetch_tcp_table(AF_INET) {
            let count = u32::from_ne_bytes([buf[0], buf[1], buf[2], buf[3]]) as usize;
            let row_size = std::mem::size_of::<MibTcpRowOwnerPid>();
            let max_rows = (buf.len().saturating_sub(4)) / row_size;
            for i in 0..count.min(max_rows) {
                let ptr = buf.as_ptr().add(4 + i * row_size).cast::<MibTcpRowOwnerPid>();
                let row = std::ptr::read_unaligned(ptr);
                let port = u16::from_be((row.dw_local_port & 0xFFFF) as u16);
                record_listener(port, row.dw_owning_pid);
            }
        }

        if let Some(buf) = fetch_tcp_table(AF_INET6) {
            let count = u32::from_ne_bytes([buf[0], buf[1], buf[2], buf[3]]) as usize;
            let row_size = std::mem::size_of::<MibTcp6RowOwnerPid>();
            let max_rows = (buf.len().saturating_sub(4)) / row_size;
            for i in 0..count.min(max_rows) {
                let ptr = buf.as_ptr().add(4 + i * row_size).cast::<MibTcp6RowOwnerPid>();
                let row = std::ptr::read_unaligned(ptr);
                let port = u16::from_be((row.dw_local_port & 0xFFFF) as u16);
                record_listener(port, row.dw_owning_pid);
            }
        }
    }
}

/// Adı `strata.exe` ya da `llama-server.exe` olan süreçler.
fn add_named_engines(self_pid: u32, found: &mut Vec<(u32, String)>, seen: &mut HashSet<u32>) {
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if !snap.is_null() && snap != INVALID_HANDLE_VALUE {
            let mut entry: ProcessEntry32W = std::mem::zeroed();
            entry.dw_size = std::mem::size_of::<ProcessEntry32W>() as u32;
            if Process32FirstW(snap, &mut entry) != 0 {
                loop {
                    let pid = entry.th32_process_id;
                    if pid != 0 && pid != self_pid && !seen.contains(&pid) {
                        let nul = entry
                            .sz_exe_file
                            .iter()
                            .position(|&c| c == 0)
                            .unwrap_or(entry.sz_exe_file.len());
                        let exe = String::from_utf16_lossy(&entry.sz_exe_file[..nul]).to_lowercase();
                        if exe == "strata.exe" || exe == "strata-server.exe" {
                            if seen.insert(pid) {
                                found.push((pid, "strata-server".to_string()));
                            }
                        } else if exe == "llama-server.exe"
                            && seen.insert(pid) {
                                found.push((pid, "llama-server".to_string()));
                            }
                    }
                    if Process32NextW(snap, &mut entry) == 0 {
                        break;
                    }
                }
            }
            CloseHandle(snap);
        }
    }
}

/// Verilen kök PID'lerin kendisini ve tüm alt süreçlerini (çocuk/torun) döner: `(all_pids, child_only_pids)`.
pub fn collect_process_tree(roots: &[u32]) -> (Vec<u32>, Vec<u32>) {
    if roots.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let mut children_map: HashMap<u32, Vec<u32>> = HashMap::new();
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap.is_null() || snap == INVALID_HANDLE_VALUE {
            return (roots.to_vec(), Vec::new());
        }
        let mut entry: ProcessEntry32W = std::mem::zeroed();
        entry.dw_size = std::mem::size_of::<ProcessEntry32W>() as u32;
        if Process32FirstW(snap, &mut entry) != 0 {
            loop {
                children_map
                    .entry(entry.th32_parent_process_id)
                    .or_default()
                    .push(entry.th32_process_id);
                if Process32NextW(snap, &mut entry) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snap);
    }

    let root_set: HashSet<u32> = roots.iter().copied().collect();
    let mut visited: HashSet<u32> = HashSet::new();
    let mut queue: Vec<u32> = roots.to_vec();
    let mut all: Vec<u32> = Vec::new();
    let mut descendants: Vec<u32> = Vec::new();

    while let Some(pid) = queue.pop() {
        if !visited.insert(pid) {
            continue;
        }
        all.push(pid);
        if !root_set.contains(&pid) {
            descendants.push(pid);
        }
        if let Some(kids) = children_map.get(&pid) {
            for &k in kids {
                if !visited.contains(&k) {
                    queue.push(k);
                }
            }
        }
    }
    all.sort_unstable();
    descendants.sort_unstable();
    (all, descendants)
}

pub fn get_process_io_counters(pid: u32) -> Option<(u64, u64)> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return None;
        }
        let mut counters = IoCounters::default();
        let ok = GetProcessIoCounters(h, &mut counters);
        CloseHandle(h);
        if ok != 0 {
            Some((counters.read_transfer_count, counters.write_transfer_count))
        } else {
            None
        }
    }
}

/// Sürecin başından beri bellek sayfası olarak getirilen bayt; eşlenen model dosyası diskten bu yolla okunur.
pub fn paged_bytes(pid: u32) -> Option<u64> {
    const PAGE: u64 = 4096;
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return None;
        }
        let mut info = ProcessMemoryCounters::default();
        let size = std::mem::size_of::<ProcessMemoryCounters>() as u32;
        let read = K32GetProcessMemoryInfo(h, &mut info, size);
        CloseHandle(h);
        (read != 0).then(|| u64::from(info.page_fault_count) * PAGE)
    }
}

pub(crate) fn suspended_pids_marker_path() -> std::path::PathBuf {
    // Testler aynı anda koşar ve kullanıcının açık Minus'unun dosyasına da dokunmamalıdır.
    if cfg!(test) {
        return std::env::temp_dir().join(format!("minus-io-guard-test-{}-{:?}.pids", std::process::id(), std::thread::current().id()));
    }
    std::env::temp_dir().join("minus-io-guard-suspended.pids")
}

pub(crate) fn write_suspended_pids_marker(path: &std::path::Path, pids: &[u32]) {
    use std::io::Write;
    if pids.is_empty() {
        let _ = std::fs::remove_file(path);
        return;
    }
    let body = pids
        .iter()
        .map(|p| p.to_string())
        .collect::<Vec<_>>()
        .join("\n");
    let tmp = path.with_extension(format!("pids.{}.tmp", std::process::id()));
    let write_ok = std::fs::File::create(&tmp).and_then(|mut f| {
        f.write_all(body.as_bytes())?;
        f.sync_all()
    });
    if write_ok.is_ok() {
        let mut renamed = false;
        for _ in 0..4 {
            if std::fs::rename(&tmp, path).is_ok() {
                renamed = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        if !renamed {
            let _ = std::fs::remove_file(&tmp);
        }
    }
}

pub(crate) fn recover_orphaned_suspended_pids_from(path: &std::path::Path) -> usize {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return 0;
    };
    let resume_fn = nt_api().resume;
    let mut resumed = 0usize;
    for line in raw.lines() {
        let Ok(pid) = line.trim().parse::<u32>() else {
            continue;
        };
        if pid == 0 || pid == std::process::id() {
            continue;
        }
        if let Some(res) = resume_fn {
            unsafe {
                let h = OpenProcess(PROCESS_SUSPEND_RESUME, 0, pid);
                if !h.is_null() {
                    if res(h) == 0 {
                        resumed += 1;
                    }
                    CloseHandle(h);
                }
            }
        }
    }
    let _ = std::fs::remove_file(path);
    resumed
}

pub fn recover_orphaned_suspended_pids() -> usize {
    recover_orphaned_suspended_pids_from(&suspended_pids_marker_path())
}

/// RAII askıya alma koruması: Drop anında tüm askıya alınan süreçleri garanti olarak devam ettirir.
/// Ani sonlanma (TerminateProcess/panic=abort) durumunda bir sonraki açılışta kurtarma için
/// askıya alınan PID'ler geçici bir kurtarma dosyasına kaydedilir.
pub struct SuspendGuard {
    handles: Vec<Handle>,
    marker_path: std::path::PathBuf,
}

impl SuspendGuard {
    pub fn suspend_pids(pids: &[u32]) -> Self {
        let marker_path = suspended_pids_marker_path();
        let mut handles = Vec::new();
        let mut suspended_pids = Vec::new();
        let api = nt_api();
        let (Some(suspend_fn), Some(_resume_fn)) = (api.suspend, api.resume) else {
            return Self { handles, marker_path };
        };
        // Askıya alma öncesinde kurtarma işaretini diske yaz
        write_suspended_pids_marker(&marker_path, pids);
        for &pid in pids {
            unsafe {
                let h = OpenProcess(PROCESS_SUSPEND_RESUME, 0, pid);
                if !h.is_null() {
                    if suspend_fn(h) == 0 {
                        handles.push(h);
                        suspended_pids.push(pid);
                    } else {
                        CloseHandle(h);
                    }
                }
            }
        }
        write_suspended_pids_marker(&marker_path, &suspended_pids);
        Self { handles, marker_path }
    }
}

impl Drop for SuspendGuard {
    fn drop(&mut self) {
        let resume_fn = nt_api().resume;
        for h in self.handles.drain(..) {
            unsafe {
                if let Some(res) = resume_fn {
                    let _ = res(h);
                }
                CloseHandle(h);
            }
        }
        let _ = std::fs::remove_file(&self.marker_path);
    }
}

const IOCTL_DISK_PERFORMANCE: u32 = 0x0007_0020;
const FILE_SHARE_ALL: u32 = 0x0000_0007;
const OPEN_EXISTING: u32 = 3;
const DRIVE_FIXED: u32 = 3;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetLogicalDrives() -> u32;
    fn GetDriveTypeW(lp_root_path_name: *const u16) -> u32;
    fn CreateFileW(
        lp_file_name: *const u16,
        dw_desired_access: u32,
        dw_share_mode: u32,
        lp_security_attributes: *mut c_void,
        dw_creation_disposition: u32,
        dw_flags_and_attributes: u32,
        h_template_file: Handle,
    ) -> Handle;
    fn DeviceIoControl(
        h_device: Handle,
        dw_io_control_code: u32,
        lp_in_buffer: *const c_void,
        n_in_buffer_size: u32,
        lp_out_buffer: *mut c_void,
        n_out_buffer_size: u32,
        lp_bytes_returned: *mut u32,
        lp_overlapped: *mut c_void,
    ) -> i32;
}

fn query_disk_perf_bytes(drive_handle: Handle) -> Option<(u64, u64)> {
    if drive_handle.is_null() || drive_handle == INVALID_HANDLE_VALUE {
        return None;
    }
    let mut buf = [0u8; 128];
    let mut returned: u32 = 0;
    let ok = unsafe {
        DeviceIoControl(
            drive_handle,
            IOCTL_DISK_PERFORMANCE,
            std::ptr::null(),
            0,
            buf.as_mut_ptr().cast::<c_void>(),
            buf.len() as u32,
            &mut returned,
            std::ptr::null_mut(),
        )
    };
    if ok != 0 && returned >= 16 {
        let r = i64::from_ne_bytes(buf[0..8].try_into().ok()?).max(0) as u64;
        let w = i64::from_ne_bytes(buf[8..16].try_into().ok()?).max(0) as u64;
        Some((r, w))
    } else {
        None
    }
}

/// Sürücünün kendi bildirdiği sıcaklık ve uyarı sınırı (StorageDeviceTemperatureProperty); yönetici izni istemez.
fn query_disk_heat(drive_handle: Handle) -> Option<(i32, i32)> {
    const IOCTL_STORAGE_QUERY_PROPERTY: u32 = 0x002D_1400;
    const STORAGE_DEVICE_TEMPERATURE_PROPERTY: u32 = 52;
    const FIRST_SENSOR: usize = 24;
    let query = [STORAGE_DEVICE_TEMPERATURE_PROPERTY, 0, 0];
    let mut buf = [0u8; 512];
    let mut returned: u32 = 0;
    let ok = unsafe {
        DeviceIoControl(
            drive_handle,
            IOCTL_STORAGE_QUERY_PROPERTY,
            query.as_ptr().cast::<c_void>(),
            std::mem::size_of_val(&query) as u32,
            buf.as_mut_ptr().cast::<c_void>(),
            buf.len() as u32,
            &mut returned,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 || (returned as usize) < FIRST_SENSOR + 6 {
        return None;
    }
    let at = |i: usize| i32::from(i16::from_ne_bytes([buf[i], buf[i + 1]]));
    let (now, limit) = (at(FIRST_SENSOR + 2), at(FIRST_SENSOR + 4));
    ((1..=120).contains(&now) && (40..=120).contains(&limit)).then_some((now, limit))
}

/// Tüm sabit yerel sürücülerde (C:, D:, ...) `IOCTL_DISK_PERFORMANCE` üzerinden
/// Windows Görev Yöneticisi ile uyumlu 1.0 saniyelik kayan pencere fiziksel SSD hızı (MB/s) ölçer.
pub struct SystemDiskMonitor {
    drive_handles: Vec<Handle>,
    samples: std::collections::VecDeque<(std::time::Instant, u64, u64)>,
    last_sample: std::time::Instant,
    cached: (f64, f64),
    heat: Option<(i32, i32)>,
    heat_at: Option<std::time::Instant>,
    heat_bytes: Vec<u64>,
}

impl SystemDiskMonitor {
    pub fn new() -> Self {
        let mut drive_handles: Vec<Handle> = Vec::new();
        let mask = unsafe { GetLogicalDrives() };
        for bit in 0u8..26u8 {
            if (mask & (1u32 << bit)) == 0 {
                continue;
            }
            let letter = (b'A' + bit) as char;
            let root: Vec<u16> = format!("{letter}:\\\0").encode_utf16().collect();
            if unsafe { GetDriveTypeW(root.as_ptr()) } != DRIVE_FIXED {
                continue;
            }
            let dev: Vec<u16> = format!("\\\\.\\{letter}:\0").encode_utf16().collect();
            let h = unsafe {
                CreateFileW(
                    dev.as_ptr(),
                    0,
                    FILE_SHARE_ALL,
                    std::ptr::null_mut(),
                    OPEN_EXISTING,
                    0,
                    std::ptr::null_mut(),
                )
            };
            if !h.is_null() && h != INVALID_HANDLE_VALUE {
                if query_disk_perf_bytes(h).is_some() {
                    drive_handles.push(h);
                } else {
                    unsafe {
                        CloseHandle(h);
                    }
                }
            }
        }
        let now = std::time::Instant::now();
        let mut samples = std::collections::VecDeque::with_capacity(16);
        if let Some((r0, w0)) = Self::read_total_bytes(&drive_handles) {
            samples.push_back((now, r0, w0));
        }
        Self {
            drive_handles,
            samples,
            last_sample: now,
            cached: (0.0, 0.0),
            heat: None,
            heat_at: None,
            heat_bytes: Vec::new(),
        }
    }

    fn read_total_bytes(handles: &[Handle]) -> Option<(u64, u64)> {
        if handles.is_empty() {
            return None;
        }
        let mut sum_r: u64 = 0;
        let mut sum_w: u64 = 0;
        let mut any = false;
        for &h in handles {
            if let Some((r, w)) = query_disk_perf_bytes(h) {
                sum_r = sum_r.saturating_add(r);
                sum_w = sum_w.saturating_add(w);
                any = true;
            }
        }
        if any { Some((sum_r, sum_w)) } else { None }
    }

    /// Son iki saniyede en çok çalışan diskin sıcaklığı; yükle ilgisi olmayan sıcak bir disk motoru yavaşlatmaz.
    pub fn busiest_heat(&mut self) -> Option<(i32, i32)> {
        if self.heat_at.is_some_and(|at| at.elapsed() < std::time::Duration::from_secs(2)) {
            return self.heat;
        }
        self.heat_at = Some(std::time::Instant::now());
        let bytes: Vec<u64> = self.drive_handles.iter().map(|&h| query_disk_perf_bytes(h).map_or(0, |(r, w)| r.saturating_add(w))).collect();
        let moved = |i: usize| bytes[i].saturating_sub(self.heat_bytes.get(i).copied().unwrap_or(bytes[i]));
        let busiest = (0..bytes.len()).rev().max_by_key(|&i| moved(i));
        self.heat = busiest.and_then(|i| query_disk_heat(self.drive_handles[i]));
        self.heat_bytes = bytes;
        self.heat
    }

    /// Sabit disklerin başından beri okuyup yazdığı bayt.
    pub fn total_bytes(&self) -> Option<u64> {
        Self::read_total_bytes(&self.drive_handles).map(|(r, w)| r.saturating_add(w))
    }

    pub fn sample(&mut self) -> (f64, f64) {
        let elapsed = self.last_sample.elapsed();
        if elapsed < std::time::Duration::from_millis(180) {
            return self.cached;
        }
        let now = std::time::Instant::now();
        self.last_sample = now;

        let Some((cur_r, cur_w)) = Self::read_total_bytes(&self.drive_handles) else {
            return self.cached;
        };
        self.samples.push_back((now, cur_r, cur_w));
        // 1.0 saniyelik kayan pencere: Görev Yöneticisi ile aynı MB/s ölçeği, 250ms sıçrama yok
        let window = std::time::Duration::from_millis(1000);
        while self.samples.len() > 2 {
            if let Some(&(ts, _, _)) = self.samples.get(1)
                && now.duration_since(ts) >= window {
                    self.samples.pop_front();
                    continue;
                }
            break;
        }
        if let Some(&(old_t, old_r, old_w)) = self.samples.front() {
            let span = now.duration_since(old_t).as_secs_f64();
            if span >= 0.15 {
                let dr = cur_r.saturating_sub(old_r);
                let dw = cur_w.saturating_sub(old_w);
                self.cached = (
                    (dr as f64) / (1024.0 * 1024.0) / span,
                    (dw as f64) / (1024.0 * 1024.0) / span,
                );
            }
        }
        self.cached
    }
}

impl Drop for SystemDiskMonitor {
    fn drop(&mut self) {
        for h in self.drive_handles.drain(..) {
            if !h.is_null() && h != INVALID_HANDLE_VALUE {
                unsafe {
                    CloseHandle(h);
                }
            }
        }
    }
}

use minus_core::ProcessSupervisor;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    fs,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, OnceLock,
    },
    time::{Duration, Instant},
};

pub const IO_GUARD_MIN_MB_S: u32 = 25;
pub const IO_GUARD_MAX_MB_S: u32 = 1200;
pub const IO_GUARD_DEFAULT_MB_S: u32 = 800;
pub const IO_GUARD_BURST_GRACE_MS: u64 = 10_000;
const MAX_SINGLE_PAUSE_MS: u64 = 60;
const MIN_SINGLE_PAUSE_MS: u64 = 20;
const SAMPLE_INTERVAL_ACTIVE_MS: u64 = 25;
const SAMPLE_INTERVAL_IDLE_MS: u64 = 350;
const RATE_WINDOW_MS: u64 = 1200;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct IoGuardConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_max_mb_s")]
    pub max_mb_s: u32,
    #[serde(default = "default_low_priority")]
    pub low_priority: bool,
}

fn default_max_mb_s() -> u32 {
    IO_GUARD_DEFAULT_MB_S
}

fn default_low_priority() -> bool {
    true
}

impl Default for IoGuardConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            max_mb_s: IO_GUARD_DEFAULT_MB_S,
            low_priority: true,
        }
    }
}

impl IoGuardConfig {
    pub fn normalized(mut self) -> Self {
        self.max_mb_s = self.max_mb_s.clamp(IO_GUARD_MIN_MB_S, IO_GUARD_MAX_MB_S);
        self
    }
}

#[derive(Clone, Debug, Serialize, Default)]
pub struct IoGuardTelemetry {
    pub enabled: bool,
    pub max_mb_s: u32,
    pub low_priority: bool,
    pub active: bool,
    pub throttling: bool,
    pub read_mb_s: f64,
    pub write_mb_s: f64,
    pub total_mb_s: f64,
    pub peak_mb_s: f64,
    pub total_read_gb: f64,
    pub total_write_gb: f64,
    pub pause_count: u64,
    pub pause_ms_total: u64,
    pub tracked_pids: Vec<u32>,
    pub engine_names: Vec<String>,
}

struct IoGuardShared {
    config: Mutex<IoGuardConfig>,
    telemetry: Mutex<IoGuardTelemetry>,
    config_path: PathBuf,
    supervisor: Arc<ProcessSupervisor>,
    started: AtomicBool,
}

static IO_GUARD: OnceLock<Arc<IoGuardShared>> = OnceLock::new();

pub fn load_io_guard_config(path: &Path) -> IoGuardConfig {
    fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str::<IoGuardConfig>(&raw).ok())
        .map(IoGuardConfig::normalized)
        .unwrap_or_default()
}

pub fn save_io_guard_config(path: &Path, cfg: &IoGuardConfig) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let normalized = cfg.clone().normalized();
    let payload = serde_json::to_string_pretty(&normalized)
        .map_err(|e| format!("io_guard JSON hatası: {e}"))?;
    fs::write(path, payload).map_err(|e| format!("io_guard yazılamadı: {e}"))
}

/// Sürekli limit aşımı sayacı (10 sn burst toleransı için saf fonksiyon).
pub fn update_sustained_over_ms(
    sustained_over_ms: u64,
    total_mb_s: f64,
    max_mb_s: u32,
    dt_ms: u64,
) -> u64 {
    let limit = max_mb_s.clamp(IO_GUARD_MIN_MB_S, IO_GUARD_MAX_MB_S) as f64;
    if total_mb_s > limit {
        sustained_over_ms
            .saturating_add(dt_ms)
            .min(IO_GUARD_BURST_GRACE_MS.saturating_add(60_000))
    } else if total_mb_s <= limit * 0.85 {
        sustained_over_ms.saturating_sub(dt_ms.saturating_mul(2))
    } else {
        sustained_over_ms
    }
}

/// Token-bucket frenleme süresi hesabı (birim test edilebilir saf fonksiyon).
pub fn compute_throttle_step(
    debt_bytes: f64,
    delta_total_bytes: u64,
    dt_sec: f64,
    max_mb_s: u32,
) -> (f64, u64) {
    let limit_bps = (max_mb_s.clamp(IO_GUARD_MIN_MB_S, IO_GUARD_MAX_MB_S) as f64) * 1024.0 * 1024.0;
    let allowed = limit_bps * dt_sec.max(0.02);
    let mut next_debt = (debt_bytes + delta_total_bytes as f64 - allowed).clamp(0.0, limit_bps * 1.8);
    if next_debt > limit_bps * 0.05 {
        let pause_ms = ((next_debt / limit_bps) * 1000.0)
            .clamp(MIN_SINGLE_PAUSE_MS as f64, MAX_SINGLE_PAUSE_MS as f64)
            .round() as u64;
        next_debt = (next_debt - limit_bps * (pause_ms as f64 / 1000.0)).max(0.0);
        (next_debt, pause_ms)
    } else {
        (next_debt, 0)
    }
}

pub fn ensure_io_guard_started(data_dir: &Path, supervisor: Arc<ProcessSupervisor>) {
    let shared = IO_GUARD.get_or_init(|| {
        let config_path = data_dir.join("io_guard.json");
        let cfg = load_io_guard_config(&config_path);
        let initial_telemetry = IoGuardTelemetry {
            enabled: cfg.enabled,
            max_mb_s: cfg.max_mb_s,
            low_priority: cfg.low_priority,
            ..Default::default()
        };
        Arc::new(IoGuardShared {
            config: Mutex::new(cfg),
            telemetry: Mutex::new(initial_telemetry),
            config_path,
            supervisor,
            started: AtomicBool::new(false),
        })
    });

    if !shared.started.swap(true, Ordering::SeqCst) {
        let worker_shared = shared.clone();
        let _ = std::thread::Builder::new()
            .name("minus-io-guard".to_string())
            .spawn(move || run_io_guard_loop(worker_shared));
    }
}

pub fn ensure_io_guard_for_state(state: &crate::AppState) {
    ensure_io_guard_started(&state.paths.data_dir, state.supervisor.clone());
}

pub fn get_io_guard_status(state: &crate::AppState) -> Value {
    ensure_io_guard_for_state(state);
    if let Some(shared) = IO_GUARD.get() {
        let cfg = shared.config.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let mut tel = shared
            .telemetry
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        tel.enabled = cfg.enabled;
        tel.max_mb_s = cfg.max_mb_s;
        tel.low_priority = cfg.low_priority;
        return json!({
            "ok": true,
            "supported": cfg!(windows),
            "config": cfg,
            "telemetry": tel,
        });
    }
    json!({
        "ok": false,
        "supported": cfg!(windows),
        "error": "SSD koruma servisi başlatılamadı."
    })
}

pub fn update_io_guard_config(state: &crate::AppState, patch: &Value) -> Value {
    ensure_io_guard_for_state(state);
    let Some(shared) = IO_GUARD.get() else {
        return json!({ "ok": false, "error": "SSD koruma servisi başlatılamadı." });
    };

    let updated = {
        let mut cfg = shared.config.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(en) = patch.get("enabled").and_then(|v| v.as_bool()) {
            cfg.enabled = en;
        }
        if let Some(lp) = patch.get("low_priority").and_then(|v| v.as_bool()) {
            cfg.low_priority = lp;
        }
        if let Some(mb) = patch.get("max_mb_s").and_then(|v| {
            v.as_u64()
                .or_else(|| v.as_f64().map(|f| f.round().max(0.0) as u64))
                .or_else(|| v.as_str().and_then(|s| s.trim().parse::<u64>().ok()))
        }) {
            cfg.max_mb_s = (mb as u32).clamp(IO_GUARD_MIN_MB_S, IO_GUARD_MAX_MB_S);
        }
        *cfg = cfg.clone().normalized();
        cfg.clone()
    };

    let save_res = save_io_guard_config(&shared.config_path, &updated);
    {
        let mut tel = shared.telemetry.lock().unwrap_or_else(|e| e.into_inner());
        tel.enabled = updated.enabled;
        tel.max_mb_s = updated.max_mb_s;
        tel.low_priority = updated.low_priority;
        if patch
            .get("reset_stats")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
        {
            tel.peak_mb_s = 0.0;
            tel.pause_count = 0;
            tel.pause_ms_total = 0;
        }
    }

    match save_res {
        Ok(()) => get_io_guard_status(state),
        Err(e) => json!({ "ok": false, "error": e, "config": updated }),
    }
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn run_io_guard_loop(shared: Arc<IoGuardShared>) {
    let mut prev_counters: HashMap<u32, (u64, u64)> = HashMap::new();
    let mut deprioritized_pids: HashSet<u32> = HashSet::new();
    let mut rate_window: VecDeque<(Instant, u64, u64)> = VecDeque::new();
    let mut debt_bytes: f64 = 0.0;
    let mut sustained_over_ms: u64 = 0;
    let mut last_tick = Instant::now();
    let mut last_throttle_at: Option<Instant> = None;
    let mut total_read_bytes: u64 = 0;
    let mut total_write_bytes: u64 = 0;
    let mut peak_mb_s: f64 = 0.0;
    let mut pause_count: u64 = 0;
    let mut pause_ms_total: u64 = 0;

    loop {
        let cfg = shared.config.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let snap = shared.supervisor.snapshot();
        let mut root_pids: Vec<u32> = Vec::new();
        let mut engine_names: Vec<String> = Vec::new();
        for p in snap {
            if p.alive && (p.name == "strata-server" || p.name == "llama-server") {
                root_pids.push(p.pid);
                engine_names.push(p.name);
            }
        }

        if root_pids.is_empty() {
            prev_counters.clear();
            deprioritized_pids.clear();
            rate_window.clear();
            debt_bytes = 0.0;
            sustained_over_ms = 0;
            last_throttle_at = None;
            {
                let mut tel = shared.telemetry.lock().unwrap_or_else(|e| e.into_inner());
                tel.enabled = cfg.enabled;
                tel.max_mb_s = cfg.max_mb_s;
                tel.low_priority = cfg.low_priority;
                tel.active = false;
                tel.throttling = false;
                tel.read_mb_s = 0.0;
                tel.write_mb_s = 0.0;
                tel.total_mb_s = 0.0;
                tel.tracked_pids.clear();
                tel.engine_names.clear();
            }
            last_tick = Instant::now();
            std::thread::sleep(Duration::from_millis(SAMPLE_INTERVAL_IDLE_MS));
            continue;
        }

        let (all_pids, child_pids) = win_io::collect_process_tree(&root_pids);
        let live_set: HashSet<u32> = all_pids.iter().copied().collect();
        prev_counters.retain(|pid, _| live_set.contains(pid));
        deprioritized_pids.retain(|pid| live_set.contains(pid));

        // Öncelik yönetimi (koruma + low_priority açıkken düşür, kapatılınca normale döndür)
        if cfg.enabled && cfg.low_priority {
            for &pid in &all_pids {
                if deprioritized_pids.insert(pid) {
                    win_io::set_process_low_priority(pid, true);
                }
            }
        } else if !deprioritized_pids.is_empty() {
            for pid in deprioritized_pids.drain() {
                win_io::set_process_low_priority(pid, false);
            }
        }

        // Tüm süreç ağacının okuma/yazma bayt artışını ölç
        let now = Instant::now();
        let dt_sec = now.duration_since(last_tick).as_secs_f64().max(0.05);
        last_tick = now;

        let mut delta_read: u64 = 0;
        let mut delta_write: u64 = 0;
        for &pid in &all_pids {
            if let Some((r, w)) = win_io::get_process_io_counters(pid) {
                if let Some(&(pr, pw)) = prev_counters.get(&pid) {
                    delta_read = delta_read.saturating_add(r.saturating_sub(pr));
                    delta_write = delta_write.saturating_add(w.saturating_sub(pw));
                }
                prev_counters.insert(pid, (r, w));
            }
        }

        total_read_bytes = total_read_bytes.saturating_add(delta_read);
        total_write_bytes = total_write_bytes.saturating_add(delta_write);

        // Gerçek sürekli hız (duraklatma süreleri dahil 1.2s kayan pencere)
        rate_window.push_back((now, delta_read, delta_write));
        let cutoff = now.checked_sub(Duration::from_millis(RATE_WINDOW_MS)).unwrap_or(now);
        while let Some(&(ts, _, _)) = rate_window.front() {
            if ts < cutoff {
                rate_window.pop_front();
            } else {
                break;
            }
        }
        let win_read: u64 = rate_window.iter().map(|&(_, r, _)| r).sum();
        let win_write: u64 = rate_window.iter().map(|&(_, _, w)| w).sum();
        let win_span = rate_window
            .front()
            .map(|&(ts, _, _)| now.duration_since(ts).as_secs_f64())
            .unwrap_or(dt_sec)
            .max(0.5);
        let read_mb_s = (win_read as f64) / (1024.0 * 1024.0) / win_span;
        let write_mb_s = (win_write as f64) / (1024.0 * 1024.0) / win_span;
        let total_mb_s = read_mb_s + write_mb_s;
        if total_mb_s > peak_mb_s {
            peak_mb_s = total_mb_s;
        }

        if cfg.enabled {
            let dt_ms = (dt_sec * 1000.0).round() as u64;
            sustained_over_ms =
                update_sustained_over_ms(sustained_over_ms, total_mb_s, cfg.max_mb_s, dt_ms);
            if sustained_over_ms >= IO_GUARD_BURST_GRACE_MS {
                let delta_total = delta_read.saturating_add(delta_write);
                let (next_debt, pause_ms) =
                    compute_throttle_step(debt_bytes, delta_total, dt_sec, cfg.max_mb_s);
                debt_bytes = next_debt;

                if pause_ms > 0 {
                    // Varsa önce asıl motor alt süreçlerini (C++ backend) frenle; Python HTTP katmanı yanıt vermeye devam etsin
                    let targets = if !child_pids.is_empty() {
                        &child_pids
                    } else {
                        &all_pids
                    };
                    {
                        let _guard = win_io::SuspendGuard::suspend_pids(targets);
                        let mut slept = 0u64;
                        while slept < pause_ms {
                            let step = (pause_ms - slept).min(20);
                            std::thread::sleep(Duration::from_millis(step));
                            slept += step;
                            let still_enabled = shared
                                .config
                                .lock()
                                .unwrap_or_else(|e| e.into_inner())
                                .enabled;
                            if !still_enabled {
                                break;
                            }
                        }
                        // _guard burada Drop olur ve tüm PID'leri garanti NtResumeProcess ile devam ettirir
                    }
                    // Uyuma süresini bir sonraki dt_sec hesabında çifte kredi olarak düşmemek için last_tick'i sıfırla
                    last_tick = Instant::now();
                    pause_count = pause_count.saturating_add(1);
                    pause_ms_total = pause_ms_total.saturating_add(pause_ms);
                    last_throttle_at = Some(last_tick);
                }
            } else {
                debt_bytes = 0.0;
            }
        } else {
            debt_bytes = 0.0;
            sustained_over_ms = 0;
        }

        let throttling = cfg.enabled
            && last_throttle_at
                .map(|t| t.elapsed() < Duration::from_millis(1500))
                .unwrap_or(false);

        {
            let mut tel = shared.telemetry.lock().unwrap_or_else(|e| e.into_inner());
            tel.enabled = cfg.enabled;
            tel.max_mb_s = cfg.max_mb_s;
            tel.low_priority = cfg.low_priority;
            tel.active = true;
            tel.throttling = throttling;
            tel.read_mb_s = round2(read_mb_s);
            tel.write_mb_s = round2(write_mb_s);
            tel.total_mb_s = round2(total_mb_s);
            tel.peak_mb_s = round2(peak_mb_s);
            tel.total_read_gb = round2((total_read_bytes as f64) / (1024.0 * 1024.0 * 1024.0));
            tel.total_write_gb = round2((total_write_bytes as f64) / (1024.0 * 1024.0 * 1024.0));
            tel.pause_count = pause_count;
            tel.pause_ms_total = pause_ms_total;
            tel.tracked_pids = all_pids;
            tel.engine_names = engine_names;
        }

        std::thread::sleep(Duration::from_millis(SAMPLE_INTERVAL_ACTIVE_MS));
    }
}

#[cfg(windows)]
mod win_io {
    use std::collections::{HashMap, HashSet};
    use std::ffi::c_void;
    use std::sync::OnceLock;

    type Handle = *mut c_void;
    const INVALID_HANDLE_VALUE: Handle = -1isize as Handle;
    const TH32CS_SNAPPROCESS: u32 = 0x0000_0002;
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    const PROCESS_SET_INFORMATION: u32 = 0x0200;
    const PROCESS_SUSPEND_RESUME: u32 = 0x0800;
    const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;
    const NORMAL_PRIORITY_CLASS: u32 = 0x0000_0020;
    const PROCESS_IO_PRIORITY_CLASS: u32 = 33;
    const IO_PRIORITY_VERY_LOW: u32 = 0;
    const IO_PRIORITY_NORMAL: u32 = 2;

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

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateToolhelp32Snapshot(dw_flags: u32, th32_process_id: u32) -> Handle;
        fn Process32FirstW(h_snapshot: Handle, lppe: *mut ProcessEntry32W) -> i32;
        fn Process32NextW(h_snapshot: Handle, lppe: *mut ProcessEntry32W) -> i32;
        fn OpenProcess(dw_desired_access: u32, b_inherit_handle: i32, dw_process_id: u32) -> Handle;
        fn CloseHandle(h_object: Handle) -> i32;
        fn GetProcessIoCounters(h_process: Handle, lp_io_counters: *mut IoCounters) -> i32;
        fn SetPriorityClass(h_process: Handle, dw_priority_class: u32) -> i32;
        fn GetModuleHandleA(lp_module_name: *const u8) -> Handle;
        fn GetProcAddress(h_module: Handle, lp_proc_name: *const u8) -> *const c_void;
    }

    type NtProcessFn = unsafe extern "system" fn(Handle) -> i32;
    type NtSetInfoFn = unsafe extern "system" fn(Handle, u32, *const c_void, u32) -> i32;

    struct NtApi {
        suspend: Option<NtProcessFn>,
        resume: Option<NtProcessFn>,
        set_info: Option<NtSetInfoFn>,
    }

    unsafe impl Send for NtApi {}
    unsafe impl Sync for NtApi {}

    fn nt_api() -> &'static NtApi {
        static API: OnceLock<NtApi> = OnceLock::new();
        API.get_or_init(|| unsafe {
            let ntdll = GetModuleHandleA(b"ntdll.dll\0".as_ptr());
            if ntdll.is_null() {
                return NtApi {
                    suspend: None,
                    resume: None,
                    set_info: None,
                };
            }
            let p_sus = GetProcAddress(ntdll, b"NtSuspendProcess\0".as_ptr());
            let p_res = GetProcAddress(ntdll, b"NtResumeProcess\0".as_ptr());
            let p_set = GetProcAddress(ntdll, b"NtSetInformationProcess\0".as_ptr());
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
                set_info: if p_set.is_null() {
                    None
                } else {
                    Some(std::mem::transmute::<*const c_void, NtSetInfoFn>(p_set))
                },
            }
        })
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

    pub fn set_process_low_priority(pid: u32, low: bool) {
        unsafe {
            let h = OpenProcess(PROCESS_SET_INFORMATION, 0, pid);
            if h.is_null() {
                return;
            }
            let prio = if low {
                BELOW_NORMAL_PRIORITY_CLASS
            } else {
                NORMAL_PRIORITY_CLASS
            };
            let _ = SetPriorityClass(h, prio);
            if let Some(set_info) = nt_api().set_info {
                let io_prio: u32 = if low {
                    IO_PRIORITY_VERY_LOW
                } else {
                    IO_PRIORITY_NORMAL
                };
                let _ = set_info(
                    h,
                    PROCESS_IO_PRIORITY_CLASS,
                    (&io_prio as *const u32).cast::<c_void>(),
                    std::mem::size_of::<u32>() as u32,
                );
            }
            CloseHandle(h);
        }
    }

    /// RAII askıya alma koruması: Drop anında tüm askıya alınan süreçleri garanti olarak devam ettirir.
    pub struct SuspendGuard {
        handles: Vec<Handle>,
    }

    impl SuspendGuard {
        pub fn suspend_pids(pids: &[u32]) -> Self {
            let mut handles = Vec::new();
            let api = nt_api();
            let (Some(suspend_fn), Some(_resume_fn)) = (api.suspend, api.resume) else {
                return Self { handles };
            };
            for &pid in pids {
                unsafe {
                    let h = OpenProcess(PROCESS_SUSPEND_RESUME, 0, pid);
                    if !h.is_null() {
                        if suspend_fn(h) == 0 {
                            handles.push(h);
                        } else {
                            CloseHandle(h);
                        }
                    }
                }
            }
            Self { handles }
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
        }
    }
}

#[cfg(not(windows))]
mod win_io {
    pub fn collect_process_tree(roots: &[u32]) -> (Vec<u32>, Vec<u32>) {
        (roots.to_vec(), Vec::new())
    }
    pub fn get_process_io_counters(_pid: u32) -> Option<(u64, u64)> {
        None
    }
    pub fn set_process_low_priority(_pid: u32, _low: bool) {}
    pub struct SuspendGuard;
    impl SuspendGuard {
        pub fn suspend_pids(_pids: &[u32]) -> Self {
            Self
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn io_guard_config_clamp_and_persistence() {
        let low = IoGuardConfig {
            enabled: true,
            max_mb_s: 5,
            low_priority: true,
        }
        .normalized();
        assert_eq!(low.max_mb_s, IO_GUARD_MIN_MB_S);

        let high = IoGuardConfig {
            enabled: true,
            max_mb_s: 99999,
            low_priority: false,
        }
        .normalized();
        assert_eq!(high.max_mb_s, IO_GUARD_MAX_MB_S);

        let tmp = std::env::temp_dir().join(format!(
            "minus_io_guard_test_{}.json",
            std::process::id()
        ));
        save_io_guard_config(&tmp, &low).expect("save should succeed");
        let loaded = load_io_guard_config(&tmp);
        assert_eq!(loaded, low);
        let _ = fs::remove_file(&tmp);
    }

    #[test]
    fn io_guard_token_bucket_throttles_excess_and_caps_pause() {
        // Limit 100 MB/s, 0.15s penceresinde 15 MB izinli; 150 MB okunursa frenleme tetiklenmeli ama <= 350ms kalmalı
        let (debt, pause_ms) = compute_throttle_step(0.0, 150 * 1024 * 1024, 0.15, 100);
        assert!(pause_ms >= MIN_SINGLE_PAUSE_MS && pause_ms <= MAX_SINGLE_PAUSE_MS);
        assert!(debt >= 0.0);

        // Limit altındaki okuma (5 MB / 0.15s < 15 MB) frenleme yapmamalı
        let (debt2, pause2) = compute_throttle_step(0.0, 5 * 1024 * 1024, 0.15, 100);
        assert_eq!(pause2, 0);
        assert_eq!(debt2, 0.0);
    }

    #[cfg(windows)]
    #[test]
    fn io_guard_windows_self_io_and_tree() {
        let my_pid = std::process::id();
        let (all, _kids) = win_io::collect_process_tree(&[my_pid]);
        assert!(all.contains(&my_pid));
        let counters = win_io::get_process_io_counters(my_pid);
        assert!(counters.is_some(), "GetProcessIoCounters mevcut süreç için dönmeli");
    }

    #[cfg(windows)]
    #[test]
    fn io_guard_suspend_guard_resumes_child_cleanly() {
        use std::process::{Command, Stdio};
        let mut child = Command::new("cmd")
            .args(["/C", "ping -n 4 127.0.0.1 >NUL"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("test child spawn");
        let pid = child.id();
        {
            let _guard = win_io::SuspendGuard::suspend_pids(&[pid]);
            std::thread::sleep(Duration::from_millis(40));
        }
        // Drop sonrası süreç hâlâ canlı olmalı ve temizce sonlandırılabilmeli
        assert!(matches!(child.try_wait(), Ok(None)));
        let _ = child.kill();
        let _ = child.wait();
    }

    #[cfg(windows)]
    #[test]
    fn io_guard_live_disk_io_throttles_real_process() {
        use std::io::Write;
        use std::process::{Command, Stdio};

        let tmp_bin = std::env::temp_dir().join(format!(
            "minus_io_guard_live_{}.bin",
            std::process::id()
        ));
        {
            let mut f = fs::File::create(&tmp_bin).expect("temp test bin create");
            let chunk = vec![0x5Au8; 1024 * 1024]; // 1 MB
            for _ in 0..64 {
                f.write_all(&chunk).expect("write 64 MB");
            }
            let _ = f.flush();
        }

        let total_mb: f64 = 1280.0; // 20 x 64 MB = 1.28 GB gerçek okuma
        let ps_reader = format!(
            "$p='{}'; $buf=New-Object byte[] (1024*1024); for($i=0;$i -lt 20;$i++){{ $fs=[System.IO.File]::OpenRead($p); while($fs.Read($buf,0,$buf.Length) -gt 0){{}}; $fs.Close() }}",
            tmp_bin.display()
        );

        // 1) Koruma KAPALI: 1.28 GB sınırsız okuma ölçümü
        let t_free = Instant::now();
        let status_free = Command::new("powershell")
            .args(["-NoProfile", "-Command", &ps_reader])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .expect("unthrottled reader");
        assert!(status_free.success(), "sınırsız okuyucu hata verdi");
        let free_ms = t_free.elapsed().as_millis() as u64;
        let free_mb_s = total_mb / (free_ms.max(1) as f64 / 1000.0);

        // 2) Koruma AÇIK (Limit = 200 MB/s): aynı 1.28 GB okumayı 40ms hassasiyetli watchdog ile frenle
        let t_lim = Instant::now();
        let mut child = Command::new("powershell")
            .args(["-NoProfile", "-Command", &ps_reader])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("throttled reader spawn");
        let root_pid = child.id();

        let mut prev_counters: HashMap<u32, (u64, u64)> = HashMap::new();
        let mut debt_bytes: f64 = 0.0;
        let mut last_tick = Instant::now();
        let mut pause_count: u64 = 0;
        let mut pause_ms_total: u64 = 0;
        let mut total_measured_bytes: u64 = 0;

        loop {
            if let Ok(Some(exit_status)) = child.try_wait() {
                assert!(exit_status.success(), "frenlenen okuyucu temiz bitmeli");
                break;
            }
            let (all_pids, child_pids) = win_io::collect_process_tree(&[root_pid]);
            let now = Instant::now();
            let dt_sec = now.duration_since(last_tick).as_secs_f64().max(0.02);
            last_tick = now;

            let mut delta_total: u64 = 0;
            for &pid in &all_pids {
                if let Some((r, w)) = win_io::get_process_io_counters(pid) {
                    if let Some(&(pr, pw)) = prev_counters.get(&pid) {
                        delta_total = delta_total
                            .saturating_add(r.saturating_sub(pr))
                            .saturating_add(w.saturating_sub(pw));
                    }
                    prev_counters.insert(pid, (r, w));
                }
            }
            total_measured_bytes = total_measured_bytes.saturating_add(delta_total);

            let (next_debt, pause_ms) = compute_throttle_step(debt_bytes, delta_total, dt_sec, 200);
            debt_bytes = next_debt;
            if pause_ms > 0 {
                let targets = if !child_pids.is_empty() {
                    &child_pids
                } else {
                    &all_pids
                };
                {
                    let _guard = win_io::SuspendGuard::suspend_pids(targets);
                    std::thread::sleep(Duration::from_millis(pause_ms));
                }
                last_tick = Instant::now();
                pause_count += 1;
                pause_ms_total += pause_ms;
            }
            std::thread::sleep(Duration::from_millis(SAMPLE_INTERVAL_ACTIVE_MS));
        }

        let lim_ms = t_lim.elapsed().as_millis() as u64;
        let lim_mb_s = total_mb / (lim_ms.max(1) as f64 / 1000.0);
        let _ = fs::remove_file(&tmp_bin);

        println!(
            "LIVE_IO_GUARD_BENCH: 1280MB | unthrottled={}ms ({:.1} MB/s) | throttled_200mbs={}ms ({:.1} MB/s) | measured={:.1} MB | pauses={} ({}ms)",
            free_ms,
            free_mb_s,
            lim_ms,
            lim_mb_s,
            total_measured_bytes as f64 / (1024.0 * 1024.0),
            pause_count,
            pause_ms_total
        );

        assert!(
            total_measured_bytes >= 800 * 1024 * 1024,
            "GetProcessIoCounters gerçek okumayı ölçmeli (ölçülen={} MB)",
            total_measured_bytes / (1024 * 1024)
        );
        assert!(pause_count >= 3, "Frenleme en az 3 kez tetiklenmeli (gerçek={pause_count})");
        assert!(
            lim_mb_s < 650.0 && lim_mb_s < free_mb_s * 0.65,
            "Mikro-frenleme hızı yumuşakça düşürmeli (sınırsız={free_mb_s:.1}, frenli={lim_mb_s:.1})"
        );
    }

    #[test]
    fn io_guard_10s_burst_grace_allows_short_bursts_and_throttles_sustained() {
        let mut s = 0u64;
        // 9.5 saniye boyunca 1200 MB/s okuma -> henüz 10 sn eşiğine ulaşmadı (0 fren)
        for _ in 0..95 {
            s = update_sustained_over_ms(s, 1200.0, 800, 100);
        }
        assert_eq!(s, 9500);
        assert!(s < IO_GUARD_BURST_GRACE_MS);

        // 0.5 saniye daha devam edince 10 sn eşiği geçilir -> fren devrede
        for _ in 0..5 {
            s = update_sustained_over_ms(s, 1200.0, 800, 100);
        }
        assert!(s >= IO_GUARD_BURST_GRACE_MS);

        // Limit altına (<= %85) inince sayaç 2x hızla soğur
        s = update_sustained_over_ms(s, 400.0, 800, 2000);
        assert_eq!(s, 6000);
    }
}

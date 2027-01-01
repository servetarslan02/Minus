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
/// Bu süre dolana kadar okuma ve yazma sınırsızdır; koruma yalnızca daha uzun süren yüklenmede, disk ısınmışsa devreye girer.
pub const IO_GUARD_BURST_GRACE_MS: u64 = 6_000;
const MAX_SINGLE_PAUSE_MS: u64 = 60;
const MIN_SINGLE_PAUSE_MS: u64 = 20;
const SAMPLE_INTERVAL_ACTIVE_MS: u64 = 25;
const SAMPLE_INTERVAL_IDLE_MS: u64 = 200;
const TREE_KEPT: Duration = Duration::from_secs(1);
const RATE_WINDOW_MS: u64 = 1200;
/// Disk, üreticisinin uyarı sıcaklığına bu kadar derece yaklaşınca sıcak sayılır; ancak ikinci değer kadar soğuyunca bırakılır.
const HOT_MARGIN_C: i32 = 8;
const COOL_MARGIN_C: i32 = 12;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct IoGuardConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_max_mb_s")]
    pub max_mb_s: u32,
}

fn default_max_mb_s() -> u32 {
    IO_GUARD_DEFAULT_MB_S
}

impl Default for IoGuardConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            max_mb_s: IO_GUARD_DEFAULT_MB_S,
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
    pub active: bool,
    pub throttling: bool,
    pub read_bytes_s: u64,
    pub write_bytes_s: u64,
    pub read_mb_s: f64,
    pub write_mb_s: f64,
    pub total_mb_s: f64,
    pub peak_mb_s: f64,
    pub engine_read_mb_s: f64,
    pub engine_write_mb_s: f64,
    pub total_read_gb: f64,
    pub total_write_gb: f64,
    pub pause_count: u64,
    pub pause_ms_total: u64,
    pub tracked_pids: Vec<u32>,
    pub engine_names: Vec<String>,
    /// Motorun okuduğu diskin sıcaklığı ve üreticinin uyarı sınırı; sürücü bildirmiyorsa boş kalır.
    pub disk_temp_c: Option<i32>,
    pub disk_limit_c: Option<i32>,
}

struct IoGuardShared {
    config: Mutex<IoGuardConfig>,
    telemetry: Mutex<IoGuardTelemetry>,
    persist_lock: Mutex<()>,
    config_path: PathBuf,
    supervisor: Arc<ProcessSupervisor>,
    strata_port: u16,
    llama_port: u16,
    started: AtomicBool,
    reset_requested: AtomicBool,
    shutdown: AtomicBool,
}

static IO_GUARD: OnceLock<Arc<IoGuardShared>> = OnceLock::new();

pub fn load_io_guard_config(path: &Path) -> IoGuardConfig {
    match fs::read_to_string(path) {
        Ok(raw) if !raw.trim().is_empty() => match serde_json::from_str::<IoGuardConfig>(&raw) {
            Ok(cfg) => cfg.normalized(),
            Err(e) => {
                eprintln!("[minus-io-guard] io_guard.json bozuk ({e}); varsayılan ayarlar kullanılıyor.");
                IoGuardConfig::default()
            }
        },
        _ => IoGuardConfig::default(),
    }
}

pub fn save_io_guard_config(path: &Path, cfg: &IoGuardConfig) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let normalized = cfg.clone().normalized();
    let payload = serde_json::to_string_pretty(&normalized)
        .map_err(|e| format!("io_guard JSON hatası: {e}"))?;
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = path.with_file_name(format!(".io_guard.{}.{seq}.tmp", std::process::id()));
    fs::write(&tmp, &payload).map_err(|e| format!("io_guard geçici dosyaya yazılamadı: {e}"))?;
    if fs::rename(&tmp, path).is_err() {
        let res = fs::write(path, &payload);
        let _ = fs::remove_file(&tmp);
        res.map_err(|e| format!("io_guard yazılamadı: {e}"))?;
    }
    Ok(())
}

/// Sürekli limit aşımı sayacı (6 sn sınırsız süre için saf fonksiyon).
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

/// Motorun SSD'den gerçekten aktardığı bayt. Süreç sayacı tek başına yanıltır: bellek eşlemeyle okunan modeli hiç saymaz,
/// diske inmeden önbellekten gelen okumayı ise sayar. Bu yüzden diskin kendi sayacı tavandır; motor sayfa hatasıyla
/// okuyorsa disk trafiği ona yazılır. Diskin sayacı okunamıyorsa süreç sayacı kullanılır.
pub fn engine_disk_bytes(counted: u64, paged: u64, disk: Option<u64>) -> u64 {
    match disk {
        Some(disk) => counted.saturating_add(paged).min(disk),
        None => counted,
    }
}

/// Frenleme gerekir mi? Disk sıcaklığını bildiriyorsa yalnızca uyarı sınırına yaklaşınca; bildirmiyorsa yük süresi tek ölçüdür.
pub fn disk_needs_rest(was_hot: bool, heat: Option<(i32, i32)>) -> bool {
    heat.is_none_or(|(now, limit)| limit - now <= if was_hot { COOL_MARGIN_C } else { HOT_MARGIN_C })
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

pub fn ensure_io_guard_started_with_ports(
    data_dir: &Path,
    supervisor: Arc<ProcessSupervisor>,
    strata_port: u16,
    llama_port: u16,
) {
    let shared = IO_GUARD.get_or_init(|| {
        let config_path = data_dir.join("io_guard.json");
        let cfg = load_io_guard_config(&config_path);
        let initial_telemetry = IoGuardTelemetry {
            enabled: cfg.enabled,
            max_mb_s: cfg.max_mb_s,
            ..Default::default()
        };
        Arc::new(IoGuardShared {
            config: Mutex::new(cfg),
            telemetry: Mutex::new(initial_telemetry),
            persist_lock: Mutex::new(()),
            config_path,
            supervisor,
            strata_port,
            llama_port,
            started: AtomicBool::new(false),
            reset_requested: AtomicBool::new(false),
            shutdown: AtomicBool::new(false),
        })
    });

    if !shared.started.swap(true, Ordering::SeqCst) {
        shared.shutdown.store(false, Ordering::Release);
        // Önceki bir ani çökmede askıda kalmış olabilecek motor PID'lerini kurtar
        #[cfg(windows)]
        {
            let recovered = win_io::recover_orphaned_suspended_pids();
            if recovered > 0 {
                eprintln!("[minus-io-guard] Önceki oturumdan askıda kalan {recovered} süreç devam ettirildi.");
            }
        }
        let worker_shared = shared.clone();
        if std::thread::Builder::new()
            .name("minus-io-guard".to_string())
            .spawn(move || run_io_guard_loop(worker_shared))
            .is_err()
        {
            shared.started.store(false, Ordering::Release);
        }
    }
}

pub fn ensure_io_guard_for_state(state: &crate::AppState) {
    ensure_io_guard_started_with_ports(
        &state.paths.data_dir,
        state.supervisor.clone(),
        state.paths.strata_port,
        state.paths.llama_port,
    );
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
        if let Some(mb) = patch.get("max_mb_s").and_then(clamp_io_guard_max_mb_s) {
            cfg.max_mb_s = mb;
        }
        *cfg = cfg.clone().normalized();
        cfg.clone()
    };

    let save_res = {
        let _persist_guard = shared.persist_lock.lock().unwrap_or_else(|e| e.into_inner());
        save_io_guard_config(&shared.config_path, &updated)
    };
    {
        let mut tel = shared.telemetry.lock().unwrap_or_else(|e| e.into_inner());
        tel.enabled = updated.enabled;
        tel.max_mb_s = updated.max_mb_s;
        if patch
            .get("reset_stats")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
        {
            shared.reset_requested.store(true, Ordering::Release);
            tel.peak_mb_s = 0.0;
            tel.pause_count = 0;
            tel.pause_ms_total = 0;
            tel.total_read_gb = 0.0;
            tel.total_write_gb = 0.0;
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
    let mut prev_paged: HashMap<u32, u64> = HashMap::new();
    let mut rate_window: VecDeque<(Instant, u64, u64, u64)> = VecDeque::new();
    let mut prev_disk: Option<u64> = None;
    let mut debt_bytes: f64 = 0.0;
    let mut sustained_over_ms: u64 = 0;
    let mut last_tick = Instant::now();
    let mut last_throttle_at: Option<Instant> = None;
    let mut total_read_bytes: u64 = 0;
    let mut total_write_bytes: u64 = 0;
    let mut peak_mb_s: f64 = 0.0;
    let mut pause_count: u64 = 0;
    let mut pause_ms_total: u64 = 0;
    let mut cached_ext_roots: Vec<(u32, String)> = Vec::new();
    let mut last_ext_scan: Option<Instant> = None;
    let mut sys_disk = win_io::SystemDiskMonitor::new();
    let mut hot = false;
    // Bütün süreçleri listelemek pahalıdır; motorun süreç ağacı saniyede bir yenilenir.
    let mut tree: Option<(Instant, Vec<u32>)> = None;
    let (mut tree_all, mut tree_children): (Vec<u32>, Vec<u32>) = Default::default();

    while !shared.shutdown.load(Ordering::Acquire) {
        if shared.reset_requested.swap(false, Ordering::AcqRel) {
            peak_mb_s = 0.0;
            pause_count = 0;
            pause_ms_total = 0;
            total_read_bytes = 0;
            total_write_bytes = 0;
        }
        let cfg = shared.config.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let (sys_read_mb_s, sys_write_mb_s) = sys_disk.sample();
        let heat = sys_disk.busiest_heat();
        hot = disk_needs_rest(hot, heat);
        let snap = shared.supervisor.snapshot();
        let mut root_pids: Vec<u32> = Vec::new();
        let mut engine_names: Vec<String> = Vec::new();
        for p in snap {
            if p.alive && (p.name == "strata-server" || p.name == "llama-server") {
                root_pids.push(p.pid);
                engine_names.push(p.name);
            }
        }

        // Minus yeniden başlatıldığında ayakta kalan veya harici başlatılan Strata / llama-server süreçlerini de yakala
        if root_pids.is_empty() {
            if last_ext_scan
                .map(|t| t.elapsed() >= Duration::from_millis(1200))
                .unwrap_or(true)
            {
                cached_ext_roots =
                    win_io::discover_external_engine_pids(shared.strata_port, shared.llama_port);
                last_ext_scan = Some(Instant::now());
            }
            for (pid, name) in &cached_ext_roots {
                if !root_pids.contains(pid) {
                    root_pids.push(*pid);
                    if !engine_names.contains(name) {
                        engine_names.push(name.clone());
                    }
                }
            }
        } else {
            cached_ext_roots.clear();
        }

        if root_pids.is_empty() {
            prev_counters.clear();
            prev_paged.clear();
            prev_disk = None;
            rate_window.clear();
            debt_bytes = 0.0;
            sustained_over_ms = 0;
            last_throttle_at = None;
            last_tick = Instant::now();
            let sys_total_mb_s = sys_read_mb_s + sys_write_mb_s;
            if sys_total_mb_s > peak_mb_s {
                peak_mb_s = sys_total_mb_s;
            }
            {
                let mut tel = shared.telemetry.lock().unwrap_or_else(|e| e.into_inner());
                tel.enabled = cfg.enabled;
                tel.max_mb_s = cfg.max_mb_s;
                (tel.disk_temp_c, tel.disk_limit_c) = heat.unzip();
                tel.active = false;
                tel.throttling = false;
                tel.read_bytes_s = (sys_read_mb_s * 1_048_576.0).max(0.0).round() as u64;
                tel.write_bytes_s = (sys_write_mb_s * 1_048_576.0).max(0.0).round() as u64;
                tel.read_mb_s = round2(sys_read_mb_s);
                tel.write_mb_s = round2(sys_write_mb_s);
                tel.total_mb_s = round2(sys_total_mb_s);
                tel.peak_mb_s = round2(peak_mb_s);
                tel.engine_read_mb_s = 0.0;
                tel.engine_write_mb_s = 0.0;
                tel.total_read_gb = round2((total_read_bytes as f64) / (1024.0 * 1024.0 * 1024.0));
                tel.total_write_gb = round2((total_write_bytes as f64) / (1024.0 * 1024.0 * 1024.0));
                tel.tracked_pids.clear();
                tel.engine_names.clear();
            }
            std::thread::sleep(Duration::from_millis(SAMPLE_INTERVAL_IDLE_MS));
            continue;
        }

        if tree.as_ref().is_none_or(|(at, roots)| *roots != root_pids || at.elapsed() >= TREE_KEPT) {
            (tree_all, tree_children) = win_io::collect_process_tree(&root_pids);
            tree = Some((Instant::now(), root_pids));
        }
        let (all_pids, child_pids) = (tree_all.clone(), tree_children.clone());
        let live_set: HashSet<u32> = all_pids.iter().copied().collect();
        prev_counters.retain(|pid, _| live_set.contains(pid));
        prev_paged.retain(|pid, _| live_set.contains(pid));

        // Tüm süreç ağacının okuma/yazma bayt artışını ölç
        let now = Instant::now();
        let dt_sec = now.duration_since(last_tick).as_secs_f64().clamp(0.015, 5.0);
        last_tick = now;

        let mut delta_read: u64 = 0;
        let mut delta_write: u64 = 0;
        let mut delta_paged: u64 = 0;
        for &pid in &all_pids {
            if let Some(paged) = win_io::paged_bytes(pid)
                && let Some(before) = prev_paged.insert(pid, paged)
            {
                delta_paged = delta_paged.saturating_add(paged.saturating_sub(before));
            }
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

        let disk = sys_disk.total_bytes();
        let delta_disk = disk.zip(prev_disk).map(|(now, before)| now.saturating_sub(before));
        prev_disk = disk;
        let delta_total = engine_disk_bytes(delta_read.saturating_add(delta_write), delta_paged, delta_disk);

        // Gerçek sürekli hız (duraklatma süreleri dahil 1.2s kayan pencere)
        rate_window.push_back((now, delta_total, delta_read, delta_write));
        let cutoff = now.checked_sub(Duration::from_millis(RATE_WINDOW_MS)).unwrap_or(now);
        while let Some(&(ts, ..)) = rate_window.front() {
            if ts < cutoff {
                rate_window.pop_front();
            } else {
                break;
            }
        }
        let in_window = |part: fn(&(Instant, u64, u64, u64)) -> u64| rate_window.iter().map(part).fold(0u64, u64::saturating_add);
        let (win_total, win_read, win_write) = (in_window(|s| s.1), in_window(|s| s.2), in_window(|s| s.3));
        let win_span = rate_window
            .front()
            .map(|&(ts, ..)| now.duration_since(ts).as_secs_f64())
            .unwrap_or(dt_sec)
            .max(0.5);
        let read_mb_s = (win_read as f64) / (1024.0 * 1024.0) / win_span;
        let write_mb_s = (win_write as f64) / (1024.0 * 1024.0) / win_span;
        let total_mb_s = (win_total as f64) / (1024.0 * 1024.0) / win_span;

        if cfg.enabled {
            let dt_ms = (dt_sec * 1000.0).round() as u64;
            sustained_over_ms =
                update_sustained_over_ms(sustained_over_ms, total_mb_s, cfg.max_mb_s, dt_ms);
            if hot && sustained_over_ms >= IO_GUARD_BURST_GRACE_MS {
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
                    let mut actual_slept_ms = 0u64;
                    {
                        let _guard = win_io::SuspendGuard::suspend_pids(targets);
                        while actual_slept_ms < pause_ms {
                            let step = (pause_ms - actual_slept_ms).min(20);
                            std::thread::sleep(Duration::from_millis(step));
                            actual_slept_ms = actual_slept_ms.saturating_add(step);
                            let still_enabled = shared
                                .config
                                .lock()
                                .unwrap_or_else(|e| e.into_inner())
                                .enabled;
                            if !still_enabled || shared.shutdown.load(Ordering::Acquire) {
                                break;
                            }
                        }
                        // _guard burada Drop olur ve tüm PID'leri garanti NtResumeProcess ile devam ettirir
                    }
                    // Uyuma süresini bir sonraki dt_sec hesabında çifte kredi olarak düşmemek için last_tick'i sıfırla
                    last_tick = Instant::now();
                    pause_count = pause_count.saturating_add(1);
                    pause_ms_total = pause_ms_total.saturating_add(actual_slept_ms);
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

        // Gösterilen SSD I/O her zaman doğrudan fiziksel diskten (IOCTL_DISK_PERFORMANCE) gelsin;
        // GetProcessIoCounters yalnızca motor hız kısıtlama kararı için dahili kullanılsın.
        let disp_read_mb_s = sys_read_mb_s;
        let disp_write_mb_s = sys_write_mb_s;
        let disp_total_mb_s = disp_read_mb_s + disp_write_mb_s;
        if disp_total_mb_s > peak_mb_s {
            peak_mb_s = disp_total_mb_s;
        }
        {
            let mut tel = shared.telemetry.lock().unwrap_or_else(|e| e.into_inner());
            tel.enabled = cfg.enabled;
            tel.max_mb_s = cfg.max_mb_s;
            (tel.disk_temp_c, tel.disk_limit_c) = heat.unzip();
            tel.active = true;
            tel.throttling = throttling;
            tel.read_bytes_s = (disp_read_mb_s * 1_048_576.0).max(0.0).round() as u64;
            tel.write_bytes_s = (disp_write_mb_s * 1_048_576.0).max(0.0).round() as u64;
            tel.read_mb_s = round2(disp_read_mb_s);
            tel.write_mb_s = round2(disp_write_mb_s);
            tel.total_mb_s = round2(disp_total_mb_s);
            tel.peak_mb_s = round2(peak_mb_s);
            tel.engine_read_mb_s = round2(read_mb_s);
            tel.engine_write_mb_s = round2(write_mb_s);
            tel.total_read_gb = round2((total_read_bytes as f64) / (1024.0 * 1024.0 * 1024.0));
            tel.total_write_gb = round2((total_write_bytes as f64) / (1024.0 * 1024.0 * 1024.0));
            tel.pause_count = pause_count;
            tel.pause_ms_total = pause_ms_total;
            tel.tracked_pids = all_pids;
            tel.engine_names = engine_names;
        }

        // Koruma kapalıyken yalnızca gösterge yenilenir.
        std::thread::sleep(Duration::from_millis(if cfg.enabled { SAMPLE_INTERVAL_ACTIVE_MS } else { SAMPLE_INTERVAL_IDLE_MS }));
    }
    shared.started.store(false, Ordering::Release);
}

/// Arka plan IO Guard iş parçacığına temiz kapanış sinyali gönderir.
pub fn request_io_guard_shutdown() {
    if let Some(shared) = IO_GUARD.get() {
        shared.shutdown.store(true, Ordering::Release);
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

        // 2. Doğrudan strata.exe / llama-server.exe isimli süreçleri de tara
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

        found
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
}

fn clamp_io_guard_max_mb_s(v: &Value) -> Option<u32> {
    v.as_u64()
        .or_else(|| v.as_f64().filter(|f| f.is_finite() && *f >= 0.0).map(|f| f.round() as u64))
        .or_else(|| v.as_str().and_then(|s| s.trim().parse::<u64>().ok()))
        .map(|mb| mb.clamp(IO_GUARD_MIN_MB_S as u64, IO_GUARD_MAX_MB_S as u64) as u32)
}

#[cfg(not(windows))]
mod win_io {
    pub struct SystemDiskMonitor;
    impl SystemDiskMonitor {
        pub fn new() -> Self {
            Self
        }
        pub fn sample(&mut self) -> (f64, f64) {
            (0.0, 0.0)
        }
        pub fn total_bytes(&self) -> Option<u64> {
            None
        }
        pub fn busiest_heat(&mut self) -> Option<(i32, i32)> {
            None
        }
    }
    pub fn discover_external_engine_pids(_strata_port: u16, _llama_port: u16) -> Vec<(u32, String)> {
        Vec::new()
    }
    pub fn collect_process_tree(roots: &[u32]) -> (Vec<u32>, Vec<u32>) {
        (roots.to_vec(), Vec::new())
    }
    pub fn get_process_io_counters(_pid: u32) -> Option<(u64, u64)> {
        None
    }
    pub fn paged_bytes(_pid: u32) -> Option<u64> {
        None
    }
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
    fn t3_01_p2_3_io_guard_loop_exits_on_shutdown() {
        let shared = Arc::new(IoGuardShared {
            config: Mutex::new(IoGuardConfig::default()),
            telemetry: Mutex::new(IoGuardTelemetry::default()),
            persist_lock: Mutex::new(()),
            config_path: std::env::temp_dir().join("minus_io_guard_shutdown_test.json"),
            supervisor: ProcessSupervisor::new(),
            strata_port: 0,
            llama_port: 0,
            started: AtomicBool::new(true),
            reset_requested: AtomicBool::new(false),
            shutdown: AtomicBool::new(true),
        });
        let worker = shared.clone();
        let start = Instant::now();
        let handle = std::thread::spawn(move || run_io_guard_loop(worker));
        handle.join().expect("io_guard loop must join cleanly");
        assert!(start.elapsed() < Duration::from_secs(2));
        assert!(!shared.started.load(Ordering::Acquire));
    }

    #[test]
    fn io_guard_config_clamp_and_persistence() {
        let low = IoGuardConfig {
            enabled: true,
            max_mb_s: 5,
        }
        .normalized();
        assert_eq!(low.max_mb_s, IO_GUARD_MIN_MB_S);

        let high = IoGuardConfig {
            enabled: true,
            max_mb_s: 99999,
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

    /// Eski dosyadaki düşük öncelik alanı motoru sürekli yavaşlatıyordu; artık okunmaz ve dosya yine açılır.
    #[test]
    fn old_low_priority_setting_is_ignored() {
        let cfg: IoGuardConfig = serde_json::from_str(r#"{"enabled":true,"max_mb_s":800,"low_priority":true}"#).unwrap();
        assert_eq!(cfg, IoGuardConfig { enabled: true, max_mb_s: 800 });
    }

    #[test]
    fn a_cool_disk_is_never_slowed() {
        assert!(!disk_needs_rest(false, Some((71, 84))), "8 saniye tam hız okumadan sonraki gerçek değer");
        assert!(disk_needs_rest(false, Some((76, 84))));
        assert!(disk_needs_rest(true, Some((73, 84))), "biraz soğuyunca hemen bırakıp yeniden ısıtmaz");
        assert!(!disk_needs_rest(true, Some((71, 84))));
        assert!(disk_needs_rest(false, None), "sıcaklık okunamıyorsa yalnızca süreye bakılır");
    }

    #[test]
    fn engine_load_is_what_the_disk_really_did() {
        const MB: u64 = 1024 * 1024;
        assert_eq!(engine_disk_bytes(5 * MB, 900 * MB, Some(730 * MB)), 730 * MB, "bellek eşlemeyle okunan model sayılır");
        assert_eq!(engine_disk_bytes(3000 * MB, 0, Some(2 * MB)), 2 * MB, "önbellekten gelen okuma SSD yükü değildir");
        assert_eq!(engine_disk_bytes(0, 0, Some(900 * MB)), 0, "başka programın okuması motoru frenletmez");
        assert_eq!(engine_disk_bytes(40 * MB, 900 * MB, None), 40 * MB, "disk sayacı yoksa süreç sayacı kullanılır");
    }

    #[test]
    fn io_guard_token_bucket_throttles_excess_and_caps_pause() {
        // Limit 100 MB/s, 0.15s penceresinde 15 MB izinli; 150 MB okunursa frenleme tetiklenmeli ama <= 350ms kalmalı
        let (debt, pause_ms) = compute_throttle_step(0.0, 150 * 1024 * 1024, 0.15, 100);
        assert!((MIN_SINGLE_PAUSE_MS..=MAX_SINGLE_PAUSE_MS).contains(&pause_ms));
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
            pause_ms_total * 4 >= lim_ms,
            "Sınırın katlarca üstündeki okuyucu sürenin en az dörtte birinde duraklatılmalı (duraklama={pause_ms_total}ms, toplam={lim_ms}ms)"
        );
    }

    #[test]
    fn io_guard_first_six_seconds_are_unlimited() {
        let mut s = 0u64;
        // 5,9 saniye boyunca sınırın üstünde: henüz fren yok
        for _ in 0..59 {
            s = update_sustained_over_ms(s, 1200.0, 800, 100);
        }
        assert!(s < IO_GUARD_BURST_GRACE_MS);

        // 6. saniyede koruma devreye girer
        s = update_sustained_over_ms(s, 1200.0, 800, 100);
        assert!(s >= IO_GUARD_BURST_GRACE_MS);

        // Yük sınırın altına (<= %85) inince sayaç 2 kat hızla geri sayar
        s = update_sustained_over_ms(s, 400.0, 800, 1500);
        assert_eq!(s, 3000);
    }

    #[cfg(windows)]
    #[test]
    fn io_guard_system_disk_monitor_reads_live_io() {
        use std::io::Write;
        let mut mon = win_io::SystemDiskMonitor::new();
        std::thread::sleep(Duration::from_millis(350));
        let (r0, w0) = mon.sample();
        println!("BEFORE: read={r0:.2} MB/s write={w0:.2} MB/s");

        let tmp = std::env::temp_dir().join(format!("minus_pdh_proof_{}.bin", std::process::id()));
        {
            let mut f = fs::File::create(&tmp).expect("create temp proof file");
            let buf = vec![0xA5u8; 4 * 1024 * 1024]; // 4 MB
            for _ in 0..24 {
                f.write_all(&buf).expect("write 96 MB");
            }
            f.sync_all().expect("sync_all to physical SSD");
        }
        std::thread::sleep(Duration::from_millis(350));
        let (r1, w1) = mon.sample();
        println!("AFTER 96MB sync_all: read={r1:.2} MB/s write={w1:.2} MB/s");
        let _ = fs::remove_file(&tmp);
        assert!(
            w1 > 5.0 || r1 > 5.0,
            "PDH SystemDiskMonitor 96 MB gerçek disk yazmasını yakalamalıydı (read={r1:.2}, write={w1:.2})"
        );
    }

    #[cfg(windows)]
    #[test]
    fn io_guard_recovers_and_cleans_orphaned_suspended_pid_marker() {
        let marker = std::env::temp_dir().join(format!(
            "minus_io_guard_orphan_test_{}.pids",
            std::process::id()
        ));
        // Geçersiz/kapanmış PID ve kendi PID'imiz ile çökme sonrası kurtarma dosyasını simüle et
        let content = format!("0\n{}\n9999999\ninvalid\n", std::process::id());
        fs::write(&marker, content).unwrap();
        assert!(marker.exists());
        let resumed = win_io::recover_orphaned_suspended_pids_from(&marker);
        assert_eq!(resumed, 0);
        assert!(!marker.exists(), "Kurtarma dosyası recovery sonrası temizlenmeli");

        // Marker yazma ve boş liste ile temizleme
        win_io::write_suspended_pids_marker(&marker, &[12345, 67890]);
        assert!(marker.exists());
        assert_eq!(fs::read_to_string(&marker).unwrap(), "12345\n67890");
        win_io::write_suspended_pids_marker(&marker, &[]);
        assert!(!marker.exists());
    }

    #[cfg(windows)]
    #[test]
    fn io_guard_live_suspend_crash_simulation_recovers_real_child_process() {
        let mut child = std::process::Command::new("powershell.exe")
            .args(["-NoProfile", "-Command", "Start-Sleep -Seconds 30"])
            .spawn()
            .expect("test çocuk süreci başlatılabilmeli");
        let pid = child.id();

        let marker = win_io::suspended_pids_marker_path();
        let guard = win_io::SuspendGuard::suspend_pids(&[pid]);
        // Ani çökme (TerminateProcess / panic=abort) simülasyonu: Drop çalışmasın!
        std::mem::forget(guard);

        let recorded = fs::read_to_string(&marker).unwrap_or_default();
        assert!(
            recorded.lines().any(|l| l.trim() == pid.to_string()),
            "Kurtarma dosyası askıya alınan gerçek PID'i ({pid}) içermeli, bulunan: {recorded:?}"
        );

        let resumed = win_io::recover_orphaned_suspended_pids_from(&marker);
        assert!(resumed >= 1, "Gerçek askıya alınmış süreç en az 1 kez devam ettirilmeli, resumed={resumed}");
        assert!(!marker.exists(), "Kurtarma sonrası marker dosyası silinmeli");

        // Temizlik
        let _ = child.kill();
        let _ = child.wait();
    }

    #[test]
    fn io_guard_max_mb_s_clamps_in_u64_before_u32_cast() {
        // 2^32 + 1 = 4294967297 -> u32 cast önce yapılsaydı 1 -> 30'a düşerdi;
        // u64'te clamp edilince IO_GUARD_MAX_MB_S (1200) olmalı.
        let huge_u64: u64 = (u32::MAX as u64) + 2;
        assert_eq!(clamp_io_guard_max_mb_s(&json!(huge_u64)), Some(IO_GUARD_MAX_MB_S));
        assert_eq!(clamp_io_guard_max_mb_s(&json!(0)), Some(IO_GUARD_MIN_MB_S));
    }
}

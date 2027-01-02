//! Koruma iş parçacığını başlatır, durumunu verir, ayarını değiştirir.

use minus_core::Locked as _;
use super::*;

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

pub(super) struct IoGuardShared {
    pub(super) config: Mutex<IoGuardConfig>,
    pub(super) telemetry: Mutex<IoGuardTelemetry>,
    pub(super) persist_lock: Mutex<()>,
    pub(super) config_path: PathBuf,
    pub(super) supervisor: Arc<ProcessSupervisor>,
    pub(super) strata_port: u16,
    pub(super) llama_port: u16,
    pub(super) started: AtomicBool,
    pub(super) reset_requested: AtomicBool,
}

pub(super) static IO_GUARD: OnceLock<Arc<IoGuardShared>> = OnceLock::new();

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
        })
    });

    if !shared.started.swap(true, Ordering::SeqCst) {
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
        let cfg = shared.config.locked().clone();
        let mut tel = shared
            .telemetry
            .locked()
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
        return minus_core::fail("SSD koruma servisi başlatılamadı.");
    };

    let updated = {
        let mut cfg = shared.config.locked();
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
        let _persist_guard = shared.persist_lock.locked();
        save_io_guard_config(&shared.config_path, &updated)
    };
    {
        let mut tel = shared.telemetry.locked();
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

//! Donanım ölçümünü arka planda tutar ve okutur.

use minus_core::Locked as _;
use super::*;

pub(super) static TELEMETRY_STOP: AtomicBool = AtomicBool::new(false);

pub(super) static LAST_TELEMETRY_READ_EPOCH_SECS: AtomicU64 = AtomicU64::new(0);

pub(super) fn now_epoch_secs() -> u64 {
    minus_core::since_epoch(std::time::SystemTime::now()).as_secs()
}

pub(super) fn mark_telemetry_active() {
    LAST_TELEMETRY_READ_EPOCH_SECS.store(now_epoch_secs(), Ordering::Relaxed);
}

pub fn stop_hw_telemetry() {
    TELEMETRY_STOP.store(true, Ordering::SeqCst);
}

#[derive(Clone, Default)]
pub(super) struct LiveHwSnapshot {
    pub(super) gpu: Option<Value>,
    pub(super) cpu: Option<Value>,
    pub(super) ram: Option<Value>,
    pub(super) disk: Option<Value>,
}

pub(super) static HW_SNAPSHOT: OnceLock<Arc<Mutex<LiveHwSnapshot>>> = OnceLock::new();

pub(super) fn hw_snapshot_cell() -> &'static Arc<Mutex<LiveHwSnapshot>> {
    HW_SNAPSHOT.get_or_init(|| {
        // İlk çağrıda HTTP/async iş parçacığını bloklamamak için hızlı başlatma;
        // arka plan iş parçacığı ilk örneklemeyi beklemeden hemen doldurur.
        let initial = LiveHwSnapshot {
            gpu: None,
            cpu: None,
            ram: query_system_ram_live(),
            disk: query_disk_stats_live(),
        };
        let shared = Arc::new(Mutex::new(initial));
        let worker = shared.clone();
        let _ = std::thread::Builder::new()
            .name("minus-hw-telemetry".into())
            .spawn(move || run_hw_telemetry_loop(worker));
        shared
    })
}

pub(super) fn run_hw_telemetry_loop(shared: Arc<Mutex<LiveHwSnapshot>>) {
    #[cfg(windows)]
    let mut prev_cpu_times = read_system_times();
    let cores = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(0);
    #[cfg(windows)]
    let mut cached_cpu_temp: Option<f64> = None;
    #[cfg(windows)]
    let mut temp_backoff_until: u64 = 0;
    #[cfg(windows)]
    let mut emi_meter: Option<EmiCpuPowerMeter> = EmiCpuPowerMeter::open();
    #[cfg(windows)]
    let mut cached_cpu_power: Option<f64> = None;
    #[cfg(windows)]
    let mut power_wmi_backoff_until: u64 = 0;
    let mut tick: u64 = 0;

    while !TELEMETRY_STOP.load(Ordering::Relaxed) {
        if tick > 0 {
            for _ in 0..5 {
                if TELEMETRY_STOP.load(Ordering::Relaxed) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(200));
            }
            // 30 saniyedir kimse okumadıysa sensörler boşuna sorgulanmaz.
            let last_read = LAST_TELEMETRY_READ_EPOCH_SECS.load(Ordering::Relaxed);
            if now_epoch_secs().saturating_sub(last_read) > 30 {
                continue;
            }
        }
        tick = tick.wrapping_add(1);

        #[cfg(windows)]
        let cpu_val = {
            if tick >= temp_backoff_until && (tick == 1 || tick.is_multiple_of(2)) {
                if let Some(t) = query_cpu_temp_celsius() {
                    cached_cpu_temp = Some(t);
                } else {
                    // Desteklenmeyen/erişilemeyen WMI sensörlerinde 60sn geri çekilme
                    temp_backoff_until = tick.saturating_add(60);
                }
            }
            if let Some(meter) = emi_meter.as_mut() {
                if let Some(w) = meter.sample_watts() {
                    cached_cpu_power = Some(w);
                }
            } else if tick >= power_wmi_backoff_until && (tick == 1 || tick.is_multiple_of(2)) {
                if let Some(w) = query_cpu_power_wmi() {
                    cached_cpu_power = Some(w);
                } else {
                    power_wmi_backoff_until = tick.saturating_add(60);
                }
            }
            Some(cpu_sample(&mut prev_cpu_times, cores, cached_cpu_temp, cached_cpu_power))
        };
        #[cfg(not(windows))]
        let cpu_val: Option<Value> = None;

        let gpu_val = query_gpu_stats_live();
        let ram_val = query_system_ram_live();
        let disk_val = if tick == 1 || tick.is_multiple_of(5) {
            query_disk_stats_live()
        } else {
            None
        };

        let mut guard = shared.locked();
        if cpu_val.is_some() {
            guard.cpu = cpu_val;
        }
        if gpu_val.is_some() {
            guard.gpu = gpu_val;
        }
        if ram_val.is_some() {
            guard.ram = ram_val;
        }
        if disk_val.is_some() {
            guard.disk = disk_val;
        }
    }
}

#[cfg(windows)]
/// İki ölçüm arasındaki işlemci kullanımı; varsa sıcaklık ve güç.
fn cpu_sample(prev_cpu_times: &mut Option<(u64, u64, u64)>, cores: usize, temp_c: Option<f64>, power_w: Option<f64>) -> Value {
    let cur = read_system_times();
    let mut util_pct = 0.0f64;
    if let (Some(prev), Some(now)) = (*prev_cpu_times, cur) {
        let idle_d = now.0.saturating_sub(prev.0);
        let total_d = now
            .1
            .saturating_sub(prev.1)
            .saturating_add(now.2.saturating_sub(prev.2));
        if total_d > 0 {
            let busy = total_d.saturating_sub(idle_d);
            util_pct = ((busy as f64 / total_d as f64) * 100.0).clamp(0.0, 100.0);
        }
    }
    if cur.is_some() {
        *prev_cpu_times = cur;
    }
    let mut obj = json!({
        "util_pct": (util_pct * 10.0).round() / 10.0,
        "cores": cores
    });
    if let Some(tc) = temp_c {
        obj["temp_c"] = json!((tc * 10.0).round() / 10.0);
    }
    if let Some(pw) = power_w {
        obj["power_w"] = json!((pw * 10.0).round() / 10.0);
    }
    obj
}

pub fn query_system_ram() -> Option<Value> {
    mark_telemetry_active();
    hw_snapshot_cell()
        .locked()
        .ram
        .clone()
        .or_else(query_system_ram_live)
}

pub fn query_cpu_stats() -> Option<Value> {
    mark_telemetry_active();
    hw_snapshot_cell()
        .locked()
        .cpu
        .clone()
}

pub fn query_disk_stats() -> Option<Value> {
    mark_telemetry_active();
    hw_snapshot_cell()
        .locked()
        .disk
        .clone()
        .or_else(query_disk_stats_live)
}

pub fn query_gpu_stats_cached() -> Option<Value> {
    mark_telemetry_active();
    hw_snapshot_cell()
        .locked()
        .gpu
        .clone()
}

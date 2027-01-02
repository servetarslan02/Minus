//! Motor süreçlerini izleyen ve bekleten döngü.

use minus_core::Locked as _;
use super::*;

pub(super) const SAMPLE_INTERVAL_ACTIVE_MS: u64 = 25;

pub(super) const SAMPLE_INTERVAL_IDLE_MS: u64 = 200;

pub(super) const TREE_KEPT: Duration = Duration::from_secs(1);

pub(super) fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

/// Ölçümler arasında saklanan durum.
struct GuardState {
    prev_counters: HashMap<u32, (u64, u64)>,
    prev_paged: HashMap<u32, u64>,
    rate_window: VecDeque<(Instant, u64, u64, u64)>,
    prev_disk: Option<u64>,
    debt_bytes: f64,
    sustained_over_ms: u64,
    last_tick: Instant,
    last_throttle_at: Option<Instant>,
    total_read_bytes: u64,
    total_write_bytes: u64,
    peak_mb_s: f64,
    pause_count: u64,
    pause_ms_total: u64,
    cached_ext_roots: Vec<(u32, String)>,
    last_ext_scan: Option<Instant>,
}

/// Son ölçüm aralığında motorun okuyup yazdığı.
struct Reading {
    dt_sec: f64,
    delta_total: u64,
    read_mb_s: f64,
    write_mb_s: f64,
    total_mb_s: f64,
}

pub(super) fn run_io_guard_loop(shared: Arc<IoGuardShared>) {
    let mut st = GuardState {
        prev_counters: HashMap::new(),
        prev_paged: HashMap::new(),
        rate_window: VecDeque::new(),
        prev_disk: None,
        debt_bytes: 0.0,
        sustained_over_ms: 0,
        last_tick: Instant::now(),
        last_throttle_at: None,
        total_read_bytes: 0,
        total_write_bytes: 0,
        peak_mb_s: 0.0,
        pause_count: 0,
        pause_ms_total: 0,
        cached_ext_roots: Vec::new(),
        last_ext_scan: None,
    };
    let mut sys_disk = win_io::SystemDiskMonitor::new();
    let mut hot = false;
    // Bütün süreçleri listelemek pahalıdır; motorun süreç ağacı saniyede bir yenilenir.
    let mut tree: Option<(Instant, Vec<u32>)> = None;
    let (mut tree_all, mut tree_children): (Vec<u32>, Vec<u32>) = Default::default();

    loop {
        if shared.reset_requested.swap(false, Ordering::AcqRel) {
            st.peak_mb_s = 0.0;
            st.pause_count = 0;
            st.pause_ms_total = 0;
            st.total_read_bytes = 0;
            st.total_write_bytes = 0;
        }
        let cfg = shared.config.locked().clone();
        let (sys_read_mb_s, sys_write_mb_s) = sys_disk.sample();
        let heat = sys_disk.busiest_heat();
        hot = disk_needs_rest(hot, heat);
        let (root_pids, engine_names) = find_engines(&shared, &mut st);

        if root_pids.is_empty() {
            publish_idle(&shared, &mut st, cfg.enabled, cfg.max_mb_s, heat, sys_read_mb_s, sys_write_mb_s);
            std::thread::sleep(Duration::from_millis(SAMPLE_INTERVAL_IDLE_MS));
            continue;
        }

        if tree.as_ref().is_none_or(|(at, roots)| *roots != root_pids || at.elapsed() >= TREE_KEPT) {
            (tree_all, tree_children) = win_io::collect_process_tree(&root_pids);
            tree = Some((Instant::now(), root_pids));
        }
        let (all_pids, child_pids) = (tree_all.clone(), tree_children.clone());
        let live_set: HashSet<u32> = all_pids.iter().copied().collect();
        st.prev_counters.retain(|pid, _| live_set.contains(pid));
        st.prev_paged.retain(|pid, _| live_set.contains(pid));

        let reading = measure(&mut st, &all_pids, sys_disk.total_bytes());
        // Varsa önce asıl motor alt süreçlerini (C++ backend) frenle; Python HTTP katmanı yanıt vermeye devam etsin
        let targets = if !child_pids.is_empty() { &child_pids } else { &all_pids };
        throttle(&shared, &mut st, cfg.enabled, cfg.max_mb_s, hot, &reading, targets);
        let throttling = cfg.enabled
            && st.last_throttle_at
                .map(|t| t.elapsed() < Duration::from_millis(1500))
                .unwrap_or(false);

        publish_active(&shared, &mut st, cfg.enabled, cfg.max_mb_s, heat, throttling, (sys_read_mb_s, sys_write_mb_s), &reading, (all_pids, engine_names));

        // Koruma kapalıyken yalnızca gösterge yenilenir.
        std::thread::sleep(Duration::from_millis(if cfg.enabled { SAMPLE_INTERVAL_ACTIVE_MS } else { SAMPLE_INTERVAL_IDLE_MS }));
    }
}


/// Çalışan model motorlarının süreç kimlikleri ve adları.
fn find_engines(shared: &IoGuardShared, st: &mut GuardState) -> (Vec<u32>, Vec<String>) {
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
        if st.last_ext_scan
            .map(|t| t.elapsed() >= Duration::from_millis(1200))
            .unwrap_or(true)
        {
            st.cached_ext_roots =
                win_io::discover_external_engine_pids(shared.strata_port, shared.llama_port);
            st.last_ext_scan = Some(Instant::now());
        }
        for (pid, name) in &st.cached_ext_roots {
            if !root_pids.contains(pid) {
                root_pids.push(*pid);
                if !engine_names.contains(name) {
                    engine_names.push(name.clone());
                }
            }
        }
    } else {
        st.cached_ext_roots.clear();
    }

    (root_pids, engine_names)
}

/// Motor kapalıyken yalnızca disk göstergesini yeniler.
fn publish_idle(shared: &IoGuardShared, st: &mut GuardState, enabled: bool, max_mb_s: u32, heat: Option<(i32, i32)>, sys_read_mb_s: f64, sys_write_mb_s: f64) {
    st.prev_counters.clear();
    st.prev_paged.clear();
    st.prev_disk = None;
    st.rate_window.clear();
    st.debt_bytes = 0.0;
    st.sustained_over_ms = 0;
    st.last_throttle_at = None;
    st.last_tick = Instant::now();
    let sys_total_mb_s = sys_read_mb_s + sys_write_mb_s;
    if sys_total_mb_s > st.peak_mb_s {
        st.peak_mb_s = sys_total_mb_s;
    }
    {
        let mut tel = shared.telemetry.locked();
        tel.enabled = enabled;
        tel.max_mb_s = max_mb_s;
        (tel.disk_temp_c, tel.disk_limit_c) = heat.unzip();
        tel.active = false;
        tel.throttling = false;
        tel.read_bytes_s = (sys_read_mb_s * 1_048_576.0).max(0.0).round() as u64;
        tel.write_bytes_s = (sys_write_mb_s * 1_048_576.0).max(0.0).round() as u64;
        tel.read_mb_s = round2(sys_read_mb_s);
        tel.write_mb_s = round2(sys_write_mb_s);
        tel.total_mb_s = round2(sys_total_mb_s);
        tel.peak_mb_s = round2(st.peak_mb_s);
        tel.engine_read_mb_s = 0.0;
        tel.engine_write_mb_s = 0.0;
        tel.total_read_gb = round2((st.total_read_bytes as f64) / (1024.0 * 1024.0 * 1024.0));
        tel.total_write_gb = round2((st.total_write_bytes as f64) / (1024.0 * 1024.0 * 1024.0));
        tel.tracked_pids.clear();
        tel.engine_names.clear();
    }
}

/// Motor süreç ağacının okuma/yazma artışını ve sürekli hızını ölçer.
fn measure(st: &mut GuardState, all_pids: &[u32], disk: Option<u64>) -> Reading {
    // Tüm süreç ağacının okuma/yazma bayt artışını ölç
    let now = Instant::now();
    let dt_sec = now.duration_since(st.last_tick).as_secs_f64().clamp(0.015, 5.0);
    st.last_tick = now;

    let mut delta_read: u64 = 0;
    let mut delta_write: u64 = 0;
    let mut delta_paged: u64 = 0;
    for &pid in all_pids {
        if let Some(paged) = win_io::paged_bytes(pid)
            && let Some(before) = st.prev_paged.insert(pid, paged)
        {
            delta_paged = delta_paged.saturating_add(paged.saturating_sub(before));
        }
        if let Some((r, w)) = win_io::get_process_io_counters(pid) {
            if let Some(&(pr, pw)) = st.prev_counters.get(&pid) {
                delta_read = delta_read.saturating_add(r.saturating_sub(pr));
                delta_write = delta_write.saturating_add(w.saturating_sub(pw));
            }
            st.prev_counters.insert(pid, (r, w));
        }
    }

    st.total_read_bytes = st.total_read_bytes.saturating_add(delta_read);
    st.total_write_bytes = st.total_write_bytes.saturating_add(delta_write);

    let delta_disk = disk.zip(st.prev_disk).map(|(now, before)| now.saturating_sub(before));
    st.prev_disk = disk;
    let delta_total = engine_disk_bytes(delta_read.saturating_add(delta_write), delta_paged, delta_disk);

    // Gerçek sürekli hız (duraklatma süreleri dahil 1.2s kayan pencere)
    st.rate_window.push_back((now, delta_total, delta_read, delta_write));
    let cutoff = now.checked_sub(Duration::from_millis(RATE_WINDOW_MS)).unwrap_or(now);
    while let Some(&(ts, ..)) = st.rate_window.front() {
        if ts < cutoff {
            st.rate_window.pop_front();
        } else {
            break;
        }
    }
    let in_window = |part: fn(&(Instant, u64, u64, u64)) -> u64| st.rate_window.iter().map(part).fold(0u64, u64::saturating_add);
    let (win_total, win_read, win_write) = (in_window(|s| s.1), in_window(|s| s.2), in_window(|s| s.3));
    let win_span = st.rate_window
        .front()
        .map(|&(ts, ..)| now.duration_since(ts).as_secs_f64())
        .unwrap_or(dt_sec)
        .max(0.5);
    let read_mb_s = (win_read as f64) / (1024.0 * 1024.0) / win_span;
    let write_mb_s = (win_write as f64) / (1024.0 * 1024.0) / win_span;
    let total_mb_s = (win_total as f64) / (1024.0 * 1024.0) / win_span;

    Reading { dt_sec, delta_total, read_mb_s, write_mb_s, total_mb_s }
}

/// Disk sıcak ve sınır aşılmışsa motoru kısa süre bekletir.
fn throttle(shared: &IoGuardShared, st: &mut GuardState, enabled: bool, max_mb_s: u32, hot: bool, reading: &Reading, targets: &[u32]) {
    if enabled {
        let dt_ms = (reading.dt_sec * 1000.0).round() as u64;
        st.sustained_over_ms =
            update_sustained_over_ms(st.sustained_over_ms, reading.total_mb_s, max_mb_s, dt_ms);
        if hot && st.sustained_over_ms >= IO_GUARD_BURST_GRACE_MS {
            let (next_debt, pause_ms) =
                compute_throttle_step(st.debt_bytes, reading.delta_total, reading.dt_sec, max_mb_s);
            st.debt_bytes = next_debt;

            if pause_ms > 0 {
                let mut actual_slept_ms = 0u64;
                {
                    let _guard = win_io::SuspendGuard::suspend_pids(targets);
                    while actual_slept_ms < pause_ms {
                        let step = (pause_ms - actual_slept_ms).min(20);
                        std::thread::sleep(Duration::from_millis(step));
                        actual_slept_ms = actual_slept_ms.saturating_add(step);
                        let still_enabled = shared
                            .config
                            .locked()
                            .enabled;
                        if !still_enabled {
                            break;
                        }
                    }
                    // _guard burada Drop olur ve tüm PID'leri garanti NtResumeProcess ile devam ettirir
                }
                // Uyuma süresini bir sonraki reading.dt_sec hesabında çifte kredi olarak düşmemek için st.last_tick'i sıfırla
                st.last_tick = Instant::now();
                st.pause_count = st.pause_count.saturating_add(1);
                st.pause_ms_total = st.pause_ms_total.saturating_add(actual_slept_ms);
                st.last_throttle_at = Some(st.last_tick);
            }
        } else {
            st.debt_bytes = 0.0;
        }
    } else {
        st.debt_bytes = 0.0;
        st.sustained_over_ms = 0;
    }

}

/// Motor çalışırken göstergeyi yayınlar.
#[allow(clippy::too_many_arguments)]
fn publish_active(shared: &IoGuardShared, st: &mut GuardState, enabled: bool, max_mb_s: u32, heat: Option<(i32, i32)>, throttling: bool, (sys_read_mb_s, sys_write_mb_s): (f64, f64), reading: &Reading, (all_pids, engine_names): (Vec<u32>, Vec<String>)) {
    // Gösterilen SSD I/O her zaman doğrudan fiziksel diskten (IOCTL_DISK_PERFORMANCE) gelsin;
    // GetProcessIoCounters yalnızca motor hız kısıtlama kararı için dahili kullanılsın.
    let disp_read_mb_s = sys_read_mb_s;
    let disp_write_mb_s = sys_write_mb_s;
    let disp_total_mb_s = disp_read_mb_s + disp_write_mb_s;
    if disp_total_mb_s > st.peak_mb_s {
        st.peak_mb_s = disp_total_mb_s;
    }
    {
        let mut tel = shared.telemetry.locked();
        tel.enabled = enabled;
        tel.max_mb_s = max_mb_s;
        (tel.disk_temp_c, tel.disk_limit_c) = heat.unzip();
        tel.active = true;
        tel.throttling = throttling;
        tel.read_bytes_s = (disp_read_mb_s * 1_048_576.0).max(0.0).round() as u64;
        tel.write_bytes_s = (disp_write_mb_s * 1_048_576.0).max(0.0).round() as u64;
        tel.read_mb_s = round2(disp_read_mb_s);
        tel.write_mb_s = round2(disp_write_mb_s);
        tel.total_mb_s = round2(disp_total_mb_s);
        tel.peak_mb_s = round2(st.peak_mb_s);
        tel.engine_read_mb_s = round2(reading.read_mb_s);
        tel.engine_write_mb_s = round2(reading.write_mb_s);
        tel.total_read_gb = round2((st.total_read_bytes as f64) / (1024.0 * 1024.0 * 1024.0));
        tel.total_write_gb = round2((st.total_write_bytes as f64) / (1024.0 * 1024.0 * 1024.0));
        tel.pause_count = st.pause_count;
        tel.pause_ms_total = st.pause_ms_total;
        tel.tracked_pids = all_pids;
        tel.engine_names = engine_names;
    }

}

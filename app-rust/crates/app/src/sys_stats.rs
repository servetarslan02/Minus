//! Windows sistem telemetrisi (RAM, CPU, Disk ve önbellekli `nvidia-smi` GPU).

use serde_json::{json, Value};
use std::{
    process::Command,
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};

#[cfg(windows)]
pub fn query_system_ram() -> Option<Value> {
    #[repr(C)]
    struct MemoryStatusEx {
        dw_length: u32,
        dw_memory_load: u32,
        ull_total_phys: u64,
        ull_avail_phys: u64,
        ull_total_page_file: u64,
        ull_avail_page_file: u64,
        ull_total_virtual: u64,
        ull_avail_virtual: u64,
        ull_avail_extended_virtual: u64,
    }
    unsafe extern "system" {
        fn GlobalMemoryStatusEx(lp_buffer: *mut MemoryStatusEx) -> i32;
    }
    let mut st = MemoryStatusEx {
        dw_length: std::mem::size_of::<MemoryStatusEx>() as u32,
        dw_memory_load: 0,
        ull_total_phys: 0,
        ull_avail_phys: 0,
        ull_total_page_file: 0,
        ull_avail_page_file: 0,
        ull_total_virtual: 0,
        ull_avail_virtual: 0,
        ull_avail_extended_virtual: 0,
    };
    if unsafe { GlobalMemoryStatusEx(&mut st) } == 0 || st.ull_total_phys == 0 {
        return None;
    }
    let total_gb = st.ull_total_phys as f64 / (1024.0 * 1024.0 * 1024.0);
    let used_gb = (st.ull_total_phys.saturating_sub(st.ull_avail_phys)) as f64
        / (1024.0 * 1024.0 * 1024.0);
    Some(json!({
        "used_gb": (used_gb * 10.0).round() / 10.0,
        "total_gb": (total_gb * 10.0).round() / 10.0
    }))
}

#[cfg(not(windows))]
pub fn query_system_ram() -> Option<Value> {
    None
}

#[cfg(windows)]
pub fn query_cpu_stats() -> Option<Value> {
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct FileTime {
        low: u32,
        high: u32,
    }
    impl FileTime {
        fn to_u64(self) -> u64 {
            ((self.high as u64) << 32) | (self.low as u64)
        }
    }
    unsafe extern "system" {
        fn GetSystemTimes(
            lp_idle_time: *mut FileTime,
            lp_kernel_time: *mut FileTime,
            lp_user_time: *mut FileTime,
        ) -> i32;
    }
    fn sample() -> Option<(u64, u64, u64)> {
        let mut idle = FileTime { low: 0, high: 0 };
        let mut kernel = FileTime { low: 0, high: 0 };
        let mut user = FileTime { low: 0, high: 0 };
        if unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) } == 0 {
            return None;
        }
        Some((idle.to_u64(), kernel.to_u64(), user.to_u64()))
    }
    static PREV: OnceLock<Mutex<Option<(u64, u64, u64)>>> = OnceLock::new();
    let cell = PREV.get_or_init(|| Mutex::new(None));
    let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(0);
    let now = sample()?;
    let mut util_pct = 0.0f64;
    if let Ok(mut guard) = cell.lock() {
        if let Some(prev) = *guard {
            let idle_d = now.0.saturating_sub(prev.0);
            let total_d = now.1.saturating_sub(prev.1).saturating_add(now.2.saturating_sub(prev.2));
            if total_d > 0 {
                let busy = total_d.saturating_sub(idle_d);
                util_pct = ((busy as f64 / total_d as f64) * 100.0).clamp(0.0, 100.0);
            }
        }
        *guard = Some(now);
    }
    Some(json!({ "util_pct": (util_pct * 10.0).round() / 10.0, "cores": cores }))
}

#[cfg(not(windows))]
pub fn query_cpu_stats() -> Option<Value> {
    None
}

#[cfg(windows)]
pub fn query_disk_stats() -> Option<Value> {
    unsafe extern "system" {
        fn GetDiskFreeSpaceExW(
            lp_directory_name: *const u16,
            lp_free_bytes_available: *mut u64,
            lp_total_number_of_bytes: *mut u64,
            lp_total_number_of_free_bytes: *mut u64,
        ) -> i32;
    }
    const ROOT: [u16; 4] = [b'C' as u16, b':' as u16, b'\\' as u16, 0];
    let mut free_avail: u64 = 0;
    let mut total_bytes: u64 = 0;
    let mut total_free: u64 = 0;
    if unsafe { GetDiskFreeSpaceExW(ROOT.as_ptr(), &mut free_avail, &mut total_bytes, &mut total_free) } == 0
        || total_bytes == 0
    {
        return None;
    }
    let total_gb = total_bytes as f64 / (1024.0 * 1024.0 * 1024.0);
    let used_gb = total_bytes.saturating_sub(total_free) as f64 / (1024.0 * 1024.0 * 1024.0);
    Some(json!({
        "drive": "C:",
        "used_gb": (used_gb * 10.0).round() / 10.0,
        "total_gb": (total_gb * 10.0).round() / 10.0
    }))
}

#[cfg(not(windows))]
pub fn query_disk_stats() -> Option<Value> {
    None
}

#[cfg(windows)]
fn query_gpu_stats_nvml() -> Option<Value> {
    use std::ffi::c_void;

    #[repr(C)]
    struct NvmlMemory {
        total: u64,
        free: u64,
        used: u64,
    }
    #[repr(C)]
    struct NvmlUtilization {
        gpu: u32,
        memory: u32,
    }

    type NvmlInitV2 = unsafe extern "C" fn() -> i32;
    type NvmlDeviceGetHandleByIndexV2 = unsafe extern "C" fn(u32, *mut *mut c_void) -> i32;
    type NvmlDeviceGetName = unsafe extern "C" fn(*mut c_void, *mut u8, u32) -> i32;
    type NvmlDeviceGetMemoryInfo = unsafe extern "C" fn(*mut c_void, *mut NvmlMemory) -> i32;
    type NvmlDeviceGetUtilizationRates =
        unsafe extern "C" fn(*mut c_void, *mut NvmlUtilization) -> i32;
    type NvmlDeviceGetTemperature = unsafe extern "C" fn(*mut c_void, u32, *mut u32) -> i32;
    type NvmlDeviceGetPowerUsage = unsafe extern "C" fn(*mut c_void, *mut u32) -> i32;
    type NvmlDeviceGetClockInfo = unsafe extern "C" fn(*mut c_void, u32, *mut u32) -> i32;

    struct NvmlApi {
        device: usize,
        get_name: NvmlDeviceGetName,
        get_memory: NvmlDeviceGetMemoryInfo,
        get_util: NvmlDeviceGetUtilizationRates,
        get_temp: Option<NvmlDeviceGetTemperature>,
        get_power: Option<NvmlDeviceGetPowerUsage>,
        get_clock: Option<NvmlDeviceGetClockInfo>,
    }

    unsafe extern "system" {
        fn LoadLibraryA(lp_lib_file_name: *const u8) -> *mut c_void;
        fn GetProcAddress(h_module: *mut c_void, lp_proc_name: *const u8) -> *mut c_void;
    }

    static NVML: OnceLock<Option<NvmlApi>> = OnceLock::new();
    let api = NVML
        .get_or_init(|| unsafe {
            let mut h = LoadLibraryA(b"nvml.dll\0".as_ptr());
            if h.is_null() {
                h = LoadLibraryA(
                    b"C:\\Program Files\\NVIDIA Corporation\\NVSMI\\nvml.dll\0".as_ptr(),
                );
            }
            if h.is_null() {
                return None;
            }
            let sym = |name: &[u8]| -> Option<*mut c_void> {
                let p = GetProcAddress(h, name.as_ptr());
                if p.is_null() { None } else { Some(p) }
            };
            let init: NvmlInitV2 = std::mem::transmute(sym(b"nvmlInit_v2\0")?);
            if init() != 0 {
                return None;
            }
            let get_handle: NvmlDeviceGetHandleByIndexV2 =
                std::mem::transmute(sym(b"nvmlDeviceGetHandleByIndex_v2\0")?);
            let mut dev: *mut c_void = std::ptr::null_mut();
            if get_handle(0, &mut dev) != 0 || dev.is_null() {
                return None;
            }
            Some(NvmlApi {
                device: dev as usize,
                get_name: std::mem::transmute(sym(b"nvmlDeviceGetName\0")?),
                get_memory: std::mem::transmute(sym(b"nvmlDeviceGetMemoryInfo\0")?),
                get_util: std::mem::transmute(sym(b"nvmlDeviceGetUtilizationRates\0")?),
                get_temp: sym(b"nvmlDeviceGetTemperature\0")
                    .map(|p| unsafe { std::mem::transmute(p) }),
                get_power: sym(b"nvmlDeviceGetPowerUsage\0")
                    .map(|p| unsafe { std::mem::transmute(p) }),
                get_clock: sym(b"nvmlDeviceGetClockInfo\0")
                    .map(|p| unsafe { std::mem::transmute(p) }),
            })
        })
        .as_ref()?;

    let dev = api.device as *mut c_void;
    let mut name_buf = [0u8; 96];
    let name = if unsafe { (api.get_name)(dev, name_buf.as_mut_ptr(), name_buf.len() as u32) } == 0
    {
        let end = name_buf
            .iter()
            .position(|&b| b == 0)
            .unwrap_or(name_buf.len());
        String::from_utf8_lossy(&name_buf[..end]).trim().to_string()
    } else {
        "NVIDIA GPU".to_string()
    };

    let mut mem = NvmlMemory {
        total: 0,
        free: 0,
        used: 0,
    };
    if unsafe { (api.get_memory)(dev, &mut mem) } != 0 {
        return None;
    }
    let mut util = NvmlUtilization { gpu: 0, memory: 0 };
    let _ = unsafe { (api.get_util)(dev, &mut util) };

    let mut temp_c: u32 = 0;
    if let Some(f) = api.get_temp {
        let _ = unsafe { f(dev, 0, &mut temp_c) }; // NVML_TEMPERATURE_GPU = 0
    }
    let mut power_mw: u32 = 0;
    if let Some(f) = api.get_power {
        let _ = unsafe { f(dev, &mut power_mw) };
    }
    let mut clock_mhz: u32 = 0;
    if let Some(f) = api.get_clock {
        let _ = unsafe { f(dev, 1, &mut clock_mhz) }; // NVML_CLOCK_SM = 1
    }

    let vram_used_mb = (mem.used as f64 / (1024.0 * 1024.0)).round();
    let vram_total_mb = (mem.total as f64 / (1024.0 * 1024.0)).round();
    let power_w = ((power_mw as f64 / 1000.0) * 10.0).round() / 10.0;

    Some(json!({
        "name": name,
        "vram_used_mb": vram_used_mb,
        "vram_total_mb": vram_total_mb,
        "util_pct": util.gpu as f64,
        "mem_util_pct": util.memory as f64,
        "temp_c": temp_c as f64,
        "power_w": power_w,
        "clock_mhz": clock_mhz as f64
    }))
}

pub fn query_gpu_stats_cached() -> Option<Value> {
    #[cfg(windows)]
    use std::os::windows::process::CommandExt;
    static CACHE: OnceLock<Mutex<(Option<Instant>, Option<Value>)>> = OnceLock::new();
    let cell = CACHE.get_or_init(|| Mutex::new((None, None)));
    if let Ok(guard) = cell.lock() {
        if let Some(ts) = guard.0 {
            if ts.elapsed() < Duration::from_secs(3) {
                return guard.1.clone();
            }
        }
    }

    #[cfg(windows)]
    if let Some(nvml_gpu) = query_gpu_stats_nvml() {
        if let Ok(mut guard) = cell.lock() {
            *guard = (Some(Instant::now()), Some(nvml_gpu.clone()));
        }
        return Some(nvml_gpu);
    }

    let mut cmd = Command::new("nvidia-smi");
    cmd.args([
        "--query-gpu=name,memory.used,memory.total,utilization.gpu,utilization.memory,temperature.gpu,power.draw,clocks.sm",
        "--format=csv,noheader,nounits",
    ]);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);
    let gpu = cmd.output().ok().and_then(|out| {
        if !out.status.success() {
            return None;
        }
        let s = String::from_utf8_lossy(&out.stdout);
        let line = s.lines().find(|l| !l.trim().is_empty())?;
        let parts: Vec<&str> = line.split(',').map(|p| p.trim()).collect();
        if parts.len() < 8 {
            return None;
        }
        Some(json!({
            "name": parts[0],
            "vram_used_mb": parts[1].parse::<f64>().unwrap_or(0.0),
            "vram_total_mb": parts[2].parse::<f64>().unwrap_or(0.0),
            "util_pct": parts[3].parse::<f64>().unwrap_or(0.0),
            "mem_util_pct": parts[4].parse::<f64>().unwrap_or(0.0),
            "temp_c": parts[5].parse::<f64>().unwrap_or(0.0),
            "power_w": parts[6].parse::<f64>().unwrap_or(0.0),
            "clock_mhz": parts[7].parse::<f64>().unwrap_or(0.0)
        }))
    });
    if let Ok(mut guard) = cell.lock() {
        *guard = (Some(Instant::now()), gpu.clone());
    }
    gpu
}

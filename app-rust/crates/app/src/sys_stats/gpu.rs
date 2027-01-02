//! Ekran kartı ölçümü (NVML).

use super::*;

#[cfg(windows)]
pub(super) fn query_gpu_stats_nvml() -> Option<Value> {
    static NVML: OnceLock<Option<nvml::NvmlApi>> = OnceLock::new();
    let api = NVML.get_or_init(nvml::open).as_ref()?;
    nvml::read(api)
}

pub(super) fn query_gpu_stats_live() -> Option<Value> {
    #[cfg(windows)]
    return query_gpu_stats_nvml();
    #[cfg(not(windows))]
    None
}

#[cfg(windows)]
mod nvml {
    //! NVML kütüphanesini bir kez açar ve ilk ekran kartını okur.

    use super::*;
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
    type NvmlDeviceGetEngineUtil = unsafe extern "C" fn(*mut c_void, *mut u32, *mut u32) -> i32;
    type NvmlDeviceGetTemperature = unsafe extern "C" fn(*mut c_void, u32, *mut u32) -> i32;
    type NvmlDeviceGetPowerUsage = unsafe extern "C" fn(*mut c_void, *mut u32) -> i32;
    type NvmlDeviceGetClockInfo = unsafe extern "C" fn(*mut c_void, u32, *mut u32) -> i32;

    pub(super) struct NvmlApi {
        device: usize,
        get_name: NvmlDeviceGetName,
        get_memory: NvmlDeviceGetMemoryInfo,
        get_util: NvmlDeviceGetUtilizationRates,
        get_enc_util: Option<NvmlDeviceGetEngineUtil>,
        get_dec_util: Option<NvmlDeviceGetEngineUtil>,
        get_temp: Option<NvmlDeviceGetTemperature>,
        get_power: Option<NvmlDeviceGetPowerUsage>,
        get_clock: Option<NvmlDeviceGetClockInfo>,
    }

    unsafe extern "system" {
        fn LoadLibraryA(lp_lib_file_name: *const u8) -> *mut c_void;
        fn GetProcAddress(h_module: *mut c_void, lp_proc_name: *const u8) -> *mut c_void;
        fn FreeLibrary(h_lib_module: *mut c_void) -> i32;
    }

    struct LibGuard(*mut c_void);
    impl Drop for LibGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe { FreeLibrary(self.0); }
            }
        }
    }

    /// DLL gaspı önlemi: yalnızca mutlak sistem yolları denenir.
    unsafe fn load_library() -> Option<*mut c_void> {
        unsafe {
            let mut h = LoadLibraryA(c"C:\\Windows\\System32\\nvml.dll".as_ptr() as *const u8);
                if h.is_null() {
                    h = LoadLibraryA(
                        c"C:\\Program Files\\NVIDIA Corporation\\NVSMI\\nvml.dll".as_ptr() as *const u8,
                    );
                }
                if h.is_null() {
                    return None;
                }
            Some(h)
        }
    }

    pub(super) fn open() -> Option<NvmlApi> {
        unsafe {
                // DLL hijacking önlemi: yalnızca mutlak sistem yollarını dene.
                let h = load_library()?;
            let guard = LibGuard(h);
                let sym = |name: &std::ffi::CStr| -> Option<*mut c_void> {
                    let p = GetProcAddress(h, name.as_ptr() as *const u8);
                    if p.is_null() { None } else { Some(p) }
                };
                struct NvmlInitGuard(Option<unsafe extern "C" fn() -> i32>);
                impl Drop for NvmlInitGuard {
                    fn drop(&mut self) {
                        if let Some(shutdown) = self.0 {
                            unsafe {
                                let _ = shutdown();
                            }
                        }
                    }
                }
                let init: NvmlInitV2 =
                    std::mem::transmute::<*mut c_void, NvmlInitV2>(sym(c"nvmlInit_v2")?);
                let shutdown_fn = sym(c"nvmlShutdown")
                    .map(|p| std::mem::transmute::<*mut c_void, unsafe extern "C" fn() -> i32>(p));
                if init() != 0 {
                    return None;
                }
                let mut init_guard = NvmlInitGuard(shutdown_fn);
                let get_handle: NvmlDeviceGetHandleByIndexV2 =
                    std::mem::transmute::<*mut c_void, NvmlDeviceGetHandleByIndexV2>(sym(c"nvmlDeviceGetHandleByIndex_v2")?);
                let mut dev: *mut c_void = std::ptr::null_mut();
                if get_handle(0, &mut dev) != 0 || dev.is_null() {
                    return None;
                }
                let out = NvmlApi {
                    device: dev as usize,
                    get_name: std::mem::transmute::<*mut c_void, NvmlDeviceGetName>(sym(c"nvmlDeviceGetName")?),
                    get_memory: std::mem::transmute::<*mut c_void, NvmlDeviceGetMemoryInfo>(sym(c"nvmlDeviceGetMemoryInfo")?),
                    get_util: std::mem::transmute::<*mut c_void, NvmlDeviceGetUtilizationRates>(sym(c"nvmlDeviceGetUtilizationRates")?),
                    get_enc_util: sym(c"nvmlDeviceGetEncoderUtilization")
                        .map(|p| std::mem::transmute::<*mut c_void, NvmlDeviceGetEngineUtil>(p)),
                    get_dec_util: sym(c"nvmlDeviceGetDecoderUtilization")
                        .map(|p| std::mem::transmute::<*mut c_void, NvmlDeviceGetEngineUtil>(p)),
                    get_temp: sym(c"nvmlDeviceGetTemperature")
                        .map(|p| std::mem::transmute::<*mut c_void, NvmlDeviceGetTemperature>(p)),
                    get_power: sym(c"nvmlDeviceGetPowerUsage")
                        .map(|p| std::mem::transmute::<*mut c_void, NvmlDeviceGetPowerUsage>(p)),
                    get_clock: sym(c"nvmlDeviceGetClockInfo")
                        .map(|p| std::mem::transmute::<*mut c_void, NvmlDeviceGetClockInfo>(p)),
                };
                // Başarılı başlatma sonrası kütüphane süreç ömrünce bellekte kalır.
                init_guard.0 = None;
                std::mem::forget(guard);
                Some(out)
        }
    }

    fn device_name(api: &NvmlApi) -> String {
        let dev = api.device as *mut c_void;
        let mut name_buf = [0u8; 96];
        if unsafe { (api.get_name)(dev, name_buf.as_mut_ptr(), name_buf.len() as u32) } == 0
        {
            let end = name_buf
                .iter()
                .position(|&b| b == 0)
                .unwrap_or(name_buf.len());
            String::from_utf8_lossy(&name_buf[..end]).trim().to_string()
        } else {
            "NVIDIA GPU".to_string()
        }
    }

    /// Kullanım yüzdesi (kodlayıcı ve çözücü dahil en yükseği) ve bellek yolu yüzdesi.
    fn utilization(api: &NvmlApi) -> (f64, u32) {
        let dev = api.device as *mut c_void;
        let mut util = NvmlUtilization { gpu: 0, memory: 0 };
        let _ = unsafe { (api.get_util)(dev, &mut util) };
        let mut enc_util: u32 = 0;
        let mut dec_util: u32 = 0;
        let mut sampling_us: u32 = 0;
        if let Some(f) = api.get_enc_util
            && unsafe { f(dev, &mut enc_util, &mut sampling_us) } != 0 {
                enc_util = 0;
            }
        if let Some(f) = api.get_dec_util
            && unsafe { f(dev, &mut dec_util, &mut sampling_us) } != 0 {
                dec_util = 0;
            }
        let overall_gpu_util = util.gpu.max(enc_util).max(dec_util).min(100) as f64;
        (overall_gpu_util, util.memory)
    }

    /// Sıcaklık (C), güç (mW) ve saat (MHz); desteklenmeyen sıfır kalır.
    fn sensors(api: &NvmlApi) -> (u32, u32, u32) {
        let dev = api.device as *mut c_void;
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
        (temp_c, power_mw, clock_mhz)
    }

    pub(super) fn read(api: &NvmlApi) -> Option<Value> {
        let dev = api.device as *mut c_void;
        let name = device_name(api);
        let mut mem = NvmlMemory {
            total: 0,
            free: 0,
            used: 0,
        };
        if unsafe { (api.get_memory)(dev, &mut mem) } != 0 {
            return None;
        }
        let (overall_gpu_util, mem_util) = utilization(api);
        let (temp_c, power_mw, clock_mhz) = sensors(api);

        let vram_used_mb = (mem.used as f64 / (1024.0 * 1024.0)).round();
        let vram_total_mb = (mem.total as f64 / (1024.0 * 1024.0)).round();
        let power_w = ((power_mw as f64 / 1000.0) * 10.0).round() / 10.0;

        Some(json!({
            "name": name,
            "vram_used_mb": vram_used_mb,
            "vram_total_mb": vram_total_mb,
            "util_pct": (overall_gpu_util * 10.0).round() / 10.0,
            "mem_util_pct": mem_util as f64,
            "temp_c": temp_c as f64,
            "power_w": power_w,
            "clock_mhz": clock_mhz as f64
        }))
    }
}

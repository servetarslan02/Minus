//! Windows sistem telemetrisi (1 saniyelik arka plan örnekleyici: RAM, CPU + sıcaklık, Disk, NVML GPU).

use serde_json::{json, Value};
use std::{
    process::Command,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex, OnceLock,
    },
    time::{Duration, Instant},
};

const MAX_EMI_CHANNELS: usize = 128;

static TELEMETRY_STOP: AtomicBool = AtomicBool::new(false);
static LAST_TELEMETRY_READ_EPOCH_SECS: AtomicU64 = AtomicU64::new(0);

fn now_epoch_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn mark_telemetry_active() {
    LAST_TELEMETRY_READ_EPOCH_SECS.store(now_epoch_secs(), Ordering::Relaxed);
}

pub fn stop_hw_telemetry() {
    TELEMETRY_STOP.store(true, Ordering::SeqCst);
}

fn validate_emi_channel_count(ch_count: usize) -> Option<usize> {
    if (1..=MAX_EMI_CHANNELS).contains(&ch_count) {
        Some(ch_count)
    } else {
        None
    }
}

fn emi_expected_bytes(channel_count: usize, elem_size: usize) -> Option<u32> {
    let valid_count = validate_emi_channel_count(channel_count)?;
    let total = valid_count.checked_mul(elem_size)?;
    u32::try_from(total).ok()
}

#[derive(Clone, Default)]
struct LiveHwSnapshot {
    gpu: Option<Value>,
    cpu: Option<Value>,
    ram: Option<Value>,
    disk: Option<Value>,
}

static HW_SNAPSHOT: OnceLock<Arc<Mutex<LiveHwSnapshot>>> = OnceLock::new();

fn hw_snapshot_cell() -> &'static Arc<Mutex<LiveHwSnapshot>> {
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

fn run_hw_telemetry_loop(shared: Arc<Mutex<LiveHwSnapshot>>) {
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
            let last_read = LAST_TELEMETRY_READ_EPOCH_SECS.load(Ordering::Relaxed);
            let idle_secs = now_epoch_secs().saturating_sub(last_read);
            let sleep_secs = if last_read > 0 && idle_secs > 30 { 5 } else { 1 };
            for _ in 0..(sleep_secs * 5) {
                if TELEMETRY_STOP.load(Ordering::Relaxed) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(200));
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
            let cur = read_system_times();
            let mut util_pct = 0.0f64;
            if let (Some(prev), Some(now)) = (prev_cpu_times, cur) {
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
                prev_cpu_times = cur;
            }
            let mut obj = json!({
                "util_pct": (util_pct * 10.0).round() / 10.0,
                "cores": cores
            });
            if let Some(tc) = cached_cpu_temp {
                obj["temp_c"] = json!((tc * 10.0).round() / 10.0);
            }
            if let Some(pw) = cached_cpu_power {
                obj["power_w"] = json!((pw * 10.0).round() / 10.0);
            }
            Some(obj)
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

        let mut guard = shared.lock().unwrap_or_else(|e| e.into_inner());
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

pub fn query_system_ram() -> Option<Value> {
    mark_telemetry_active();
    hw_snapshot_cell()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .ram
        .clone()
        .or_else(query_system_ram_live)
}

pub fn query_cpu_stats() -> Option<Value> {
    mark_telemetry_active();
    hw_snapshot_cell()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .cpu
        .clone()
}

pub fn query_disk_stats() -> Option<Value> {
    mark_telemetry_active();
    hw_snapshot_cell()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .disk
        .clone()
        .or_else(query_disk_stats_live)
}

pub fn query_gpu_stats_cached() -> Option<Value> {
    mark_telemetry_active();
    hw_snapshot_cell()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .gpu
        .clone()
}

#[cfg(windows)]
fn query_system_ram_live() -> Option<Value> {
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
fn query_system_ram_live() -> Option<Value> {
    None
}

#[cfg(windows)]
fn read_system_times() -> Option<(u64, u64, u64)> {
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
    let mut idle = FileTime { low: 0, high: 0 };
    let mut kernel = FileTime { low: 0, high: 0 };
    let mut user = FileTime { low: 0, high: 0 };
    if unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) } == 0 {
        return None;
    }
    Some((idle.to_u64(), kernel.to_u64(), user.to_u64()))
}

#[cfg(windows)]
fn wmi_query_f64_values(namespace: &str, query: &str, prop: &str) -> Vec<f64> {
    use windows::core::{BSTR, Interface};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoSetProxyBlanket, CoUninitialize,
        CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, EOAC_NONE, RPC_C_AUTHN_LEVEL_CALL,
        RPC_C_IMP_LEVEL_IMPERSONATE,
    };
    use windows::Win32::System::Variant::VARIANT;
    use windows::Win32::System::Wmi::{
        IWbemLocator, WbemLocator, WBEM_FLAG_FORWARD_ONLY, WBEM_FLAG_RETURN_IMMEDIATELY,
    };

    const RPC_C_AUTHN_WINNT: u32 = 10;
    const RPC_C_AUTHZ_NONE: u32 = 0;

    unsafe {
        let hr_init = CoInitializeEx(None, COINIT_MULTITHREADED);
        let should_uninit = hr_init.is_ok();
        let out = (|| -> Vec<f64> {
            let Ok(locator) = CoCreateInstance::<_, IWbemLocator>(&WbemLocator, None, CLSCTX_INPROC_SERVER) else {
                return Vec::new();
            };
            let Ok(svc) = locator.ConnectServer(
                &BSTR::from(namespace),
                &BSTR::new(),
                &BSTR::new(),
                &BSTR::new(),
                0,
                &BSTR::new(),
                None,
            ) else {
                return Vec::new();
            };
            let _ = CoSetProxyBlanket(
                &svc,
                RPC_C_AUTHN_WINNT,
                RPC_C_AUTHZ_NONE,
                None,
                RPC_C_AUTHN_LEVEL_CALL,
                RPC_C_IMP_LEVEL_IMPERSONATE,
                None,
                EOAC_NONE,
            );
            let Ok(enumerator) = svc.ExecQuery(
                &BSTR::from("WQL"),
                &BSTR::from(query),
                WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
                None,
            ) else {
                return Vec::new();
            };
            let _ = CoSetProxyBlanket(
                &enumerator,
                RPC_C_AUTHN_WINNT,
                RPC_C_AUTHZ_NONE,
                None,
                RPC_C_AUTHN_LEVEL_CALL,
                RPC_C_IMP_LEVEL_IMPERSONATE,
                None,
                EOAC_NONE,
            );
            let mut vals = Vec::new();
            loop {
                let mut objs = [None];
                let mut returned = 0u32;
                let hr = enumerator.Next(2000, &mut objs, &mut returned);
                if hr.is_err() || returned == 0 {
                    break;
                }
                if let Some(obj) = &objs[0] {
                    let mut val = VARIANT::default();
                    if obj
                        .Get(&windows::core::HSTRING::from(prop), 0, &mut val, None, None)
                        .is_ok()
                    {
                        let raw_opt: Option<f64> = u32::try_from(&val)
                            .map(|v| v as f64)
                            .ok()
                            .or_else(|| i32::try_from(&val).map(|v| v as f64).ok())
                            .or_else(|| u64::try_from(&val).map(|v| v as f64).ok())
                            .or_else(|| i64::try_from(&val).map(|v| v as f64).ok())
                            .or_else(|| f64::try_from(&val).ok())
                            .or_else(|| u16::try_from(&val).map(|v| v as f64).ok())
                            .or_else(|| i16::try_from(&val).map(|v| v as f64).ok())
                            .or_else(|| {
                                BSTR::try_from(&val)
                                    .ok()
                                    .and_then(|s| s.to_string().trim().parse::<f64>().ok())
                            });
                        if let Some(raw) = raw_opt {
                            vals.push(raw);
                        }
                    }
                }
            }
            let _ = Interface::as_raw(&svc);
            vals
        })();
        if should_uninit {
            CoUninitialize();
        }
        out
    }
}

#[cfg(windows)]
fn query_cpu_temp_wmi(namespace: &str, query: &str, prop: &str, tenths_kelvin: bool) -> Option<f64> {
    let mut best_c: Option<f64> = None;
    for raw in wmi_query_f64_values(namespace, query, prop) {
        let c = if tenths_kelvin {
            (raw / 10.0) - 273.15
        } else if raw > 200.0 {
            raw - 273.15
        } else {
            raw
        };
        if (15.0..=115.0).contains(&c) {
            best_c = Some(best_c.map_or(c, |prev| prev.max(c)));
        }
    }
    best_c
}

#[cfg(windows)]
fn query_wmi_gpu_engine_util() -> Option<f64> {
    let vals = wmi_query_f64_values(
        "ROOT\\CIMV2",
        "SELECT UtilizationPercentage FROM Win32_PerfFormattedData_GPUPerformanceCounters_GPUEngine",
        "UtilizationPercentage",
    );
    if vals.is_empty() {
        return None;
    }
    let sum: f64 = vals.into_iter().filter(|v| v.is_finite() && *v > 0.0).sum();
    Some(sum.clamp(0.0, 100.0))
}

#[cfg(windows)]
struct EmiCpuPowerMeter {
    handle: windows::Win32::Foundation::HANDLE,
    channel_count: usize,
    target_channel: usize,
    #[cfg(test)]
    channel_name: String,
    prev: Option<(u64, u64)>,
}

#[cfg(windows)]
unsafe impl Send for EmiCpuPowerMeter {}

#[cfg(windows)]
impl Drop for EmiCpuPowerMeter {
    fn drop(&mut self) {
        unsafe {
            let _ = windows::Win32::Foundation::CloseHandle(self.handle);
        }
    }
}

#[cfg(windows)]
impl EmiCpuPowerMeter {
    fn open() -> Option<Self> {
        use std::ffi::c_void;
        use windows::core::PCWSTR;
        use windows::Win32::Devices::DeviceAndDriverInstallation::{
            SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW,
            SetupDiGetDeviceInterfaceDetailW, DIGCF_DEVICEINTERFACE, DIGCF_PRESENT,
            SP_DEVICE_INTERFACE_DATA, SP_DEVICE_INTERFACE_DETAIL_DATA_W,
        };
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::Storage::FileSystem::{
            CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_GENERIC_READ, FILE_SHARE_READ,
            FILE_SHARE_WRITE, OPEN_EXISTING,
        };
        use windows::Win32::System::IO::DeviceIoControl;
        use windows::Win32::System::Power::{
            EMI_CHANNEL_V2, EMI_METADATA_SIZE, EMI_METADATA_V2, EMI_VERSION, EMI_VERSION_V1,
            EMI_VERSION_V2, GUID_DEVICE_ENERGY_METER, IOCTL_EMI_GET_METADATA,
            IOCTL_EMI_GET_METADATA_SIZE, IOCTL_EMI_GET_VERSION,
        };

        unsafe {
            let hdev = SetupDiGetClassDevsW(
                Some(&GUID_DEVICE_ENERGY_METER),
                None,
                None,
                DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
            )
            .ok()?;
            let mut best: Option<(i32, Self)> = None;
            let mut idx = 0u32;
            loop {
                let mut iface_data = SP_DEVICE_INTERFACE_DATA {
                    cbSize: std::mem::size_of::<SP_DEVICE_INTERFACE_DATA>() as u32,
                    ..Default::default()
                };
                if SetupDiEnumDeviceInterfaces(
                    hdev,
                    None,
                    &GUID_DEVICE_ENERGY_METER,
                    idx,
                    &mut iface_data,
                )
                .is_err()
                {
                    break;
                }
                idx += 1;

                let mut req_size = 0u32;
                let _ = SetupDiGetDeviceInterfaceDetailW(
                    hdev,
                    &iface_data,
                    None,
                    0,
                    Some(&mut req_size),
                    None,
                );
                if req_size < std::mem::size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32 {
                    continue;
                }
                let word_len = (req_size as usize).div_ceil(std::mem::size_of::<usize>());
                let mut detail_buf = vec![0usize; word_len];
                let detail_ptr = detail_buf.as_mut_ptr() as *mut SP_DEVICE_INTERFACE_DETAIL_DATA_W;
                (*detail_ptr).cbSize = std::mem::size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
                if SetupDiGetDeviceInterfaceDetailW(
                    hdev,
                    &iface_data,
                    Some(detail_ptr),
                    req_size,
                    None,
                    None,
                )
                .is_err()
                {
                    continue;
                }
                let path_ptr = std::ptr::addr_of!((*detail_ptr).DevicePath) as *const u16;
                let handle_res = CreateFileW(
                    PCWSTR(path_ptr),
                    FILE_GENERIC_READ.0,
                    FILE_SHARE_READ | FILE_SHARE_WRITE,
                    None,
                    OPEN_EXISTING,
                    FILE_ATTRIBUTE_NORMAL,
                    None,
                )
                .or_else(|_| {
                    CreateFileW(
                        PCWSTR(path_ptr),
                        0,
                        FILE_SHARE_READ | FILE_SHARE_WRITE,
                        None,
                        OPEN_EXISTING,
                        FILE_ATTRIBUTE_NORMAL,
                        None,
                    )
                });
                let Ok(handle) = handle_res else {
                    #[cfg(test)]
                    println!("EMI CreateFileW failed idx={}: {:?}", idx, handle_res.err());
                    continue;
                };

                let mut ver = EMI_VERSION::default();
                let mut bytes_ret = 0u32;
                if DeviceIoControl(
                    handle,
                    IOCTL_EMI_GET_VERSION,
                    None,
                    0,
                    Some(&mut ver as *mut _ as *mut c_void),
                    std::mem::size_of::<EMI_VERSION>() as u32,
                    Some(&mut bytes_ret),
                    None,
                )
                .is_err()
                {
                    let _ = CloseHandle(handle);
                    continue;
                }

                let mut meta_size = EMI_METADATA_SIZE::default();
                if DeviceIoControl(
                    handle,
                    IOCTL_EMI_GET_METADATA_SIZE,
                    None,
                    0,
                    Some(&mut meta_size as *mut _ as *mut c_void),
                    std::mem::size_of::<EMI_METADATA_SIZE>() as u32,
                    Some(&mut bytes_ret),
                    None,
                )
                .is_err()
                    || meta_size.MetadataSize == 0
                    || meta_size.MetadataSize > 1024 * 1024
                {
                    let _ = CloseHandle(handle);
                    continue;
                }

                let mut meta_buf = vec![0u8; meta_size.MetadataSize as usize];
                if DeviceIoControl(
                    handle,
                    IOCTL_EMI_GET_METADATA,
                    None,
                    0,
                    Some(meta_buf.as_mut_ptr() as *mut c_void),
                    meta_size.MetadataSize,
                    Some(&mut bytes_ret),
                    None,
                )
                .is_err()
                {
                    let _ = CloseHandle(handle);
                    continue;
                }

                if ver.EmiVersion as u32 == EMI_VERSION_V2
                    && meta_buf.len() >= std::mem::size_of::<EMI_METADATA_V2>()
                {
                    let meta_ptr = meta_buf.as_ptr() as *const EMI_METADATA_V2;
                    let raw_ch_count = std::ptr::read_unaligned(std::ptr::addr_of!((*meta_ptr).ChannelCount)) as usize;
                    let Some(ch_count) = validate_emi_channel_count(raw_ch_count) else {
                        let _ = CloseHandle(handle);
                        continue;
                    };
                    let mut offset = std::mem::offset_of!(EMI_METADATA_V2, Channels);
                    let mut picked: Option<(i32, usize, String)> = None;
                    for ch_idx in 0..ch_count {
                        let Some(hdr_end) = offset.checked_add(std::mem::offset_of!(EMI_CHANNEL_V2, ChannelName)) else {
                            break;
                        };
                        if hdr_end > meta_buf.len() {
                            break;
                        }
                        let ch_ptr = meta_buf.as_ptr().add(offset) as *const EMI_CHANNEL_V2;
                        let name_bytes = std::ptr::read_unaligned(std::ptr::addr_of!((*ch_ptr).ChannelNameSize)) as usize;
                        let name_start = hdr_end;
                        let Some(raw_name_end) = name_start.checked_add(name_bytes) else {
                            break;
                        };
                        let name_end = raw_name_end.min(meta_buf.len());
                        let mut u16s = Vec::with_capacity(name_end.saturating_sub(name_start) / 2);
                        let mut p = name_start;
                        while p + 1 < name_end {
                            let w = u16::from_le_bytes([meta_buf[p], meta_buf[p + 1]]);
                            if w == 0 {
                                break;
                            }
                            u16s.push(w);
                            p += 2;
                        }
                        let name = String::from_utf16_lossy(&u16s);
                        let upper = name.to_uppercase();
                        let score = if upper.contains("RAPL") && (upper.contains("PKG") || upper.contains("PACKAGE")) {
                            100
                        } else if upper.contains("PKG") || upper.contains("PACKAGE") {
                            90
                        } else if upper.contains("RAPL") && upper.contains("PP0") {
                            70
                        } else if upper.contains("CPU") || upper.contains("CORE") {
                            60
                        } else {
                            10
                        };
                        if picked.as_ref().is_none_or(|(s, _, _)| score > *s) {
                            picked = Some((score, ch_idx, name));
                        }
                        if raw_name_end > meta_buf.len() || raw_name_end <= offset {
                            break;
                        }
                        offset = raw_name_end;
                    }
                    if let Some((score, target_ch, _ch_name)) = picked {
                        let mut meter = Self {
                            handle,
                            channel_count: ch_count,
                            target_channel: target_ch,
                            #[cfg(test)]
                            channel_name: _ch_name,
                            prev: None,
                        };
                        let _ = meter.sample_watts();
                        if best.as_ref().is_none_or(|(bs, _)| score > *bs) {
                            best = Some((score, meter));
                        }
                        continue;
                    }
                } else if ver.EmiVersion as u32 == EMI_VERSION_V1 {
                    let mut meter = Self {
                        handle,
                        channel_count: 1,
                        target_channel: 0,
                        #[cfg(test)]
                        channel_name: "EMI_V1".to_string(),
                        prev: None,
                    };
                    let _ = meter.sample_watts();
                    if best.as_ref().is_none_or(|(bs, _)| 5 > *bs) {
                        best = Some((5, meter));
                    }
                    continue;
                }
                let _ = CloseHandle(handle);
            }
            let _ = SetupDiDestroyDeviceInfoList(hdev);
            best.map(|(_, m)| m)
        }
    }

    fn sample_watts(&mut self) -> Option<f64> {
        use std::ffi::c_void;
        use windows::Win32::System::IO::DeviceIoControl;
        use windows::Win32::System::Power::{
            EMI_CHANNEL_MEASUREMENT_DATA, IOCTL_EMI_GET_MEASUREMENT,
        };

        let ch_count = validate_emi_channel_count(self.channel_count)?;
        if self.target_channel >= ch_count {
            return None;
        }
        let mut data = vec![EMI_CHANNEL_MEASUREMENT_DATA::default(); ch_count];
        let mut bytes_ret = 0u32;
        let expected_bytes = emi_expected_bytes(data.len(), std::mem::size_of::<EMI_CHANNEL_MEASUREMENT_DATA>())?;
        let ok = unsafe {
            DeviceIoControl(
                self.handle,
                IOCTL_EMI_GET_MEASUREMENT,
                None,
                0,
                Some(data.as_mut_ptr() as *mut c_void),
                expected_bytes,
                Some(&mut bytes_ret),
                None,
            )
            .is_ok()
        };
        let min_bytes = ((self.target_channel + 1) * std::mem::size_of::<EMI_CHANNEL_MEASUREMENT_DATA>()) as u32;
        if !ok || bytes_ret < min_bytes {
            return None;
        }
        let cur = data[self.target_channel];
        let prev = self.prev.replace((cur.AbsoluteEnergy, cur.AbsoluteTime))?;
        if cur.AbsoluteTime <= prev.1 || cur.AbsoluteEnergy < prev.0 {
            return None;
        }
        // AbsoluteEnergy: picowatt-hours (1 pWh = 3.6e-9 W*s), AbsoluteTime: 100ns ticks (1e-7 s)
        // Watts = (dE * 3.6e-9) / (dT * 1e-7) = (dE * 0.036) / dT
        let de = (cur.AbsoluteEnergy - prev.0) as f64;
        let dt = (cur.AbsoluteTime - prev.1) as f64;
        let watts = (de * 0.036) / dt;
        if watts.is_finite() && (0.0..=500.0).contains(&watts) {
            Some(watts)
        } else {
            None
        }
    }
}

#[cfg(windows)]
fn query_cpu_power_wmi() -> Option<f64> {
    for ns in ["ROOT\\LibreHardwareMonitor", "ROOT\\OpenHardwareMonitor"] {
        for q in [
            "SELECT Value FROM Sensor WHERE SensorType='Power' AND Name LIKE '%Package%'",
            "SELECT Value FROM Sensor WHERE SensorType='Power' AND Name LIKE '%CPU%'",
        ] {
            for raw in wmi_query_f64_values(ns, q, "Value") {
                if raw.is_finite() && (0.1..=500.0).contains(&raw) {
                    return Some(raw);
                }
            }
        }
    }
    None
}

#[cfg(windows)]
fn query_cpu_temp_celsius() -> Option<f64> {
    // 1. Öncelik: Yönetici yetkisi gerektirmeyen Windows ThermalZoneInformation (Kelvin)
    if let Some(c) = query_cpu_temp_wmi(
        "ROOT\\CIMV2",
        "SELECT Temperature FROM Win32_PerfFormattedData_Counters_ThermalZoneInformation",
        "Temperature",
        false,
    ) {
        return Some(c);
    }
    if let Some(c) = query_cpu_temp_wmi(
        "ROOT\\CIMV2",
        "SELECT HighPrecisionTemperature FROM Win32_PerfFormattedData_Counters_ThermalZoneInformation",
        "HighPrecisionTemperature",
        true,
    ) {
        return Some(c);
    }
    // 2. Yedek: ACPI ThermalZone (0.1 Kelvin — yönetici izni varsa)
    if let Some(c) = query_cpu_temp_wmi(
        "ROOT\\WMI",
        "SELECT CurrentTemperature FROM MSAcpi_ThermalZoneTemperature",
        "CurrentTemperature",
        true,
    ) {
        return Some(c);
    }
    // 3. Yedek: LibreHardwareMonitor / OpenHardwareMonitor çalışıyorsa gerçek CPU paket sıcaklığı
    for ns in ["ROOT\\LibreHardwareMonitor", "ROOT\\OpenHardwareMonitor"] {
        if let Some(c) = query_cpu_temp_wmi(
            ns,
            "SELECT Value FROM Sensor WHERE SensorType='Temperature' AND Name LIKE '%CPU%'",
            "Value",
            false,
        ) {
            return Some(c);
        }
    }
    None
}

#[cfg(all(windows, test))]
fn query_cpu_stats_live_once() -> Option<Value> {
    let cores = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(0);
    let t1 = read_system_times()?;
    std::thread::sleep(Duration::from_millis(80));
    let t2 = read_system_times().unwrap_or(t1);
    let idle_d = t2.0.saturating_sub(t1.0);
    let total_d = t2
        .1
        .saturating_sub(t1.1)
        .saturating_add(t2.2.saturating_sub(t1.2));
    let util_pct = if total_d > 0 {
        let busy = total_d.saturating_sub(idle_d);
        ((busy as f64 / total_d as f64) * 100.0).clamp(0.0, 100.0)
    } else {
        0.0
    };
    let mut obj = json!({
        "util_pct": (util_pct * 10.0).round() / 10.0,
        "cores": cores
    });
    if let Some(tc) = query_cpu_temp_celsius() {
        obj["temp_c"] = json!((tc * 10.0).round() / 10.0);
    }
    Some(obj)
}

#[cfg(all(not(windows), test))]
fn query_cpu_stats_live_once() -> Option<Value> {
    None
}

#[cfg(windows)]
fn extract_windows_drive_letter(path_str: &str) -> Option<char> {
    let s = path_str.strip_prefix(r"\\?\").unwrap_or(path_str);
    let b = s.as_bytes();
    if b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
        Some((b[0] as char).to_ascii_uppercase())
    } else {
        None
    }
}

#[cfg(windows)]
fn query_disk_stats_live() -> Option<Value> {
    unsafe extern "system" {
        fn GetDiskFreeSpaceExW(
            lp_directory_name: *const u16,
            lp_free_bytes_available: *mut u64,
            lp_total_number_of_bytes: *mut u64,
            lp_total_number_of_free_bytes: *mut u64,
        ) -> i32;
    }
    let root_path = minus_core::AppPaths::from_env().root;
    let resolved = std::fs::canonicalize(&root_path).unwrap_or(root_path);
    let drive_letter = extract_windows_drive_letter(&resolved.to_string_lossy()).unwrap_or('C');
    let root: [u16; 4] = [drive_letter as u16, b':' as u16, b'\\' as u16, 0];
    let mut free_avail: u64 = 0;
    let mut total_bytes: u64 = 0;
    let mut total_free: u64 = 0;
    if unsafe {
        GetDiskFreeSpaceExW(
            root.as_ptr(),
            &mut free_avail,
            &mut total_bytes,
            &mut total_free,
        )
    } == 0
        || total_bytes == 0
    {
        return None;
    }
    let total_gb = total_bytes as f64 / (1024.0 * 1024.0 * 1024.0);
    let used_gb = total_bytes.saturating_sub(total_free) as f64 / (1024.0 * 1024.0 * 1024.0);
    Some(json!({
        "drive": format!("{drive_letter}:"),
        "used_gb": (used_gb * 10.0).round() / 10.0,
        "total_gb": (total_gb * 10.0).round() / 10.0
    }))
}

#[cfg(not(windows))]
fn query_disk_stats_live() -> Option<Value> {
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
    type NvmlDeviceGetEngineUtil = unsafe extern "C" fn(*mut c_void, *mut u32, *mut u32) -> i32;
    type NvmlDeviceGetTemperature = unsafe extern "C" fn(*mut c_void, u32, *mut u32) -> i32;
    type NvmlDeviceGetPowerUsage = unsafe extern "C" fn(*mut c_void, *mut u32) -> i32;
    type NvmlDeviceGetClockInfo = unsafe extern "C" fn(*mut c_void, u32, *mut u32) -> i32;

    struct NvmlApi {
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

    static NVML: OnceLock<Option<NvmlApi>> = OnceLock::new();
    let api = NVML
        .get_or_init(|| unsafe {
            // DLL hijacking önlemi: yalnızca mutlak sistem yollarını dene.
            let mut h = LoadLibraryA(c"C:\\Windows\\System32\\nvml.dll".as_ptr() as *const u8);
            if h.is_null() {
                h = LoadLibraryA(
                    c"C:\\Program Files\\NVIDIA Corporation\\NVSMI\\nvml.dll".as_ptr() as *const u8,
                );
            }
            if h.is_null() {
                return None;
            }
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
    // Görev Yöneticisi ile uyumlu: NVML (3D/CUDA/NVENC/NVDEC) + Windows WDDM GPU Engine sayacı
    let nvml_util = util.gpu.max(enc_util).max(dec_util).min(100) as f64;
    let overall_gpu_util = if nvml_util > 0.0 {
        nvml_util
    } else {
        // Ağır WMI GPUEngine sorgusunu en fazla 5 saniyede bir, başarısızsa geri çekilmeyle çalıştır
        static LAST_WMI_GPU: OnceLock<Mutex<(Instant, f64, u64)>> = OnceLock::new();
        let cell = LAST_WMI_GPU.get_or_init(|| {
            Mutex::new((Instant::now() - Duration::from_secs(60), 0.0, 5))
        });
        let mut g = cell.lock().unwrap_or_else(|e| e.into_inner());
        if !TELEMETRY_STOP.load(Ordering::Relaxed) && g.0.elapsed() >= Duration::from_secs(g.2) {
            if let Some(v) = query_wmi_gpu_engine_util() {
                g.1 = v;
                g.2 = if v > 0.0 { 5 } else { 15 };
            } else {
                g.1 = 0.0;
                g.2 = (g.2.saturating_mul(2)).min(60);
            }
            g.0 = Instant::now();
        }
        g.1.max(nvml_util)
    };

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
        "util_pct": (overall_gpu_util * 10.0).round() / 10.0,
        "mem_util_pct": util.memory as f64,
        "temp_c": temp_c as f64,
        "power_w": power_w,
        "clock_mhz": clock_mhz as f64
    }))
}

fn query_gpu_stats_live() -> Option<Value> {
    use std::sync::atomic::{AtomicBool, Ordering};
    static NVIDIA_SMI_MISSING: AtomicBool = AtomicBool::new(false);

    #[cfg(windows)]
    if let Some(nvml_gpu) = query_gpu_stats_nvml() {
        return Some(nvml_gpu);
    }

    if NVIDIA_SMI_MISSING.load(Ordering::Relaxed) {
        return None;
    }

    #[cfg(windows)]
    use std::os::windows::process::CommandExt;
    use std::process::Stdio;
    let mut cmd = Command::new("nvidia-smi");
    cmd.args([
        "--query-gpu=name,memory.used,memory.total,utilization.gpu,utilization.memory,temperature.gpu,power.draw,clocks.sm",
        "--format=csv,noheader,nounits",
    ]);
    cmd.stdout(Stdio::piped()).stderr(Stdio::null());
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            NVIDIA_SMI_MISSING.store(true, Ordering::Relaxed);
            return None;
        }
        Err(_) => return None,
    };
    let stdout_pipe = child.stdout.take();
    let reader = std::thread::spawn(move || {
        use std::io::Read;
        let mut buf = Vec::with_capacity(512);
        if let Some(out) = stdout_pipe {
            let _ = out.take(64 * 1024).read_to_end(&mut buf);
        }
        buf
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = reader.join();
                    return None;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = reader.join();
                return None;
            }
        }
    };
    let stdout_bytes = reader.join().unwrap_or_default();
    if !status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&stdout_bytes);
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sys_stats_live_telemetry_check() {
        let gpu = query_gpu_stats_live();
        let cpu = query_cpu_stats_live_once();
        let ram = query_system_ram_live();
        let disk = query_disk_stats_live();
        #[cfg(windows)]
        {
            if let Some(mut emi) = EmiCpuPowerMeter::open() {
                println!(
                    "EMI opened: channel='{}' ({}/{})",
                    emi.channel_name, emi.target_channel, emi.channel_count
                );
                std::thread::sleep(Duration::from_millis(500));
                let w1 = emi.sample_watts();
                std::thread::sleep(Duration::from_millis(500));
                let w2 = emi.sample_watts();
                println!("EMI watts: sample1={:?}, sample2={:?}", w1, w2);
            } else {
                println!("EMI open() returned None");
            }
        }
        println!("GPU: {:?}", gpu);
        println!("CPU: {:?}", cpu);
        println!("RAM: {:?}", ram);
        println!("DISK: {:?}", disk);
        assert!(cpu.is_some());
        assert!(ram.is_some());
        assert!(disk.is_some());
    }

    #[test]
    fn emi_channel_count_and_expected_bytes_reject_overflow_and_bounds() {
        assert_eq!(validate_emi_channel_count(0), None);
        assert_eq!(validate_emi_channel_count(1), Some(1));
        assert_eq!(validate_emi_channel_count(128), Some(128));
        assert_eq!(validate_emi_channel_count(129), None);
        assert_eq!(validate_emi_channel_count(usize::MAX), None);

        assert_eq!(emi_expected_bytes(0, 16), None);
        assert_eq!(emi_expected_bytes(129, 16), None);
        assert_eq!(emi_expected_bytes(4, 16), Some(64));
        assert_eq!(emi_expected_bytes(16, usize::MAX), None);
    }

    #[cfg(windows)]
    #[test]
    fn extract_windows_drive_letter_handles_relative_verbatim_and_unc() {
        assert_eq!(extract_windows_drive_letter(r"C:\Users\serve\Minus"), Some('C'));
        assert_eq!(extract_windows_drive_letter(r"\\?\d:\Projects"), Some('D'));
        assert_eq!(extract_windows_drive_letter(r"Minus\data"), None);
        assert_eq!(extract_windows_drive_letter(r"\\server\share\path"), None);
        assert_eq!(extract_windows_drive_letter(""), None);
    }
}

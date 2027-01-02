//! İşlemci kullanımı, sıcaklığı ve gücü.


#[cfg(test)]
use super::*;

pub(super) const MAX_EMI_CHANNELS: usize = 128;

pub(super) fn validate_emi_channel_count(ch_count: usize) -> Option<usize> {
    if (1..=MAX_EMI_CHANNELS).contains(&ch_count) {
        Some(ch_count)
    } else {
        None
    }
}

pub(super) fn emi_expected_bytes(channel_count: usize, elem_size: usize) -> Option<u32> {
    let valid_count = validate_emi_channel_count(channel_count)?;
    let total = valid_count.checked_mul(elem_size)?;
    u32::try_from(total).ok()
}

#[cfg(windows)]
pub(super) fn read_system_times() -> Option<(u64, u64, u64)> {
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
pub(super) fn wmi_query_f64_values(namespace: &str, query: &str, prop: &str) -> Vec<f64> {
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
                        let raw_opt = variant_f64(&val);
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

/// WMI değerinin sayı karşılığı; metin de okunur.
fn variant_f64(val: &windows::Win32::System::Variant::VARIANT) -> Option<f64> {
    use windows::core::BSTR;
    let raw_opt: Option<f64> = u32::try_from(val)
        .map(|v| v as f64)
        .ok()
        .or_else(|| i32::try_from(val).map(|v| v as f64).ok())
        .or_else(|| u64::try_from(val).map(|v| v as f64).ok())
        .or_else(|| i64::try_from(val).map(|v| v as f64).ok())
        .or_else(|| f64::try_from(val).ok())
        .or_else(|| u16::try_from(val).map(|v| v as f64).ok())
        .or_else(|| i16::try_from(val).map(|v| v as f64).ok())
        .or_else(|| {
            BSTR::try_from(val)
                .ok()
                .and_then(|s| s.to_string().trim().parse::<f64>().ok())
        });
    raw_opt
}

#[cfg(windows)]
pub(super) fn query_cpu_temp_wmi(namespace: &str, query: &str, prop: &str, tenths_kelvin: bool) -> Option<f64> {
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
pub(super) struct EmiCpuPowerMeter {
    pub(super) handle: windows::Win32::Foundation::HANDLE,
    pub(super) channel_count: usize,
    pub(super) target_channel: usize,
    #[cfg(test)]
    pub(super) channel_name: String,
    pub(super) prev: Option<(u64, u64)>,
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
    pub(super) fn open() -> Option<Self> {
        use windows::Win32::Devices::DeviceAndDriverInstallation::{
            SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW,
            DIGCF_DEVICEINTERFACE, DIGCF_PRESENT, SP_DEVICE_INTERFACE_DATA,
        };
        use windows::Win32::System::Power::GUID_DEVICE_ENERGY_METER;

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
                if SetupDiEnumDeviceInterfaces(hdev, None, &GUID_DEVICE_ENERGY_METER, idx, &mut iface_data).is_err() {
                    break;
                }
                idx += 1;
                if let Some((score, meter)) = emi::open_interface(hdev, &iface_data).and_then(|h| Self::probe(h))
                    && best.as_ref().is_none_or(|(bs, _)| score > *bs)
                {
                    best = Some((score, meter));
                }
            }
            let _ = SetupDiDestroyDeviceInfoList(hdev);
            best.map(|(_, m)| m)
        }
    }

    /// Açılan aygıtta işlemci enerji kanalını arar. Kullanılamayan aygıtın tutamacı kapatılır.
    unsafe fn probe(handle: windows::Win32::Foundation::HANDLE) -> Option<(i32, Self)> {
        use windows::Win32::System::Power::{EMI_METADATA_V2, EMI_VERSION_V1, EMI_VERSION_V2};
        let close = || {
            let _ = unsafe { windows::Win32::Foundation::CloseHandle(handle) };
        };
        let Some((version, meta_buf)) = (unsafe { emi::read_metadata(handle) }) else {
            close();
            return None;
        };
        let (score, channel_count, target_channel, _name) = if version == EMI_VERSION_V2
            && meta_buf.len() >= std::mem::size_of::<EMI_METADATA_V2>()
        {
            let meta_ptr = meta_buf.as_ptr() as *const EMI_METADATA_V2;
            let raw_count = unsafe { std::ptr::read_unaligned(std::ptr::addr_of!((*meta_ptr).ChannelCount)) } as usize;
            let picked = validate_emi_channel_count(raw_count)
                .and_then(|count| unsafe { emi::pick_channel(&meta_buf, count) }.map(|(s, ch, name)| (s, count, ch, name)));
            let Some(picked) = picked else {
                close();
                return None;
            };
            picked
        } else if version == EMI_VERSION_V1 {
            (5, 1, 0, "EMI_V1".to_string())
        } else {
            close();
            return None;
        };
        let mut meter = Self {
            handle,
            channel_count,
            target_channel,
            #[cfg(test)]
            channel_name: _name,
            prev: None,
        };
        let _ = meter.sample_watts();
        Some((score, meter))
    }

    pub(super) fn sample_watts(&mut self) -> Option<f64> {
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
pub(super) fn query_cpu_power_wmi() -> Option<f64> {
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
pub(super) fn query_cpu_temp_celsius() -> Option<f64> {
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
pub(super) fn query_cpu_stats_live_once() -> Option<Value> {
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
pub(super) fn query_cpu_stats_live_once() -> Option<Value> {
    None
}

/// Windows enerji ölçer (EMI) aygıtından bilgi okuma.
#[cfg(windows)]
mod emi {
    use std::ffi::c_void;
    use windows::core::PCWSTR;
    use windows::Win32::Devices::DeviceAndDriverInstallation::{
        SetupDiGetDeviceInterfaceDetailW, HDEVINFO, SP_DEVICE_INTERFACE_DATA, SP_DEVICE_INTERFACE_DETAIL_DATA_W,
    };
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_GENERIC_READ, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };
    use windows::Win32::System::IO::DeviceIoControl;
    use windows::Win32::System::Power::{
        EMI_CHANNEL_V2, EMI_METADATA_SIZE, EMI_VERSION, IOCTL_EMI_GET_METADATA, IOCTL_EMI_GET_METADATA_SIZE,
        IOCTL_EMI_GET_VERSION,
    };

    /// Listedeki aygıtı okuma için, izin yoksa erişimsiz açar.
    pub(super) unsafe fn open_interface(hdev: HDEVINFO, iface_data: &SP_DEVICE_INTERFACE_DATA) -> Option<HANDLE> {
        let mut req_size = 0u32;
        let _ = unsafe { SetupDiGetDeviceInterfaceDetailW(hdev, iface_data, None, 0, Some(&mut req_size), None) };
        if req_size < std::mem::size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32 {
            return None;
        }
        let word_len = (req_size as usize).div_ceil(std::mem::size_of::<usize>());
        let mut detail_buf = vec![0usize; word_len];
        let detail_ptr = detail_buf.as_mut_ptr() as *mut SP_DEVICE_INTERFACE_DETAIL_DATA_W;
        unsafe {
            (*detail_ptr).cbSize = std::mem::size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
            SetupDiGetDeviceInterfaceDetailW(hdev, iface_data, Some(detail_ptr), req_size, None, None).ok()?;
            let path = PCWSTR(std::ptr::addr_of!((*detail_ptr).DevicePath) as *const u16);
            let open = |access: u32| {
                CreateFileW(path, access, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, None)
            };
            open(FILE_GENERIC_READ.0).or_else(|_| open(0)).ok()
        }
    }

    /// Aygıtın EMI sürümü ve kanal tanımları.
    pub(super) unsafe fn read_metadata(handle: HANDLE) -> Option<(u32, Vec<u8>)> {
        let mut bytes_ret = 0u32;
        let mut query = |code: u32, out: *mut c_void, len: u32| unsafe {
            DeviceIoControl(handle, code, None, 0, Some(out), len, Some(&mut bytes_ret), None).ok()
        };
        let mut ver = EMI_VERSION::default();
        query(IOCTL_EMI_GET_VERSION, &mut ver as *mut _ as *mut c_void, std::mem::size_of::<EMI_VERSION>() as u32)?;
        let mut meta_size = EMI_METADATA_SIZE::default();
        query(
            IOCTL_EMI_GET_METADATA_SIZE,
            &mut meta_size as *mut _ as *mut c_void,
            std::mem::size_of::<EMI_METADATA_SIZE>() as u32,
        )?;
        if meta_size.MetadataSize == 0 || meta_size.MetadataSize > 1024 * 1024 {
            return None;
        }
        let mut meta_buf = vec![0u8; meta_size.MetadataSize as usize];
        query(IOCTL_EMI_GET_METADATA, meta_buf.as_mut_ptr() as *mut c_void, meta_size.MetadataSize)?;
        Some((ver.EmiVersion as u32, meta_buf))
    }

    /// Kanal adına göre işlemci paket enerjisine en yakın olanın puanı.
    fn channel_score(name: &str) -> i32 {
        let upper = name.to_uppercase();
        let package = upper.contains("PKG") || upper.contains("PACKAGE");
        if upper.contains("RAPL") && package {
            100
        } else if package {
            90
        } else if upper.contains("RAPL") && upper.contains("PP0") {
            70
        } else if upper.contains("CPU") || upper.contains("CORE") {
            60
        } else {
            10
        }
    }

    /// En yüksek puanlı kanal: (puan, sıra, ad).
    pub(super) unsafe fn pick_channel(meta_buf: &[u8], channel_count: usize) -> Option<(i32, usize, String)> {
        use windows::Win32::System::Power::EMI_METADATA_V2;
        let mut offset = std::mem::offset_of!(EMI_METADATA_V2, Channels);
        let mut picked: Option<(i32, usize, String)> = None;
        for ch_idx in 0..channel_count {
            let Some(name_start) = offset.checked_add(std::mem::offset_of!(EMI_CHANNEL_V2, ChannelName)) else {
                break;
            };
            if name_start > meta_buf.len() {
                break;
            }
            let ch_ptr = unsafe { meta_buf.as_ptr().add(offset) } as *const EMI_CHANNEL_V2;
            let name_bytes = unsafe { std::ptr::read_unaligned(std::ptr::addr_of!((*ch_ptr).ChannelNameSize)) } as usize;
            let Some(raw_name_end) = name_start.checked_add(name_bytes) else {
                break;
            };
            let name_end = raw_name_end.min(meta_buf.len());
            let units: Vec<u16> = meta_buf[name_start..name_end.max(name_start)]
                .as_chunks::<2>().0.iter()
                .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
                .take_while(|&unit| unit != 0)
                .collect();
            let name = String::from_utf16_lossy(&units);
            let score = channel_score(&name);
            if picked.as_ref().is_none_or(|(s, _, _)| score > *s) {
                picked = Some((score, ch_idx, name));
            }
            if raw_name_end > meta_buf.len() || raw_name_end <= offset {
                break;
            }
            offset = raw_name_end;
        }
        picked
    }
}

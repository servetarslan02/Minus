//! Bellek ölçümü.

use super::*;

#[cfg(windows)]
pub(super) fn query_system_ram_live() -> Option<Value> {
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
pub(super) fn query_system_ram_live() -> Option<Value> {
    None
}

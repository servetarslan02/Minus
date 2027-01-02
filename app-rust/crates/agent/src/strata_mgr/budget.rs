//! Bellek miktarını ölçer ve motorun bellek payını hesaplar.


#[cfg(windows)]
pub(super) fn detect_ram_gib() -> Option<(f64, f64)> {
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
    let ok = unsafe { GlobalMemoryStatusEx(&mut st as *mut MemoryStatusEx) };
    if ok != 0 && st.ull_total_phys > 0 {
        const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
        Some((st.ull_total_phys as f64 / GIB, st.ull_avail_phys as f64 / GIB))
    } else {
        None
    }
}

#[cfg(not(windows))]
pub(super) fn detect_ram_gib() -> Option<(f64, f64)> {
    None
}

/// Profile yazılan değer kalıcıdır; bu yüzden o an boş olan belleğe değil toplam belleğe bakar.
/// 24 GiB ve altı sistemlerde `STRATA_RAM_KEEP_GIB` tek başına 15+ GB uzman arenasında
/// RAM'i kısıtlamadığı için gerçek `--resident-budget-gib` tavanını hesaplar.
pub(super) fn compute_resident_budget_gib(total_ram_gib: f64, ram_keep_gib: u64) -> Option<u64> {
    if ram_keep_gib == 0 || total_ram_gib <= 0.0 || total_ram_gib > 24.5 {
        return None;
    }
    // Windows + Minus + WebView2 taban tüketimi (~6 GiB) + kullanıcının istediği boş RAM payı
    let budget = (total_ram_gib - (ram_keep_gib as f64) - 6.0).floor();
    Some((budget as i64).clamp(2, 12) as u64)
}

//! Disk doluluk ve hız ölçümü.

use super::*;

#[cfg(windows)]
pub(super) fn extract_windows_drive_letter(path_str: &str) -> Option<char> {
    let s = path_str.strip_prefix(r"\\?\").unwrap_or(path_str);
    let b = s.as_bytes();
    if b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
        Some((b[0] as char).to_ascii_uppercase())
    } else {
        None
    }
}

#[cfg(windows)]
pub(super) fn query_disk_stats_live() -> Option<Value> {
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
pub(super) fn query_disk_stats_live() -> Option<Value> {
    None
}

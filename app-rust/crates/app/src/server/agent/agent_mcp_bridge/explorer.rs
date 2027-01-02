//! Gezgin penceresi açar.

use super::*;

pub(super) fn validate_explorer_target_dir(target_dir: Option<&str>) -> Result<String, String> {
    let Some(raw) = target_dir.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok("shell:MyComputerFolder".to_string());
    };
    if raw.starts_with('-') || raw.starts_with('/') {
        return Err("Güvenlik engeli: explorer hedefi bayrak ile başlayamaz.".to_string());
    }
    if raw.starts_with(r"\\") {
        return Err("Güvenlik engeli: UNC ağ yolları engellendi.".to_string());
    }
    let low = raw.to_ascii_lowercase();
    if low.contains("://")
        || (low.contains(':') && !low.as_bytes().get(1).is_some_and(|&b| b == b':'))
    {
        return Err("Güvenlik engeli: URI şemaları explorer hedefi olarak kabul edilmez.".to_string());
    }
    let p = std::path::Path::new(raw);
    let canon = std::fs::canonicalize(p)
        .map_err(|e| format!("Hedef dizin doğrulanamadı ({raw}): {e}"))?;
    if !canon.is_dir() {
        return Err("Hedef yol bir dizin olmalıdır.".to_string());
    }
    if is_protected_windows_path(&canon) {
        return Err("Güvenlik engeli: korumalı Windows sistem dizini açılamaz.".to_string());
    }
    let s = canon.to_string_lossy().to_string();
    Ok(s.strip_prefix(r"\\?\").unwrap_or(&s).to_string())
}

#[cfg(windows)]
pub(super) fn explorer_windows() -> Vec<win_native::WinInfo> {
    let mut all = win_native::list_visible_windows();
    all.retain(|w| matches!(w.class_name.as_str(), "CabinetWClass" | "ExploreWClass"));
    all
}

#[cfg(windows)]
pub(in super::super) fn open_explorer_window_windows(target_dir: Option<&str>) -> Result<String, String> {
    let target = validate_explorer_target_dir(target_dir)?;
    #[cfg(windows)]
    let already_open: Vec<_> = explorer_windows().into_iter().map(|w| w.hwnd).collect();
    std::process::Command::new("explorer.exe")
        .arg(&target)
        .spawn()
        .map_err(|e| format!("Dosya Gezgini açılamadı: {e}"))?;
    #[cfg(windows)]
    {
        for _ in 0..16 {
            if let Some(w) = explorer_windows().into_iter().find(|w| !already_open.contains(&w.hwnd)) {
                win_native::force_focus(w.hwnd);
                return Ok(format!(
                    "Yeni Dosya Gezgini penceresi açıldı ve öne getirildi: {} (PID={})",
                    w.title, w.pid
                ));
            }
            std::thread::sleep(std::time::Duration::from_millis(150));
        }
    }
    Ok(format!("Dosya Gezgini başlatıldı ({target}), pencere yükleniyor."))
}

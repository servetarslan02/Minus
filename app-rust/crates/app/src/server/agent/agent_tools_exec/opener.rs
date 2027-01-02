//! Adresi ya da dosyayı kabuk kullanmadan açar.

use super::*;

pub(crate) fn validate_open_browser_target(raw_url: &str, web_port: u16, workspace_root: &Path) -> Result<String, String> {
    let trimmed = raw_url.trim();
    if trimmed.is_empty() || trimmed.chars().any(|c| c.is_control()) {
        return Err("Hata: Geçerli bir http(s) URL veya yerel medya/3B/PDF dosya yolu gerekli.".to_string());
    }
    let low = trimmed.to_ascii_lowercase();
    if low.starts_with("http://") || low.starts_with("https://") {
        if trimmed.chars().any(|c| matches!(c, '"' | '<' | '>' | '|' | '`' | ' ' | '\t')) {
            return Err("Güvenlik engeli: URL geçersiz/tehlikeli karakter içeriyor.".to_string());
        }
        let safe = crate::server::chat::tool_runner::validate_agent_browser_url(trimmed)?;
        minus_browser::WebAccessPolicy::for_public_web().check_url(&safe)?;
        return Ok(safe);
    }
    if low.starts_with("javascript:") || low.starts_with("vbscript:") || low.starts_with("data:") {
        return Err("Hata: Tehlikeli URL şeması engellendi.".to_string());
    }
    let cleaned = trimmed
        .strip_prefix("file:")
        .map(|s| s.trim_start_matches('/'))
        .unwrap_or(trimmed);
    let raw_pb = std::path::PathBuf::from(cleaned);
    let pb = if raw_pb.is_absolute() {
        raw_pb
    } else {
        workspace_root.join(raw_pb)
    };
    if is_protected_windows_path(&pb) {
        return Err("Güvenlik engeli: Korumalı sistem veya sır dosyası tarayıcıda açılamaz.".to_string());
    }
    let ext = pb
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    let is_supported_media = media_api::media_type(&ext).is_some_and(|(_, kind)| kind != "text") || matches!(ext.as_str(), "html" | "md" | "txt");
    if !is_supported_media {
        return Err("Hata: Geçerli bir http:// veya https:// URL ya da desteklenen bir yerel dosya (HTML, resim, ses, video, 3B, PDF, tablo) gerekli.".to_string());
    }
    let meta = fs::symlink_metadata(&pb)
        .map_err(|_| "Hata: Yerel medya dosyası bulunamadı.".to_string())?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err("Güvenlik engeli: Sembolik bağ veya dizin tarayıcıda açılamaz.".to_string());
    }
    let canon_root = fs::canonicalize(workspace_root)
        .map_err(|e| format!("Çalışma alanı kökü çözülemedi: {e}"))?;
    let canon_file = fs::canonicalize(&pb)
        .map_err(|e| format!("Dosya yolu çözülemedi: {e}"))?;
    if !canon_file.starts_with(&canon_root) {
        return Err("Güvenlik engeli: Çalışma alanı dışındaki yerel dosya tarayıcıda açılamaz. Dosyayı sohbet klasörüne kopyalayıp oradan aç.".to_string());
    }
    let canon_str = canon_file.to_string_lossy();
    let clean_for_url = canon_str.strip_prefix("\\\\?\\").unwrap_or(&canon_str);
    let mut encoded = String::with_capacity(clean_for_url.len() * 2);
    for b in clean_for_url.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            encoded.push(*b as char);
        } else {
            encoded.push_str(&format!("%{:02X}", b));
        }
    }
    Ok(format!("{}/?media_viewer={encoded}", minus_core::local_url(web_port)))
}

pub(in super::super) fn open_url_without_shell(target_url: &str) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        #[link(name = "shell32")]
        unsafe extern "system" {
            fn ShellExecuteW(
                hwnd: *mut std::ffi::c_void,
                lp_operation: *const u16,
                lp_file: *const u16,
                lp_parameters: *const u16,
                lp_directory: *const u16,
                n_show_cmd: i32,
            ) -> isize;
        }
        let op: Vec<u16> = OsStr::new("open").encode_wide().chain(Some(0)).collect();
        let file: Vec<u16> = OsStr::new(target_url).encode_wide().chain(Some(0)).collect();
        // SAFETY: Geçerli null-sonlandırılmış UTF-16 işaretçileri ShellExecuteW'ye aktarılır;
        // cmd.exe kabuk yorumlaması yapılmaz.
        let rc = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                op.as_ptr(),
                file.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                1,
            )
        };
        if rc <= 32 {
            return Err(format!("ShellExecuteW başarısız (kod: {rc})"));
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        Command::new("xdg-open")
            .arg(target_url)
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
}

//! Profil dosyasının yazımı, kilidi, silinmesi ve izinli klasörleri.

use minus_core::Locked as _;
use super::*;

/// Profil okunup değiştirilip yazılırken ikinci bir kayıt araya girmesin.
pub(crate) fn profile_write_lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.locked()
}

/// Motorların açıldığı andaki profilleri. Minus'un açmadığı motor için ilk kayıttan önceki hâli alınır.
pub(super) static ENGINE_PROFILES: Mutex<Vec<(PathBuf, Value)>> = Mutex::new(Vec::new());

pub(super) fn engine_profile(config_path: &Path, first_seen: Option<&Value>) -> Option<Value> {
    let path = fs::canonicalize(config_path).unwrap_or_else(|_| config_path.to_path_buf());
    let mut known = ENGINE_PROFILES.locked();
    if let Some((_, profile)) = known.iter().find(|(p, _)| *p == path) {
        return Some(profile.clone());
    }
    known.push((path, first_seen?.clone()));
    first_seen.cloned()
}

pub(crate) fn remember_engine_profile(config_path: &Path) {
    let path = fs::canonicalize(config_path).unwrap_or_else(|_| config_path.to_path_buf());
    let profile = fs::read_to_string(config_path).ok().and_then(|raw| serde_json::from_str(strip_utf8_bom(&raw)).ok());
    let mut known = ENGINE_PROFILES.locked();
    known.retain(|(p, _)| *p != path);
    if let Some(profile) = profile {
        known.push((path, profile));
    }
}

pub(super) fn write_strata_profile(config_path: &Path, cfg: &Value) -> Result<(), String> {
    let formatted = serde_json::to_string_pretty(cfg)
        .map_err(|e| format!("JSON serileştirme hatası: {e}"))?;
    static CFG_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = CFG_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = config_path.with_file_name(format!(
        ".{}.{}.{seq}.tmp",
        config_path.file_name().and_then(|n| n.to_str()).unwrap_or("strata"),
        std::process::id()
    ));
    fs::write(&tmp, &formatted)
        .map_err(|e| format!("Strata yapılandırması geçici dosyaya yazılamadı: {e}"))?;
    if fs::rename(&tmp, config_path).is_err() {
        let res = fs::write(config_path, &formatted);
        let _ = fs::remove_file(&tmp);
        res.map_err(|e| format!("Strata yapılandırması yazılamadı: {e}"))?;
    }
    Ok(())
}

/// Önceki sürümlerin kaydettiği ama motora ulaşmayan değerler, model açılmadan yerine taşınır.
pub(crate) fn align_strata_profile(config_path: &Path) -> Result<(), String> {
    let _writing = profile_write_lock();
    let raw = fs::read_to_string(config_path).map_err(|e| e.to_string())?;
    let mut cfg: Value = serde_json::from_str(strip_utf8_bom(&raw)).map_err(|e| e.to_string())?;
    let before = cfg.clone();
    if let Some(obj) = cfg.as_object_mut() {
        strata_settings::align(obj);
    }
    if cfg != before { write_strata_profile(config_path, &cfg) } else { Ok(()) }
}

pub(super) fn validate_strata_profile_path_in_dirs(
    config_path: &Path,
    allowed_roots: &[(PathBuf, Option<&str>)],
) -> Result<PathBuf, String> {
    let raw_str = config_path.to_string_lossy();
    if raw_str.trim().is_empty() {
        return Err("Profil yolu boş olamaz.".to_string());
    }
    if raw_str.chars().any(|c| c == '\0' || c == '\n' || c == '\r') {
        return Err("Profil yolu geçersiz kontrol karakteri içeriyor.".to_string());
    }
    if config_path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
        != Some("json")
    {
        return Err("Yalnızca .json uzantılı Strata profil dosyaları değiştirilebilir.".to_string());
    }
    if !config_path.is_file() {
        return Err(format!("Profil dosyası bulunamadı: {}", config_path.display()));
    }
    let canon_target = fs::canonicalize(config_path)
        .map_err(|e| format!("Profil yolu doğrulanamadı: {e}"))?;
    for (root, prefix_opt) in allowed_roots {
        let Ok(canon_root) = fs::canonicalize(root) else {
            continue;
        };
        if canon_target.parent() == Some(canon_root.as_path()) {
            let file_name = canon_target
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("");
            if prefix_opt.map(|pref| file_name.starts_with(pref)).unwrap_or(true) {
                return Ok(canon_target);
            }
        }
    }
    Err("Güvenlik engeli: yalnızca Strata profil dizinlerindeki JSON dosyaları değiştirilebilir.".to_string())
}

pub(crate) fn allowed_strata_profile_roots() -> Vec<(PathBuf, Option<&'static str>)> {
    let mut roots = Vec::new();
    if let Some(home) = user_home_dir() {
        roots.push((home.join(".strata").join("data").join("native-instances"), None));
    }
    if let Some(local) = local_appdata_dir() {
        roots.push((local.join("Strata").join("install"), Some("strata-")));
    }
    roots
}

/// Yalnızca izin verilen Strata profil dizinlerindeki tekil `.json` profil dosyasını siler;
/// model ağırlık dosyalarına (`.gguf`, `.strata`, `mmproj`, `mtp`) kesinlikle dokunmaz.
pub fn delete_strata_profile_in_dirs(
    config_path: &Path,
    allowed_roots: &[(PathBuf, Option<&str>)],
) -> Result<Value, String> {
    let raw_str = config_path.to_string_lossy();
    if raw_str.trim().is_empty() {
        return Err("Silinecek profil yolu boş olamaz.".to_string());
    }
    if raw_str.chars().any(|c| c == '\0' || c == '\n' || c == '\r') {
        return Err("Profil yolu geçersiz kontrol karakteri içeriyor.".to_string());
    }
    if config_path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
        != Some("json")
    {
        return Err("Yalnızca .json uzantılı Strata profil dosyaları silinebilir.".to_string());
    }
    if !config_path.exists() {
        return Err(format!("Profil dosyası bulunamadı: {}", config_path.display()));
    }
    if !config_path.is_file() {
        return Err("Hedef bir dosya değil; klasör silinemez.".to_string());
    }
    let canon_target = fs::canonicalize(config_path)
        .map_err(|e| format!("Profil yolu doğrulanamadı: {e}"))?;

    let mut allowed = false;
    for (root, prefix_opt) in allowed_roots {
        let Ok(canon_root) = fs::canonicalize(root) else {
            continue;
        };
        if canon_target.parent() == Some(canon_root.as_path()) {
            let file_name = canon_target
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("");
            let prefix_ok = prefix_opt
                .map(|pref| file_name.starts_with(pref))
                .unwrap_or(true);
            if prefix_ok {
                allowed = true;
                break;
            }
        }
    }
    if !allowed {
        return Err(
            "Güvenlik reddi: Yalnızca Strata profil dizinlerindeki profil dosyaları silinebilir."
                .to_string(),
        );
    }

    let config_id = canon_target
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_string();
    fs::remove_file(&canon_target)
        .map_err(|e| format!("Profil dosyası silinemedi: {e}"))?;

    Ok(json!({
        "ok": true,
        "config_id": config_id,
        "deleted_path": canon_target.to_string_lossy(),
    }))
}

/// Aktif Strata motoru bu profilde çalışmıyorsa profil JSON dosyasını güvenle siler.
pub fn delete_strata_profile(state: &AppState, config_path: &Path) -> Result<Value, String> {
    let _lifecycle_guard = STRATA_LIFECYCLE_LOCK
        .get_or_init(|| Mutex::new(()))
        .locked();
    if crate::strata_update::holds_engine() {
        return Err("Strata güncelleme veya geri alma işlemi sürerken profil silinemez.".to_string());
    }
    // Yüklenirken port henüz kapalıdır, profil yine de kullanımdadır.
    if port_open(state.paths.strata_port) || is_strata_managed_by_minus(state) {
        let active_is_target = ACTIVE_STRATA_CONFIG
            .get()
            .and_then(|m| m.lock().ok())
            .and_then(|g| g.clone())
            .map(|p| match (fs::canonicalize(&p), fs::canonicalize(config_path)) {
                (Ok(a), Ok(b)) => a == b,
                _ => p == config_path,
            })
            .unwrap_or(false);
        if active_is_target {
            return Err(
                "Bu profil şu anda Strata motorunda çalışıyor. Silmeden önce motoru durdurun."
                    .to_string(),
            );
        }
    }
    let target_canon = fs::canonicalize(config_path).ok();
    let res = delete_strata_profile_in_dirs(config_path, &allowed_strata_profile_roots())?;
    if let Some(lock) = ACTIVE_STRATA_CONFIG.get()
        && let Ok(mut g) = lock.lock()
        && let Some(ref active_p) = *g
    {
        let same = match (fs::canonicalize(active_p).ok(), target_canon.as_ref()) {
            (Some(a), Some(b)) => &a == b,
            _ => active_p == config_path,
        };
        if same {
            *g = None;
        }
    }
    crate::invalidate_strata_api_key_cache();
    Ok(res)
}

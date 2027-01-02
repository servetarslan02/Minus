//! Etkin Strata profili: port, anahtar ve durum bilgisi.

use super::*;

pub(super) static ACTIVE_STRATA_CONFIG: OnceLock<Mutex<Option<PathBuf>>> = OnceLock::new();

pub(crate) fn set_active_strata_config(p: Option<PathBuf>) {
    let lock = ACTIVE_STRATA_CONFIG.get_or_init(|| Mutex::new(None));
    if let Ok(mut g) = lock.lock() {
        *g = p;
    }
    crate::invalidate_strata_api_key_cache();
}

pub(crate) fn active_strata_profile() -> Option<PathBuf> {
    ACTIVE_STRATA_CONFIG.get().and_then(|m| m.lock().ok()?.clone())
}

pub fn get_active_strata_port() -> Option<u16> {
    let p = ACTIVE_STRATA_CONFIG
        .get()
        .and_then(|m| m.lock().ok())
        .and_then(|g| g.clone())?;
    let raw = fs::read_to_string(p).ok()?;
    let v: Value = serde_json::from_str(strip_utf8_bom(&raw)).ok()?;
    v.get("port")
        .and_then(|x| x.as_u64())
        .and_then(|x| u16::try_from(x).ok())
}

/// Verilen profil dosyasının şu anda Minus tarafından çalıştırılan aktif Strata profiliyle aynı olup olmadığını döner.
pub fn is_active_strata_config(config_path: &Path) -> bool {
    let Some(active_p) = ACTIVE_STRATA_CONFIG
        .get()
        .and_then(|m| m.lock().ok())
        .and_then(|g| g.clone())
    else {
        return false;
    };
    match (fs::canonicalize(&active_p), fs::canonicalize(config_path)) {
        (Ok(a), Ok(b)) => a == b,
        _ => active_p == config_path,
    }
}

/// Şu anda çalışan veya başlatılmakta olan Strata profilinin bilgilerini döner.
/// Strata ne çalışıyor ne de başlatılıyorsa `None` döner.
pub fn get_active_strata_info(state: &AppState) -> Option<Value> {
    let strata_up = port_open(state.paths.strata_port);
    let strata_starting = is_strata_managed_by_minus(state) && !strata_up;
    if !strata_up && !strata_starting {
        return None;
    }

    // 1. Minus tarafından başlatılan aktif config yolu
    // Özet etkin profili yeniden sorar; kilit elde tutulurken çıkarılamaz.
    if let Some(p) = active_strata_profile()
        && let Some(summary) = parse_strata_native_config_summary(&p) {
            let model_name = summary["model_name"].as_str().unwrap_or("").to_string();
            let shape_title = summary["shape_title"].as_str().unwrap_or(&model_name).to_string();
            return Some(json!({
                "config_path": p.to_string_lossy(),
                "model_id": model_name,
                "shape_title": shape_title,
                "running": strata_up,
                "starting": strata_starting,
            }));
        }

    // 2. Fallback: logs/strata-ready.json içindeki model_id
    let ready_file = state.paths.logs_dir.join("strata-ready.json");
    if let Ok(raw) = fs::read_to_string(&ready_file)
        && let Ok(v) = serde_json::from_str::<Value>(&raw)
            && let Some(model_id) = v
                .get("model_id")
                .and_then(|x| x.as_str())
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
            {
                let matched_cfg = list_strata_native_configs().into_iter().find(|c| {
                    c.get("model_name")
                        .and_then(|x| x.as_str())
                        .map(|mn| mn.eq_ignore_ascii_case(model_id))
                        .unwrap_or(false)
                });
                let cfg_path = matched_cfg
                    .as_ref()
                    .and_then(|c| c.get("config_path").and_then(|x| x.as_str()))
                    .unwrap_or("")
                    .to_string();
                let shape_title = matched_cfg
                    .as_ref()
                    .and_then(|c| c.get("shape_title").and_then(|x| x.as_str()))
                    .unwrap_or(model_id)
                    .to_string();
                return Some(json!({
                    "config_path": cfg_path,
                    "model_id": model_id,
                    "shape_title": shape_title,
                    "running": strata_up,
                    "starting": strata_starting,
                }));
            }

    None
}

pub(super) fn read_api_key_from_file(path: &Path) -> Option<String> {
    let raw = fs::read_to_string(path).ok()?;
    let v: Value = serde_json::from_str(strip_utf8_bom(&raw)).ok()?;
    v.get("api_key")
        .and_then(|x| x.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// Aktif Strata (:18500) yapılandırmasının api_key değerini güvenli biçimde döner.
pub fn get_active_strata_api_key() -> Option<String> {
    if let Some(k) = active_strata_profile().and_then(|p| read_api_key_from_file(&p)) {
        return Some(k);
    }
    let configs = list_strata_native_configs();
    if let Some(c18500) = configs.iter().find(|c| c.get("port").and_then(|v| v.as_u64()) == Some(18500))
        && let Some(p) = c18500.get("config_path").and_then(|v| v.as_str())
            && let Some(k) = read_api_key_from_file(Path::new(p)) {
                return Some(k);
            }
    for c in configs {
        if let Some(p) = c.get("config_path").and_then(|v| v.as_str())
            && let Some(k) = read_api_key_from_file(Path::new(p)) {
                return Some(k);
            }
    }
    None
}

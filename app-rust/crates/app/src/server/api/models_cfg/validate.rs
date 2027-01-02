//! Model yolu ve sayı ayarlarını denetler.

use super::*;

pub(super) fn validate_model_path_with_roots(
    raw: &str,
    allowed_roots: &[PathBuf],
    allow_dir: bool,
) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    let canon = fs::canonicalize(trimmed)
        .map_err(|e| format!("Model/mmproj yolu doğrulanamadı ({trimmed}): {e}"))?;
    if crate::server::tools_fs::is_protected_windows_path(&canon) {
        return Err("Korumalı sistem dizini model yolu olarak kullanılamaz.".to_string());
    }
    if canon.is_dir() {
        if !allow_dir {
            return Err("mmproj yolu bir dosya olmalıdır.".to_string());
        }
    } else if canon.is_file() {
        let ext = Path::new(trimmed)
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        if !matches!(ext.as_str(), "gguf" | "strata" | "safetensors" | "bin") {
            return Err(format!("İzin verilmeyen model dosya uzantısı: .{ext}"));
        }
    } else {
        return Err("Model/mmproj yolu geçerli bir dosya veya model klasörü olmalıdır.".to_string());
    }
    if !allowed_roots.is_empty() && !allowed_roots.iter().any(|r| canon.starts_with(r)) {
        return Err("Model/mmproj yolu izin verilen kök dizinlerin dışında.".to_string());
    }
    // Hugging Face bağlantısının hedefinde uzantı yoktur ve parçalı model adından tanınır; bağlantının kendi adı verilir.
    let linked = canon.is_file() && canon.extension().is_none();
    let named = linked.then(|| Path::new(trimmed)).and_then(|p| Some(fs::canonicalize(p.parent()?).ok()?.join(p.file_name()?)));
    Ok(named.unwrap_or(canon).to_string_lossy().to_string())
}

pub(super) fn collect_allowed_model_roots(state: &AppState) -> Vec<PathBuf> {
    let mut allowed_roots: Vec<PathBuf> = Vec::new();
    let mut push_canon = |p: &std::path::Path| {
        if let Ok(c) = fs::canonicalize(p)
            && !allowed_roots.iter().any(|r| r == &c)
        {
            allowed_roots.push(c);
        }
    };
    push_canon(&state.paths.root);
    push_canon(&state.paths.data_dir);
    push_canon(&find_hf_hub_dir());
    if let Ok(home) = minus_core::home_var() {
        let h = PathBuf::from(&home);
        push_canon(&h.join(".strata"));
        push_canon(&h.join(".cache").join("huggingface"));
        push_canon(&h.join("AppData").join("Local").join("Programs").join("Strata"));
    }
    // Kullanıcı tarafından kaydedilmiş Strata profillerinin model klasörlerini ve modeller.ini köklerini ekle
    for cfg in list_strata_native_configs() {
        for mp in ["native_path", "pack_path"].into_iter().filter_map(|key| cfg[key].as_str()).filter(|path| !path.is_empty()) {
            let p = PathBuf::from(mp);
            if p.is_dir() {
                push_canon(&p);
            } else if let Some(parent) = p.parent() {
                push_canon(parent);
            }
        }
    }
    if let Ok(ini_raw) = fs::read_to_string(&state.paths.modeller_ini) {
        for sec in parse_ini_sections(&ini_raw).values() {
            for key in ["model", "mmproj"] {
                if let Some(val) = sec.get(key) {
                    let p = PathBuf::from(val.trim());
                    if p.is_dir() {
                        push_canon(&p);
                    } else if let Some(parent) = p.parent() {
                        push_canon(parent);
                    }
                }
            }
        }
    }
    allowed_roots
}

pub(super) fn validate_model_file_path(raw: &str, state: &AppState, allow_dir: bool) -> Result<String, String> {
    let allowed_roots = collect_allowed_model_roots(state);
    validate_model_path_with_roots(raw, &allowed_roots, allow_dir)
}

pub(super) fn validate_numeric_model_param(key: &str, val: &str) -> Result<(), String> {
    let v = val.trim();
    if v.is_empty() {
        return Ok(());
    }
    match key {
        "ctx-size" => {
            if v.eq_ignore_ascii_case("auto") || v == "0" {
                return Ok(());
            }
            let n: u64 = v.parse().map_err(|_| format!("{key} tam sayı olmalıdır."))?;
            if !(128..=2_097_152).contains(&n) {
                return Err(format!("{key} 128..=2097152 aralığında olmalıdır."));
            }
        }
        "max_tokens" => {
            if v.eq_ignore_ascii_case("auto") || v == "0" {
                return Ok(());
            }
            let n: u64 = v.parse().map_err(|_| format!("{key} tam sayı olmalıdır."))?;
            if !(1..=1_048_576).contains(&n) {
                return Err(format!("{key} 1..=1048576 aralığında olmalıdır."));
            }
        }
        "n-gpu-layers" => {
            if v.eq_ignore_ascii_case("auto") || v.eq_ignore_ascii_case("all") {
                return Ok(());
            }
            let n: i64 = v.parse().map_err(|_| format!("{key} tam sayı, 'auto' veya 'all' olmalıdır."))?;
            if !(-1..=1000).contains(&n) {
                return Err(format!("{key} -1..=1000 aralığında olmalıdır."));
            }
        }
        "batch-size" | "ubatch-size" => {
            if v.eq_ignore_ascii_case("auto") {
                return Ok(());
            }
            let n: u64 = v.parse().map_err(|_| format!("{key} tam sayı olmalıdır."))?;
            if !(1..=65_536).contains(&n) {
                return Err(format!("{key} 1..=65536 aralığında olmalıdır."));
            }
        }
        "parallel" => {
            if v.eq_ignore_ascii_case("auto") {
                return Ok(());
            }
            let n: u64 = v.parse().map_err(|_| format!("{key} tam sayı olmalıdır."))?;
            if !(1..=64).contains(&n) {
                return Err(format!("{key} 1..=64 aralığında olmalıdır."));
            }
        }
        "temp" => {
            let n: f64 = v.parse().map_err(|_| format!("{key} sayı olmalıdır."))?;
            if !n.is_finite() || !(0.0..=5.0).contains(&n) {
                return Err(format!("{key} 0.0..=5.0 aralığında sonlu bir sayı olmalıdır."));
            }
        }
        "top-p" => {
            let n: f64 = v.parse().map_err(|_| format!("{key} sayı olmalıdır."))?;
            if !n.is_finite() || !(0.0..=1.0).contains(&n) {
                return Err(format!("{key} 0.0..=1.0 aralığında sonlu bir sayı olmalıdır."));
            }
        }
        "top-k" => {
            let n: u64 = v.parse().map_err(|_| format!("{key} tam sayı olmalıdır."))?;
            if n > 10_000 {
                return Err(format!("{key} 0..=10000 aralığında olmalıdır."));
            }
        }
        _ => {}
    }
    Ok(())
}

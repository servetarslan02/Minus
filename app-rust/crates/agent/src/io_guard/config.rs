//! Disk koruması ayarları ve dosyası.

use super::*;

pub const IO_GUARD_MIN_MB_S: u32 = 25;

pub const IO_GUARD_MAX_MB_S: u32 = 1200;

pub const IO_GUARD_DEFAULT_MB_S: u32 = 800;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct IoGuardConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_max_mb_s")]
    pub max_mb_s: u32,
}

pub(super) fn default_max_mb_s() -> u32 {
    IO_GUARD_DEFAULT_MB_S
}

impl Default for IoGuardConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            max_mb_s: IO_GUARD_DEFAULT_MB_S,
        }
    }
}

impl IoGuardConfig {
    pub fn normalized(mut self) -> Self {
        self.max_mb_s = self.max_mb_s.clamp(IO_GUARD_MIN_MB_S, IO_GUARD_MAX_MB_S);
        self
    }
}

pub fn load_io_guard_config(path: &Path) -> IoGuardConfig {
    match fs::read_to_string(path) {
        Ok(raw) if !raw.trim().is_empty() => match serde_json::from_str::<IoGuardConfig>(&raw) {
            Ok(cfg) => cfg.normalized(),
            Err(e) => {
                eprintln!("[minus-io-guard] io_guard.json bozuk ({e}); varsayılan ayarlar kullanılıyor.");
                IoGuardConfig::default()
            }
        },
        _ => IoGuardConfig::default(),
    }
}

pub fn save_io_guard_config(path: &Path, cfg: &IoGuardConfig) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let normalized = cfg.clone().normalized();
    let payload = serde_json::to_string_pretty(&normalized)
        .map_err(|e| format!("io_guard JSON hatası: {e}"))?;
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = path.with_file_name(format!(".io_guard.{}.{seq}.tmp", std::process::id()));
    fs::write(&tmp, &payload).map_err(|e| format!("io_guard geçici dosyaya yazılamadı: {e}"))?;
    if fs::rename(&tmp, path).is_err() {
        let res = fs::write(path, &payload);
        let _ = fs::remove_file(&tmp);
        res.map_err(|e| format!("io_guard yazılamadı: {e}"))?;
    }
    Ok(())
}

pub(super) fn clamp_io_guard_max_mb_s(v: &Value) -> Option<u32> {
    v.as_u64()
        .or_else(|| v.as_f64().filter(|f| f.is_finite() && *f >= 0.0).map(|f| f.round() as u64))
        .or_else(|| v.as_str().and_then(|s| s.trim().parse::<u64>().ok()))
        .map(|mb| mb.clamp(IO_GUARD_MIN_MB_S as u64, IO_GUARD_MAX_MB_S as u64) as u32)
}

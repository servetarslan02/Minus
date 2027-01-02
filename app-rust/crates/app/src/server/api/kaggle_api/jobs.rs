//! Bekleyen iş kayıtlarını okur, yazar, kilitler ve eskiyenleri siler.

use super::*;

pub(super) struct KaggleKindGuard {
    pub(super) key: String,
}

pub(super) fn kaggle_inflight_kinds() -> &'static Mutex<std::collections::HashSet<String>> {
    static INFLIGHT: std::sync::OnceLock<Mutex<std::collections::HashSet<String>>> =
        std::sync::OnceLock::new();
    INFLIGHT.get_or_init(|| Mutex::new(std::collections::HashSet::new()))
}

impl KaggleKindGuard {
    pub(super) fn try_acquire(key: &str) -> Option<Self> {
        let norm = key.replace('/', "\\").to_ascii_lowercase();
        let mut set = kaggle_inflight_kinds()
            .locked();
        if set.insert(norm.clone()) {
            Some(Self { key: norm })
        } else {
            None
        }
    }

    pub(super) fn try_acquire_path(path: &Path) -> Option<Self> {
        Self::try_acquire(&path.to_string_lossy())
    }
}

impl Drop for KaggleKindGuard {
    fn drop(&mut self) {
        let mut set = kaggle_inflight_kinds()
            .locked();
        set.remove(&self.key);
    }
}

/// `uret.py` kilidi TEMP'e koyar. Testler bilgisayarda o an süren gerçek bir üretimden etkilenmesin diye ayrı klasöre bakar.
pub(super) fn generator_lock_dir() -> std::path::PathBuf {
    if cfg!(test) {
        let dir = std::env::temp_dir().join(format!("minus-test-kilit-{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        dir
    } else {
        std::env::temp_dir()
    }
}

/// `uret.py` aynı türün işi sürerken `minus-kaggle-<tür>.kilit` dosyasını kilitli tutar.
pub(super) fn generator_is_running(kind: &str) -> bool {
    let path = generator_lock_dir().join(format!("minus-kaggle-{kind}.kilit"));
    let Ok(file) = fs::OpenOptions::new().read(true).write(true).open(path) else { return false };
    matches!(file.try_lock(), Err(fs::TryLockError::WouldBlock))
}

pub(super) const FAILED_KEPT_SECS: f64 = 7.0 * 24.0 * 3600.0;

pub(super) const UNFINISHED_KEPT_SECS: f64 = 30.0 * 24.0 * 3600.0;

/// Video ve ses modeli çıktıları yavaş bağlantıda dakikalarca iner.
pub(super) const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(1800);

pub(super) fn now_unix_secs() -> f64 {
    minus_core::since_epoch(std::time::SystemTime::now()).as_secs_f64()
}

pub(super) fn is_finished_status(status: &str) -> bool {
    matches!(status, "COMPLETE" | "ERROR" | "CANCELLED")
}

/// Bitmiş ama indirilmemiş üretim kendiliğinden silinmez; yalnızca başarısız ya da unutulmuş kayıtlar eskir.
pub(super) fn should_auto_prune_kaggle_job(zaman: f64, now_secs: f64, status: &str) -> bool {
    if zaman <= 0.0 || now_secs <= zaman {
        return false;
    }
    let kept = match status {
        "COMPLETE" => return false,
        "ERROR" | "CANCELLED" => FAILED_KEPT_SECS,
        _ => UNFINISHED_KEPT_SECS,
    };
    now_secs - zaman > kept
}

pub(super) fn persist_job_status(path: &Path, v: &mut Value, status: &str, status_raw: &str) {
    if status.is_empty() || status == "UNKNOWN" {
        return;
    }
    // Kaggle'a sorulurken (25 sn sürebilir) iş indirilip silinmiş ya da değişmiş olabilir: güncel kayda yazılır.
    let Some(current) = read_job(path) else { return };
    if current.get("kimlik") != v.get("kimlik") || current.get("zaman") != v.get("zaman") {
        return;
    }
    *v = current;
    if let Some(obj) = v.as_object_mut() {
        obj.insert("last_status".to_string(), json!(status));
        if !status_raw.is_empty() {
            obj.insert("last_status_raw".to_string(), json!(status_raw));
        }
        obj.insert("last_checked_at".to_string(), json!(now_unix_secs()));
        save_job(path, v);
    }
}

pub(super) fn read_job(path: &Path) -> Option<Value> {
    fs::read_to_string(path).ok().and_then(|raw| serde_json::from_str(&raw).ok())
}

pub(super) fn save_job(path: &Path, job: &Value) -> bool {
    write_atomic(path, job.to_string().as_bytes())
        .inspect_err(|e| eprintln!("[kaggle] {} yazılamadı: {e}", path.display()))
        .is_ok()
}

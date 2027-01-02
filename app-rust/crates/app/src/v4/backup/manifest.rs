//! Yedek türleri, ayarları ve dizin kaydı.

use minus_core::Locked as _;
use super::*;

pub(super) const PREFIX: &str = "tam-yedek-";

pub(super) const OPENED: &str = ".geri-";

pub(super) const MANIFEST: &str = "manifest.json";

pub(super) const MASK: &str = "[REDACTED]";

pub(super) const AUTO_EVERY_MS: i64 = 20 * 3_600_000;

pub(super) const WORKERS: usize = 4;

pub(super) const CHATS: &str = "sohbet/web-session.db";

pub(super) const MEMORY: &str = "memory/minus-memory.db";

/// `auth.json` yalnızca parola özeti ve erişim anahtarı taşır; `tool-onbellek.db` bir saatte eskiyen önbellektir.
pub(super) const NEVER: &[&str] = &["auth.json", "tool-onbellek.db"];

pub(super) const KINDS: &[&str] = &["db", "ini", "json", "md", "toml", "txt", "yaml", "yml"];

pub(super) static BUSY: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());

#[derive(Serialize, Deserialize)]
pub(super) struct Entry {
    /// `data` klasörüne göre yolu, `/` ile.
    pub(super) path: String,
    /// Açılmış boyut.
    pub(super) bytes: u64,
}

#[derive(Serialize, Deserialize, Default)]
pub(super) struct Manifest {
    pub(super) created_ms: i64,
    pub(super) complete: bool,
    pub(super) files: Vec<Entry>,
    pub(super) skipped: Vec<String>,
    pub(super) errors: Vec<String>,
}

/// Denetlenmiş yedek dosyası ve yerine konacağı canlı dosya.
pub(super) struct Opened {
    pub(super) name: String,
    pub(super) opened: PathBuf,
    pub(super) target: PathBuf,
}

/// Bir veri klasöründe aynı anda tek yedekleme ya da geri yükleme çalışır.
pub(super) struct Turn(PathBuf);

impl Turn {
    pub(super) fn take(paths: &AppPaths) -> Result<Self, String> {
        let free = BUSY.locked().insert(paths.data_dir.clone());
        if free { Ok(Self(paths.data_dir.clone())) } else { Err("Başka bir yedekleme ya da geri yükleme sürüyor; bitince yeniden deneyin.".into()) }
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        BUSY.locked().remove(&self.0);
    }
}

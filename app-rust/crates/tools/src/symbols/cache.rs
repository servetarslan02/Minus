//! Dosya sembollerini değişene kadar saklar.

use minus_core::Locked as _;
use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Stamp {
    pub(super) modified: Option<SystemTime>,
    pub(super) size: u64,
}

/// Sembolik bağ, klasör ve çok büyük dosya okunmaz.
pub(super) fn stamp_of(path: &Path) -> Result<Stamp, String> {
    let meta = fs::symlink_metadata(path).map_err(|e| format!("cannot open {}: {e}", path.display()))?;
    if !meta.is_file() {
        return Err(format!("{} is not a regular file", path.display()));
    }
    if meta.len() > MAX_FILE_BYTES {
        return Err(format!("{} is larger than 2 MB", path.display()));
    }
    Ok(Stamp { modified: meta.modified().ok(), size: meta.len() })
}

/// UTF-8 olmayan (eski Windows kodlamalı) dosya da okunur; bozuk harfler ad aramasını engellemez.
pub(super) fn read_source(path: &Path) -> Result<String, String> {
    let bytes = fs::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    Ok(String::from_utf8(bytes).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned()))
}

pub(super) struct Cached {
    pub(super) stamp: Stamp,
    pub(super) used: u64,
    pub(super) symbols: Arc<[Symbol]>,
}

#[derive(Default)]
pub(super) struct Cache {
    pub(super) files: HashMap<PathBuf, Cached>,
    pub(super) symbols: usize,
}

pub(super) static CACHE: LazyLock<Mutex<Cache>> = LazyLock::new(Mutex::default);

pub(super) static CLOCK: AtomicU64 = AtomicU64::new(0);

pub(super) fn cache() -> MutexGuard<'static, Cache> {
    CACHE.locked()
}

impl Cache {
    pub(super) fn get(&mut self, path: &Path, stamp: Stamp, now: u64) -> Option<Arc<[Symbol]>> {
        let hit = self.files.get_mut(path).filter(|c| c.stamp == stamp)?;
        hit.used = now;
        Some(hit.symbols.clone())
    }

    /// Yer yoksa bu aramadan önce en son kullanılanlar çıkar. Aynı aramanın dosyaları birbirini çıkarmaz:
    /// sınırdan büyük projede sığan kısım yine hızlı kalır.
    pub(super) fn put(&mut self, path: PathBuf, stamp: Stamp, symbols: Arc<[Symbol]>, now: u64, limit: usize) {
        if let Some(old) = self.files.remove(&path) {
            self.symbols -= old.symbols.len();
        }
        if self.symbols + symbols.len() > limit {
            let mut old: Vec<(u64, PathBuf)> = self.files.iter().filter(|(_, c)| c.used < now).map(|(p, c)| (c.used, p.clone())).collect();
            old.sort_unstable();
            for (_, p) in old {
                if self.symbols + symbols.len() <= limit * 3 / 4 {
                    break;
                }
                self.symbols -= self.files.remove(&p).map_or(0, |c| c.symbols.len());
            }
        }
        if self.symbols + symbols.len() <= limit {
            self.symbols += symbols.len();
            self.files.insert(path, Cached { stamp, used: now, symbols });
        }
    }
}

pub(super) fn cached_symbols(path: &Path, lang: Lang, now: u64) -> Result<Arc<[Symbol]>, String> {
    let stamp = stamp_of(path)?;
    if let Some(hit) = cache().get(path, stamp, now) {
        return Ok(hit);
    }
    let symbols: Arc<[Symbol]> = symbols_in(path, lang, &read_source(path)?)?.into();
    cache().put(path.into(), stamp, symbols.clone(), now, MAX_CACHED_SYMBOLS);
    Ok(symbols)
}

pub(super) fn tick() -> u64 {
    CLOCK.fetch_add(1, Ordering::Relaxed) + 1
}

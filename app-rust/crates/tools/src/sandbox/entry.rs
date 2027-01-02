//! Geri alma kaydının kendisi ve sınırları.

use super::*;

#[derive(Clone)]
pub(super) struct SnapshotEntry {
    pub(super) version_id: u64,
    pub(super) ts_ms: i64,
    /// Boşsa dosya düzenlemeden önce yoktu; geri almak onu kaldırır.
    pub(super) compressed: Vec<u8>,
    /// Düzenlemeyi yapan sohbet turu; boşsa düzenleme tek başınadır.
    pub(super) turn: String,
    /// Düzenlemeden sonra diskte kalan içeriğin özeti. Uymuyorsa dosyayı araç dışında biri değiştirmiştir.
    pub(super) written: Option<u64>,
    /// Araç değil, bir komut değiştirdi.
    pub(super) by_command: bool,
}

/// FNV-1a: kayıt diskte kaldığı için özet, Rust sürümüyle değişmeyen bir yöntemle alınır.
pub fn content_fingerprint(content: &[u8]) -> u64 {
    content.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3))
}

/// Son düzenlemeyi yapan turun ilk kaydı: dosyanın o turdan önceki hâli.
pub(super) fn turn_start(entries: &[SnapshotEntry]) -> Option<usize> {
    let last = entries.last()?;
    let same = |e: &&SnapshotEntry| !last.turn.is_empty() && e.turn == last.turn;
    Some(entries.len() - entries.iter().rev().take_while(same).count().max(1))
}

pub(super) type SnapshotHistoryMap = HashMap<PathBuf, Vec<SnapshotEntry>>;

pub const FILE_HISTORY_MAX_BYTES: u64 = 2 * 1024 * 1024;

pub(super) const FILE_HISTORY_MAX_VERSIONS: usize = 10;

/// Tek komutun değiştirebileceği dosya sayısından (`shell_watch`) büyük olmalı: kalabalık komut eski kayıtları düşürmesin.
pub(super) const FILE_HISTORY_MAX_FILES: usize = 4_096;

pub(super) const FILE_HISTORY_MAX_AGE_MS: i64 = 30 * 86_400_000;

pub(super) const FILE_HISTORY_MAX_TOTAL_BYTES: usize = 64 * 1024 * 1024;

/// Komutların değiştirdiği dosyaların payı: art arda çalışan biçimleyici, düzenlemelerin kayıtlarını düşürmesin.
pub(super) const FILE_HISTORY_MAX_COMMAND_BYTES: usize = 32 * 1024 * 1024;

pub(super) fn next_history_version_id() -> u64 {
    use std::sync::atomic::AtomicU64;
    // Açılış zamanından başlar: kayıtlı sohbetteki eski numara, yeniden açılan Minus'ta başka bir kaydı göstermez.
    static NEXT_VERSION_ID: std::sync::OnceLock<AtomicU64> = std::sync::OnceLock::new();
    NEXT_VERSION_ID.get_or_init(|| AtomicU64::new(now_ms().max(0) as u64 * 1000)).fetch_add(1, Ordering::Relaxed)
}

/// Yol, önceki içerik, şimdiki içeriğin özeti (`None`: dosya silinmiş).
pub type OutsideEdit = (PathBuf, std::sync::Arc<[u8]>, Option<u64>);

pub(super) fn total_snapshot_bytes(map: &SnapshotHistoryMap, by_command: bool) -> usize {
    map.values().flatten().filter(|e| !by_command || e.by_command).map(|e| e.compressed.len()).sum()
}

/// En eski kaydı siler; `by_command` ise yalnız komut kayıtları arasından.
pub(super) fn evict_oldest_snapshot(map: &mut SnapshotHistoryMap, by_command: bool) -> bool {
    let oldest = map
        .iter()
        .flat_map(|(path, entries)| entries.iter().map(move |e| (path, e)))
        .filter(|(_, e)| !by_command || e.by_command)
        .min_by_key(|(_, e)| e.version_id)
        .map(|(path, e)| (path.clone(), e.version_id));
    let Some((path, version)) = oldest else {
        return false;
    };
    if let Some(entries) = map.get_mut(&path) {
        entries.retain(|e| e.version_id != version);
        if entries.is_empty() {
            map.remove(&path);
        }
    }
    true
}

pub(super) fn insert_entry(map: &mut SnapshotHistoryMap, key: PathBuf, entry: SnapshotEntry) {
    while !map.contains_key(&key) && map.len() >= FILE_HISTORY_MAX_FILES {
        // Önce yalnız komutların dokunduğu dosyalar düşer.
        let oldest = map.iter().min_by_key(|(_, v)| (!v.iter().all(|e| e.by_command), v.last().map_or(0, |e| e.version_id))).map(|(k, _)| k.clone());
        let Some(oldest) = oldest else { break };
        map.remove(&oldest);
    }
    for (by_command, limit) in [(true, FILE_HISTORY_MAX_COMMAND_BYTES), (false, FILE_HISTORY_MAX_TOTAL_BYTES)] {
        if by_command && !entry.by_command {
            continue;
        }
        while total_snapshot_bytes(map, by_command) + entry.compressed.len() > limit && evict_oldest_snapshot(map, by_command) {}
    }
    let entries = map.entry(key).or_default();
    if entries.len() >= FILE_HISTORY_MAX_VERSIONS {
        // Önce turların ara kayıtları düşer; her turun ilk hâli kalır.
        let middle = (1..entries.len()).find(|&i| !entries[i].turn.is_empty() && entries[i].turn == entries[i - 1].turn);
        entries.remove(middle.unwrap_or(0));
    }
    entries.push(entry);
}

/// Dosya, Minus'un bıraktığı hâlde mi? Yoksa ezilecek bir şey de yoktur; var olup bilinmeyen ya da
/// okunamayan dosyaya dokunulmaz.
pub(super) fn unchanged_since(path: &Path, written: Option<u64>) -> Result<(), String> {
    match (fs::read(path), written) {
        (Ok(now), Some(written)) if content_fingerprint(&now) == written => Ok(()),
        (Ok(_), Some(_)) => Err("Dosya bu düzenlemeden sonra başka bir yerden değiştirilmiş; yeni değişiklikler silinmesin diye geri alınmadı.".into()),
        (Ok(_), None) => Err("Bu adda sonradan yazılmış bir dosya var ya da dosyanın değişip değişmediği bilinmiyor; üzerine yazılmasın diye geri alınmadı.".into()),
        (Err(e), _) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        (Err(e), _) => Err(format!("Dosyanın şimdiki hâli okunamadı, geri alınmadı: {e}")),
    }
}

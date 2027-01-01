//! Windows OS Sandbox (`Low/Medium/High`), `file_history` (undo/diff),
//! Git entegrasyonu ve Computer Use politika katmanı (adım bütçesi + acil durdurma).

use minus_core::now_ms;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, AtomicU32, Ordering},
        Mutex,
    },
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SandboxMode {
    Low,
    Medium,
    High,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SandboxPolicy {
    pub mode: SandboxMode,
    pub allowed_write_root: Option<PathBuf>,
    pub allow_egress: bool,
    pub timeout_secs: u64,
    pub max_memory_mb: usize,
}

impl Default for SandboxPolicy {
    fn default() -> Self {
        Self {
            mode: SandboxMode::Medium,
            allowed_write_root: None,
            allow_egress: true,
            timeout_secs: 60,
            max_memory_mb: 2048,
        }
    }
}

fn resolve_normalized_path(path: &Path) -> PathBuf {
    use std::path::Component;
    // Bileşenleri kökten itibaren adım adım birleştir; mevcut her ara klasörü
    // `..` çözümlemesinden ÖNCE canonicalize ederek symlink/junction + `..` kaçışını engelle.
    let mut cur = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::Prefix(p) => cur.push(p.as_os_str()),
            Component::RootDir => cur.push(comp.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                if cur.exists()
                    && let Ok(canon) = fs::canonicalize(&cur)
                {
                    cur = canon;
                }
                if !cur.pop() {
                    cur.push(comp.as_os_str());
                }
            }
            Component::Normal(s) => {
                cur.push(s);
                if cur.exists()
                    && let Ok(canon) = fs::canonicalize(&cur)
                {
                    cur = canon;
                }
            }
        }
    }
    cur
}

fn normalize_for_prefix_compare(p: &Path) -> String {
    let mut s = p.to_string_lossy().replace('/', "\\");
    if let Some(rest) = s.strip_prefix("\\\\?\\UNC\\") {
        s = format!("\\\\{rest}");
    } else if let Some(rest) = s.strip_prefix("\\\\?\\") {
        s = rest.to_string();
    }
    #[cfg(windows)]
    {
        s = s.to_ascii_lowercase();
    }
    while s.len() > 3 && s.ends_with('\\') {
        s.pop();
    }
    if s.len() > 1 && s.ends_with('\\') && !s.ends_with(":\\") {
        s.pop();
    }
    s
}

fn is_windows_unc_or_device_ns(raw: &str) -> bool {
    let s = raw.replace('/', "\\");
    if let Some(after) = s.strip_prefix("\\\\?\\") {
        // `\\?\C:\...` canonicalize çıktısı normaldir; yalnız `UNC\` ve `GLOBALROOT\` vb. cihaz adları engellenir
        let up = after.to_ascii_uppercase();
        if up.starts_with("UNC\\") {
            return true;
        }
        let b = after.as_bytes();
        let is_drive = b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':';
        return !is_drive;
    }
    s.starts_with("\\\\")
}

fn has_windows_reserved_or_trailing_bad_component(path: &Path) -> bool {
    const RESERVED: &[&str] = &[
        "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7",
        "COM8", "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
    ];
    for comp in path.components() {
        if let std::path::Component::Normal(os) = comp {
            let s = os.to_string_lossy();
            if s.is_empty() {
                continue;
            }
            if s.ends_with('.') || s.ends_with(' ') {
                return true;
            }
            let stem = s.split('.').next().unwrap_or(&s).to_ascii_uppercase();
            if RESERVED.contains(&stem.as_str()) {
                return true;
            }
        }
    }
    false
}

fn is_protected_system_path(norm_lower: &str) -> bool {
    let p = norm_lower.replace('/', "\\");
    let win_roots = [
        "\\windows",
        "\\program files",
        "\\program files (x86)",
        "\\programdata",
        "\\system32",
    ];
    for wr in win_roots {
        if let Some(pos) = p.find(wr) {
            let after = p.as_bytes().get(pos + wr.len()).copied();
            if matches!(after, None | Some(b'\\')) {
                let before_ok = pos == 0
                    || p.as_bytes().get(pos - 1) == Some(&b':')
                    || p.as_bytes().get(pos - 1) == Some(&b'\\');
                if before_ok {
                    return true;
                }
            }
        }
    }
    let posix_p = norm_lower.replace('\\', "/");
    for pr in ["/etc", "/usr", "/bin", "/sbin", "/boot", "/proc", "/sys"] {
        if posix_p == pr || posix_p.starts_with(&format!("{pr}/")) {
            return true;
        }
    }
    false
}

/// Yazma yolunu sandbox politikasına göre doğrular.
/// `Medium` ve `High` modlarda NUL, ADS (`:`), UNC/DeviceNS, rezerve Windows adları,
/// sondaki nokta/boşluk, kırık symlink ve korunan sistem dizinleri her zaman reddedilir.
/// `High` mod ek olarak yolu `allowed_write_root` dizini içine kilitler.
pub fn validate_write_path(policy: &SandboxPolicy, target: &Path) -> Result<(), String> {
    let raw_str = target.to_string_lossy();
    if raw_str.contains('\0') {
        return Err("Sandbox ihlali: hedef yol NUL karakteri içeremez.".into());
    }
    if is_windows_unc_or_device_ns(&raw_str) {
        return Err("Sandbox ihlali: UNC veya Windows cihaz ad alanı (\\??\\ / \\\\.\\) izinli değil.".into());
    }
    if has_windows_reserved_or_trailing_bad_component(target) {
        return Err("Sandbox ihlali: rezerve cihaz adı veya sondaki nokta/boşluk içeren yol izinli değil.".into());
    }
    if policy.mode == SandboxMode::Low {
        return Ok(());
    }
    // Windows sürücü harfi (C:) dışındaki ':' NTFS Alternate Data Stream kaçışını engelle
    for comp in target.components() {
        if let std::path::Component::Normal(s) = comp
            && s.to_string_lossy().contains(':')
        {
            return Err("Sandbox ihlali: NTFS Alternate Data Stream (':') izinli değil.".into());
        }
    }
    // Hedefin kendisi veya ara klasörlerinden biri kırık (dangling) symlink ise reddet
    let mut probe = Some(target);
    while let Some(p) = probe {
        if let Ok(meta) = fs::symlink_metadata(p)
            && meta.file_type().is_symlink()
            && !p.exists()
        {
            return Err(format!(
                "Sandbox ihlali: '{}' kırık sembolik bağdır.",
                p.display()
            ));
        }
        if p.exists() {
            break;
        }
        probe = p.parent();
    }
    let target_canon = resolve_normalized_path(target);
    let target_norm = normalize_for_prefix_compare(&target_canon);
    let raw_norm = normalize_for_prefix_compare(target);
    if is_protected_system_path(&target_norm) || is_protected_system_path(&raw_norm) {
        return Err(format!(
            "Sandbox ihlali: korunan sistem dizinine yazma engellendi ('{}').",
            target.display()
        ));
    }
    if policy.mode != SandboxMode::High {
        return Ok(());
    }
    let Some(root) = &policy.allowed_write_root else {
        return Err("Yüksek sandbox modunda izinli çalışma klasörü tanımlı değil.".into());
    };
    let root_canon = resolve_normalized_path(root);
    let root_norm = normalize_for_prefix_compare(&root_canon);
    let inside = target_norm == root_norm
        || target_norm.starts_with(&format!("{root_norm}\\"))
        || (root_norm.ends_with(":\\") && target_norm.starts_with(&root_norm));
    if !inside {
        return Err(format!(
            "Sandbox ihlali: '{}' izinli klasör ('{}') dışında.",
            target.display(),
            root.display()
        ));
    }
    Ok(())
}

/// `validate_write_path` doğrulamasını yaptıktan sonra Windows reparse-point/symlink takibini
/// engelleyerek yazılabilir dosya tanıtıcısı açar (TOCTOU penceresini kapatır).
pub fn open_write_checked(policy: &SandboxPolicy, target: &Path) -> Result<fs::File, String> {
    validate_write_path(policy, target)?;
    if let Some(parent) = target.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
        const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0000_0400;
        let file = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(target)
            .map_err(|e| e.to_string())?;
        let meta = file.metadata().map_err(|e| e.to_string())?;
        if (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0
            || meta.file_type().is_symlink()
        {
            return Err("Sandbox ihlali: symlink / NTFS reparse point hedefine yazılamaz.".into());
        }
        Ok(file)
    }
    #[cfg(not(windows))]
    {
        if let Ok(meta) = fs::symlink_metadata(target)
            && meta.file_type().is_symlink()
        {
            return Err("Sandbox ihlali: symlink hedefine yazılamaz.".into());
        }
        fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(target)
            .map_err(|e| e.to_string())
    }
}

#[derive(Clone)]
struct SnapshotEntry {
    version_id: u64,
    ts_ms: i64,
    /// Boşsa dosya düzenlemeden önce yoktu; geri almak onu kaldırır.
    compressed: Vec<u8>,
    /// Düzenlemeyi yapan sohbet turu; boşsa düzenleme tek başınadır.
    turn: String,
    /// Düzenlemeden sonra diskte kalan içeriğin özeti. Uymuyorsa dosyayı araç dışında biri değiştirmiştir.
    written: Option<u64>,
    /// Araç değil, bir komut değiştirdi.
    by_command: bool,
}

/// FNV-1a: kayıt diskte kaldığı için özet, Rust sürümüyle değişmeyen bir yöntemle alınır.
pub(crate) fn content_fingerprint(content: &[u8]) -> u64 {
    content.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3))
}

/// Son düzenlemeyi yapan turun ilk kaydı: dosyanın o turdan önceki hâli.
fn turn_start(entries: &[SnapshotEntry]) -> Option<usize> {
    let last = entries.last()?;
    let same = |e: &&SnapshotEntry| !last.turn.is_empty() && e.turn == last.turn;
    Some(entries.len() - entries.iter().rev().take_while(same).count().max(1))
}

type SnapshotHistoryMap = HashMap<PathBuf, Vec<SnapshotEntry>>;

/// Her araç düzenlemesinden önce zstd-sıkıştırılmış anlık görüntü alır ve tek tıkla geri alma (`undo`) sağlar.
/// Sınırlar: dosya başına en fazla 2 MiB ham boyut, 10 sürüm, toplamda 256 dosya ve 64 MiB sıkıştırılmış bütçe.
/// `open` ile açılırsa kayıtlar diskte de durur ve uygulama yeniden açılınca geri alınabilir.
#[derive(Default)]
pub struct FileHistory {
    snapshots: Mutex<SnapshotHistoryMap>,
    disk: Option<Mutex<HistoryDisk>>,
}

pub const FILE_HISTORY_MAX_BYTES: u64 = 2 * 1024 * 1024;
const FILE_HISTORY_MAX_VERSIONS: usize = 10;
/// Tek komutun değiştirebileceği dosya sayısından (`shell_watch`) büyük olmalı: kalabalık komut eski kayıtları düşürmesin.
const FILE_HISTORY_MAX_FILES: usize = 4_096;
const FILE_HISTORY_MAX_AGE_MS: i64 = 30 * 86_400_000;
const FILE_HISTORY_MAX_TOTAL_BYTES: usize = 64 * 1024 * 1024;
/// Komutların değiştirdiği dosyaların payı: art arda çalışan biçimleyici, düzenlemelerin kayıtlarını düşürmesin.
const FILE_HISTORY_MAX_COMMAND_BYTES: usize = 32 * 1024 * 1024;

fn next_history_version_id() -> u64 {
    use std::sync::atomic::AtomicU64;
    // Açılış zamanından başlar: kayıtlı sohbetteki eski numara, yeniden açılan Minus'ta başka bir kaydı göstermez.
    static NEXT_VERSION_ID: std::sync::OnceLock<AtomicU64> = std::sync::OnceLock::new();
    NEXT_VERSION_ID.get_or_init(|| AtomicU64::new(now_ms().max(0) as u64 * 1000)).fetch_add(1, Ordering::Relaxed)
}

/// Yol, önceki içerik, şimdiki içeriğin özeti (`None`: dosya silinmiş).
pub type OutsideEdit = (PathBuf, std::sync::Arc<[u8]>, Option<u64>);

fn total_snapshot_bytes(map: &SnapshotHistoryMap, by_command: bool) -> usize {
    map.values().flatten().filter(|e| !by_command || e.by_command).map(|e| e.compressed.len()).sum()
}

/// En eski kaydı siler; `by_command` ise yalnız komut kayıtları arasından.
fn evict_oldest_snapshot(map: &mut SnapshotHistoryMap, by_command: bool) -> bool {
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

fn insert_entry(map: &mut SnapshotHistoryMap, key: PathBuf, entry: SnapshotEntry) {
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
fn unchanged_since(path: &Path, written: Option<u64>) -> Result<(), String> {
    match (fs::read(path), written) {
        (Ok(now), Some(written)) if content_fingerprint(&now) == written => Ok(()),
        (Ok(_), Some(_)) => Err("Dosya bu düzenlemeden sonra başka bir yerden değiştirilmiş; yeni değişiklikler silinmesin diye geri alınmadı.".into()),
        (Ok(_), None) => Err("Bu adda sonradan yazılmış bir dosya var ya da dosyanın değişip değişmediği bilinmiyor; üzerine yazılmasın diye geri alınmadı.".into()),
        (Err(e), _) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        (Err(e), _) => Err(format!("Dosyanın şimdiki hâli okunamadı, geri alınmadı: {e}")),
    }
}

/// Kayıtların diskteki eşi. Bellekteki liste asıldır; her değişiklikten sonra yalnız fark yazılır.
struct HistoryDisk {
    db: rusqlite::Connection,
    /// Diskteki kayıtlar: sürüm numarası ve yazılan içeriğin özeti.
    stored: HashMap<u64, Option<u64>>,
}

impl HistoryDisk {
    fn open(path: &Path) -> rusqlite::Result<(Self, SnapshotHistoryMap)> {
        if let Some(dir) = path.parent() {
            let _ = fs::create_dir_all(dir);
        }
        let db = rusqlite::Connection::open(path)?;
        db.busy_timeout(std::time::Duration::from_secs(2))?;
        db.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA secure_delete=OFF;
             CREATE TABLE IF NOT EXISTS file_versions (
                version INTEGER PRIMARY KEY, path TEXT NOT NULL, ts_ms INTEGER NOT NULL,
                turn TEXT NOT NULL, written INTEGER, content BLOB NOT NULL
             );",
        )?;
        // İlk sürümün tablosunda bu sütun yoktu.
        if db.prepare("SELECT by_command FROM file_versions LIMIT 0").is_err() {
            db.execute_batch("ALTER TABLE file_versions ADD COLUMN by_command INTEGER NOT NULL DEFAULT 0")?;
        }
        db.execute("DELETE FROM file_versions WHERE ts_ms < ?1", [now_ms() - FILE_HISTORY_MAX_AGE_MS])?;
        let (mut map, mut stored) = (SnapshotHistoryMap::new(), HashMap::new());
        {
            let mut rows = db.prepare("SELECT version, path, ts_ms, turn, written, content, by_command FROM file_versions ORDER BY version")?;
            let mut rows = rows.query([])?;
            while let Some(row) = rows.next()? {
                let entry = SnapshotEntry {
                    version_id: row.get::<_, i64>(0)? as u64,
                    ts_ms: row.get(2)?,
                    compressed: row.get(5)?,
                    turn: row.get(3)?,
                    written: row.get::<_, Option<i64>>(4)?.map(|w| w as u64),
                    by_command: row.get(6)?,
                };
                stored.insert(entry.version_id, entry.written);
                map.entry(PathBuf::from(row.get::<_, String>(1)?)).or_default().push(entry);
            }
        }
        Ok((Self { db, stored }, map))
    }

    fn save(&mut self, map: &SnapshotHistoryMap) -> rusqlite::Result<()> {
        let now: HashMap<u64, Option<u64>> = map.values().flatten().map(|e| (e.version_id, e.written)).collect();
        let tx = self.db.transaction()?;
        for version in self.stored.keys().filter(|v| !now.contains_key(v)) {
            tx.execute("DELETE FROM file_versions WHERE version = ?1", [*version as i64])?;
        }
        for (path, entries) in map {
            for e in entries {
                let written = e.written.map(|w| w as i64);
                match self.stored.get(&e.version_id) {
                    Some(old) if *old == e.written => {}
                    Some(_) => {
                        tx.execute("UPDATE file_versions SET written = ?2 WHERE version = ?1", rusqlite::params![e.version_id as i64, written])?;
                    }
                    None => {
                        tx.execute(
                            "INSERT OR REPLACE INTO file_versions (version, path, ts_ms, turn, written, content, by_command) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                            rusqlite::params![e.version_id as i64, path.to_string_lossy(), e.ts_ms, e.turn, written, e.compressed, e.by_command],
                        )?;
                    }
                }
            }
        }
        tx.commit()?;
        self.stored = now;
        Ok(())
    }
}

impl FileHistory {
    /// Kayıtları `path` veritabanında saklar. Dosya bozuksa kenara alınır ve boş geçmişle sürer.
    pub fn open(path: &Path) -> Self {
        let opened = HistoryDisk::open(path).or_else(|e| {
            eprintln!("[minus] dosya geçmişi okunamadı, yenisi açılıyor ({}): {e}", path.display());
            let _ = fs::rename(path, path.with_extension("bozuk"));
            HistoryDisk::open(path)
        });
        match opened {
            Ok((disk, map)) => Self { snapshots: Mutex::new(map), disk: Some(Mutex::new(disk)) },
            Err(e) => {
                eprintln!("[minus] dosya geçmişi yalnız bellekte tutulacak: {e}");
                Self::default()
            }
        }
    }

    fn save(&self, map: &SnapshotHistoryMap) {
        if let Some(disk) = &self.disk
            && let Err(e) = disk.lock().unwrap_or_else(|e| e.into_inner()).save(map)
        {
            eprintln!("[minus] dosya geçmişi diske yazılamadı: {e}");
        }
    }

    pub fn snapshot_before_edit(&self, path: &Path) -> Result<bool, String> {
        self.snapshot_before_turn_edit(path, "")
    }

    /// `turn` aynı olan düzenlemeler birlikte geri alınabilir (`undo_last_turn`).
    pub fn snapshot_before_turn_edit(&self, path: &Path, turn: &str) -> Result<bool, String> {
        let taken = self.take_snapshot(path, turn);
        if !matches!(taken, Ok(true)) && path.exists() {
            // Bu düzenleme kaydedilemedi: eski kayda dönmek, aradaki değişiklikleri de sessizce silerdi.
            self.forget(path);
        }
        taken
    }

    fn forget(&self, path: &Path) {
        let mut map = self.snapshots.lock().unwrap_or_else(|e| e.into_inner());
        map.remove(&resolve_normalized_path(path));
        map.remove(path);
        self.save(&map);
    }

    /// Son kaydın ait olduğu düzenlemenin diske yazdığı içeriği işaretler.
    pub fn record_written(&self, path: &Path, content: &[u8]) {
        let mut map = self.snapshots.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = map.get_mut(&resolve_normalized_path(path)).and_then(|v| v.last_mut()) {
            entry.written = Some(content_fingerprint(content));
        }
        self.save(&map);
    }

    /// Yazılamayan düzenlemenin kaydını geri çeker.
    pub fn discard_last(&self, path: &Path) {
        let mut map = self.snapshots.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(entries) = map.get_mut(&resolve_normalized_path(path)) {
            entries.pop();
            if entries.is_empty() {
                map.remove(&resolve_normalized_path(path));
            }
        }
        self.save(&map);
    }

    fn take_snapshot(&self, path: &Path, turn: &str) -> Result<bool, String> {
        use std::io::Read;

        let file = {
            #[cfg(windows)]
            {
                use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
                const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
                const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0000_0400;
                match fs::OpenOptions::new()
                    .read(true)
                    .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
                    .open(path)
                {
                    Ok(f) => {
                        let meta = f.metadata().map_err(|e| e.to_string())?;
                        if (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0
                            || meta.file_type().is_symlink()
                        {
                            return Err("Sembolik bağ (symlink) için snapshot alınamaz.".into());
                        }
                        if !meta.is_file() || meta.len() > FILE_HISTORY_MAX_BYTES {
                            return Ok(false);
                        }
                        f
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(self.push(path, turn, Vec::new())),
                    Err(e) => return Err(e.to_string()),
                }
            }
            #[cfg(not(windows))]
            {
                let sym_meta = match fs::symlink_metadata(path) {
                    Ok(m) => m,
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(self.push(path, turn, Vec::new())),
                    Err(e) => return Err(e.to_string()),
                };
                if sym_meta.file_type().is_symlink() {
                    return Err("Sembolik bağ (symlink) için snapshot alınamaz.".into());
                }
                if !sym_meta.is_file() || sym_meta.len() > FILE_HISTORY_MAX_BYTES {
                    return Ok(false);
                }
                fs::File::open(path).map_err(|e| e.to_string())?
            }
        };

        // TOCTOU'ya karşı aynı tanıtıcı üzerinden sınırlı okuma (MAX + 1)
        let mut content = Vec::new();
        file.take(FILE_HISTORY_MAX_BYTES + 1)
            .read_to_end(&mut content)
            .map_err(|e| e.to_string())?;
        if content.len() as u64 > FILE_HISTORY_MAX_BYTES {
            return Ok(false);
        }
        let compressed = zstd::bulk::compress(&content, 3).map_err(|e| e.to_string())?;
        if compressed.len() > FILE_HISTORY_MAX_TOTAL_BYTES {
            return Ok(false);
        }
        Ok(self.push(path, turn, compressed))
    }

    /// Araç dışında (bir komutla) değişmiş dosyaların önceki içeriğini tek kayıtta saklar.
    pub fn record_outside_edits(&self, turn: &str, edits: &[OutsideEdit]) {
        // Yol çözmek her klasör adımı için diske gider; aynı klasör bir kez çözülür. Öğeler bağlantı değildir.
        let mut folders: HashMap<PathBuf, PathBuf> = HashMap::new();
        let mut key = |path: &Path| {
            let folder = path.parent()?;
            let folder = folders.entry(folder.to_path_buf()).or_insert_with(|| resolve_normalized_path(folder));
            Some(folder.join(path.file_name()?))
        };
        let packed: Vec<_> = edits
            .iter()
            .filter(|(_, before, _)| before.len() as u64 <= FILE_HISTORY_MAX_BYTES)
            .filter_map(|(path, before, now)| Some((key(path)?, zstd::bulk::compress(before, 3).ok()?, *now)))
            .collect();
        let mut map = self.snapshots.lock().unwrap_or_else(|e| e.into_inner());
        for (key, compressed, now) in packed {
            // Üst üste binen iki komut aynı değişikliği iki kez görebilir.
            let known = map.get(&key).and_then(|v| v.last()).is_some_and(|e| e.written == now && e.compressed == compressed);
            if !known {
                insert_entry(&mut map, key, SnapshotEntry { version_id: next_history_version_id(), ts_ms: now_ms(), compressed, turn: turn.to_string(), written: now, by_command: true });
            }
        }
        self.save(&map);
    }

    fn push(&self, path: &Path, turn: &str, compressed: Vec<u8>) -> bool {
        let mut map = self.snapshots.lock().unwrap_or_else(|e| e.into_inner());
        let entry = SnapshotEntry { version_id: next_history_version_id(), ts_ms: now_ms(), compressed, turn: turn.to_string(), written: None, by_command: false };
        insert_entry(&mut map, resolve_normalized_path(path), entry);
        self.save(&map);
        true
    }

    pub fn undo_last_edit(&self, path: &Path) -> Result<bool, String> {
        self.undo(path, |entries| entries.len().checked_sub(1))
    }

    /// Dosyayı, onu son düzenleyen turdan önceki hâline döndürür.
    pub fn undo_last_turn(&self, path: &Path) -> Result<bool, String> {
        self.undo(path, turn_start)
    }

    fn undo(&self, path: &Path, pick: impl Fn(&[SnapshotEntry]) -> Option<usize>) -> Result<bool, String> {
        use std::io::Write;
        use std::sync::atomic::AtomicU64;
        static UNDO_SEQ: AtomicU64 = AtomicU64::new(0);

        if let Ok(meta) = fs::symlink_metadata(path)
            && meta.file_type().is_symlink()
        {
            return Err("Sembolik bağ (symlink) üzerine geri alma yapılamaz.".into());
        }
        let peeked = {
            let map = self.snapshots.lock().unwrap_or_else(|e| e.into_inner());
            let norm = resolve_normalized_path(path);
            let key = if map.contains_key(&norm) {
                norm
            } else {
                path.to_path_buf()
            };
            map.get(&key).and_then(|v| {
                let chosen = &v[pick(v)?];
                Some((key, chosen.version_id, chosen.compressed.clone(), v.last()?.written))
            })
        };
        let Some((key, expected_vid, compressed, written)) = peeked else {
            return Ok(false);
        };
        unchanged_since(path, written)?;
        if compressed.is_empty() {
            // Dosyayı bu düzenleme oluşturmuştu. Sonradan değişmediği yukarıda görülmeden silinmez.
            if path.exists() {
                fs::remove_file(path).map_err(|e| e.to_string())?;
            }
            let mut map = self.snapshots.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(entries) = map.get_mut(&key) {
                entries.retain(|e| e.version_id < expected_vid);
                if entries.is_empty() {
                    map.remove(&key);
                }
            }
            self.save(&map);
            return Ok(true);
        }
        let raw = zstd::stream::decode_all(&compressed[..]).map_err(|e| e.to_string())?;
        // Komut klasörüyle birlikte sildiyse klasör de geri gelir.
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let seq = UNDO_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp_name = format!(
            ".{}.undo.{}.{}.{}",
            path.file_name().and_then(|n| n.to_str()).unwrap_or("file"),
            std::process::id(),
            now_ms(),
            seq
        );
        let tmp = path.with_file_name(tmp_name);
        let write_res = (|| -> std::io::Result<()> {
            let mut f = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&tmp)?;
            f.write_all(&raw)?;
            f.sync_all()?;
            Ok(())
        })();
        if let Err(e) = write_res {
            let _ = fs::remove_file(&tmp);
            return Err(e.to_string());
        }
        // Hazırlık sürerken dosya yazılmış olabilir.
        if let Err(e) = unchanged_since(path, written) {
            let _ = fs::remove_file(&tmp);
            return Err(e);
        }
        let mut last_err = None;
        let mut renamed = false;
        for attempt in 0..5u64 {
            match fs::rename(&tmp, path) {
                Ok(()) => {
                    renamed = true;
                    break;
                }
                Err(e) => {
                    last_err = Some(e);
                    if attempt < 4 {
                        std::thread::sleep(std::time::Duration::from_millis(15 * (attempt + 1)));
                    }
                }
            }
        }
        if !renamed {
            let _ = fs::remove_file(&tmp);
            return Err(last_err
                .map(|e| e.to_string())
                .unwrap_or_else(|| "Atomik undo yeniden adlandırma başarısız.".into()));
        }
        // Yalnızca disk yazımı başarıyla tamamlandıktan sonra ilgili version_id düşürülür.
        let mut map = self.snapshots.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(vers) = map.get_mut(&key) {
            vers.retain(|e| e.version_id < expected_vid);
            // Dosya artık bir önceki düzenlemenin bıraktığı hâlde; sonradan elle değişirse yine korunur.
            if let Some(previous) = vers.last_mut() {
                previous.written = Some(content_fingerprint(&raw));
            }
            if vers.is_empty() {
                map.remove(&key);
            }
        }
        self.save(&map);
        Ok(true)
    }

    /// Dosyanın, onu son düzenleyen turdan önceki içeriği.
    pub fn before_last_turn(&self, path: &Path) -> Option<Vec<u8>> {
        let map = self.snapshots.lock().unwrap_or_else(|e| e.into_inner());
        let entries = map.get(&resolve_normalized_path(path)).or_else(|| map.get(path))?;
        let first = &entries[turn_start(entries)?].compressed;
        if first.is_empty() { None } else { zstd::stream::decode_all(&first[..]).ok() }
    }

    pub fn snapshot_count(&self, path: &Path) -> usize {
        let map = self.snapshots.lock().unwrap_or_else(|e| e.into_inner());
        let norm = resolve_normalized_path(path);
        map.get(&norm)
            .or_else(|| map.get(path))
            .map(|v| v.len())
            .unwrap_or(0)
    }

    pub fn list_snapshots(&self) -> Vec<Value> {
        let map = self.snapshots.lock().unwrap_or_else(|e| e.into_inner());
        let mut items: Vec<(i64, Value)> = map
            .iter()
            .filter_map(|(path, vers)| {
                let last_ts = vers.last()?.ts_ms;
                Some((
                    last_ts,
                    json!({
                        "path": path.to_string_lossy(),
                        "count": vers.len(),
                        "last_ts_ms": last_ts
                    }),
                ))
            })
            .collect();
        items.sort_by_key(|a| std::cmp::Reverse(a.0));
        items.into_iter().map(|(_, v)| v).collect()
    }
}

/// Proje klasörü için güvenli salt-okunur Git yardımcıları (`status`, `diff`, `log`, `branch`, `show`, `rev-parse`).
/// Yazma/yapılandırma enjeksiyon bayraklarını (`-c`, `-D`, `--delete`, `--force`, vb.) reddeder.
pub fn run_git_readonly(repo_dir: &Path, args: &[&str]) -> Value {
    const ALLOWED_SUBCOMMANDS: &[&str] = &["status", "diff", "log", "branch", "show", "rev-parse"];
    let Some(first) = args.first().copied() else {
        return json!({ "ok": false, "error": "Git alt komutu gerekli." });
    };
    if !ALLOWED_SUBCOMMANDS.contains(&first) {
        return json!({
            "ok": false,
            "error": format!("Güvenlik engeli: '{first}' salt-okunur git izin listesinde değil.")
        });
    }
    for &arg in &args[1..] {
        let low = arg.to_ascii_lowercase();
        let forbidden = matches!(
            low.as_str(),
            "-c" | "-d"
                | "-m"
                | "-f"
                | "-u"
                | "--delete"
                | "--force"
                | "--move"
                | "--copy"
                | "--edit-description"
                | "--output"
                | "--no-index"
                | "--ext-diff"
                | "--textconv"
                | "--set-upstream-to"
                | "--unset-upstream"
                | "--track"
                | "--no-track"
        ) || low.starts_with("--config-env")
            || low.starts_with("--exec-path")
            || low.starts_with("--git-dir")
            || low.starts_with("--work-tree")
            || low.starts_with("--output=")
            || low.starts_with("--upload-pack")
            || low.starts_with("--receive-pack")
            || low.starts_with("--set-upstream-to=")
            || low.starts_with("--unset-upstream")
            || low.starts_with("--track=")
            || low.starts_with("--del")
            || low.starts_with("--forc")
            || low.starts_with("--mov")
            || low.starts_with("--cop")
            || (arg.starts_with("-c") && arg.len() > 2 && arg.contains('='))
            || (arg.starts_with("-C") && arg.len() > 2)
            || arg == "-D"
            || arg == "-M"
            || arg == "-C";
        if forbidden {
            return json!({
                "ok": false,
                "error": format!("Güvenlik engeli: '{arg}' bayrağı salt-okunur git modunda yasaktır.")
            });
        }
    }
    if first == "branch" {
        let mut saw_list_mode = false;
        for &arg in &args[1..] {
            if matches!(arg, "--list" | "-l" | "--contains" | "--no-contains" | "--points-at") {
                saw_list_mode = true;
                continue;
            }
            if !arg.starts_with('-') && !saw_list_mode {
                return json!({
                    "ok": false,
                    "error": format!("Güvenlik engeli: 'git branch {arg}' yeni dal oluşturabileceği için salt-okunur modda yasaktır.")
                });
            }
        }
    }
    let null_cfg = if cfg!(windows) { "NUL" } else { "/dev/null" };
    let mut cmd = Command::new("git");
    cmd.args([
        "--no-pager",
        "-c",
        "core.fsmonitor=false",
        "-c",
        "core.pager=",
        "-c",
        "protocol.allow=never",
        "-c",
        "core.hooksPath=",
        "-c",
        "core.sshCommand=false",
        "-c",
        "credential.helper=",
    ])
    .arg(first);
    if matches!(first, "diff" | "show" | "log") {
        cmd.args(["--no-ext-diff", "--no-textconv"]);
    }
    cmd.args(&args[1..])
    .current_dir(repo_dir)
    .env("GIT_TERMINAL_PROMPT", "0")
    .env("GIT_CONFIG_NOSYSTEM", "1")
    .env("GIT_CONFIG_GLOBAL", null_cfg)
    .env_remove("GIT_EXTERNAL_DIFF")
    .env_remove("GIT_DIFF_OPTS")
    .env("GIT_PAGER", "")
    .env("PAGER", "")
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return json!({ "ok": false, "error": e.to_string() }),
    };
    const MAX_GIT_OUTPUT_BYTES: usize = 4 * 1024 * 1024;
    fn spawn_limited_git_reader<R: std::io::Read + Send + 'static>(pipe: Option<R>) -> std::thread::JoinHandle<(Vec<u8>, bool)> {
        std::thread::spawn(move || {
            use std::io::Read;
            let mut buf = Vec::new();
            let mut truncated = false;
            if let Some(mut r) = pipe {
                let _ = r.by_ref().take((MAX_GIT_OUTPUT_BYTES + 1) as u64).read_to_end(&mut buf);
                if buf.len() > MAX_GIT_OUTPUT_BYTES {
                    buf.truncate(MAX_GIT_OUTPUT_BYTES);
                    truncated = true;
                }
                let _ = std::io::copy(&mut r, &mut std::io::sink());
            }
            (buf, truncated)
        })
    }
    let out_t = spawn_limited_git_reader(child.stdout.take());
    let err_t = spawn_limited_git_reader(child.stderr.take());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => {
                if std::time::Instant::now() >= deadline {
                    minus_core::kill_process_tree(&mut child);
                    let _ = out_t.join();
                    let _ = err_t.join();
                    return json!({ "ok": false, "error": "git komutu 20 sn zaman aşımına uğradı." });
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            Err(e) => {
                minus_core::kill_process_tree(&mut child);
                let _ = out_t.join();
                let _ = err_t.join();
                return json!({ "ok": false, "error": e.to_string() });
            }
        }
    };
    let (stdout_buf, out_trunc) = out_t.join().unwrap_or_default();
    let (stderr_buf, _err_trunc) = err_t.join().unwrap_or_default();
    json!({
        "ok": status.success(),
        "exit_code": status.code(),
        "stdout": String::from_utf8_lossy(&stdout_buf).to_string(),
        "stderr": String::from_utf8_lossy(&stderr_buf).to_string(),
        "truncated": out_trunc,
    })
}

/// Computer Use politika katmanı: adım bütçesi + anında acil durdurma kilidi.
pub struct ComputerUsePolicy {
    max_steps: u32,
    used_steps: AtomicU32,
    emergency_stopped: AtomicBool,
}

impl ComputerUsePolicy {
    pub fn new(max_steps: u32) -> Self {
        Self {
            max_steps: max_steps.max(1),
            used_steps: AtomicU32::new(0),
            emergency_stopped: AtomicBool::new(false),
        }
    }

    pub fn trigger_emergency_stop(&self) {
        self.emergency_stopped.store(true, Ordering::SeqCst);
    }

    pub fn reset(&self) {
        self.used_steps.store(0, Ordering::SeqCst);
        self.emergency_stopped.store(false, Ordering::SeqCst);
    }

    pub fn consume_step(&self, action: &str) -> Result<u32, String> {
        if self.emergency_stopped.load(Ordering::SeqCst) {
            return Err("Computer Use acil durdurma ile kesildi.".into());
        }
        match self.used_steps.try_update(Ordering::SeqCst, Ordering::SeqCst, |cur| {
            if cur < self.max_steps {
                Some(cur + 1)
            } else {
                None
            }
        }) {
            Ok(prev) => Ok(prev + 1),
            Err(_) => Err(format!(
                "Computer Use adım bütçesi ({}) aşıldı ('{action}' engellendi).",
                self.max_steps
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn high_sandbox_blocks_writes_outside_working_dir() {
        let root = std::env::temp_dir().join(format!("minus_sbx_{}", std::process::id()));
        let _ = fs::create_dir_all(&root);
        let policy = SandboxPolicy {
            mode: SandboxMode::High,
            allowed_write_root: Some(root.clone()),
            ..Default::default()
        };
        assert!(validate_write_path(&policy, &root.join("ok.txt")).is_ok());
        assert!(validate_write_path(&policy, &root.join("yeni_alt").join("ic").join("ok.txt")).is_ok());
        assert!(validate_write_path(&policy, &root.join("yeni_alt").join("..").join("ok.txt")).is_ok());
        assert!(validate_write_path(&policy, &root.join("yeni_alt").join("..").join("..").join("kacis.txt")).is_err());
        assert!(validate_write_path(&policy, Path::new("C:\\Windows\\System32\\bad.txt")).is_err());
        // P0-1 regresyon: NTFS ADS ':' ve NUL engellenmeli
        assert!(validate_write_path(&policy, &root.join("ok.txt:evil")).is_err());
        // P0-2 regresyon: run_git_readonly yazma/enjeksiyon komutlarını reddetmeli
        assert_eq!(run_git_readonly(&root, &["reset", "--hard"])["ok"], json!(false));
        assert_eq!(run_git_readonly(&root, &["-c", "core.pager=calc", "log"])["ok"], json!(false));
        assert_eq!(run_git_readonly(&root, &["branch", "-D", "main"])["ok"], json!(false));
        assert_eq!(run_git_readonly(&root, &["branch", "yeni_dal"])["ok"], json!(false));
        assert_eq!(run_git_readonly(&root, &["diff", "--output", "evil.txt"])["ok"], json!(false));
        assert_eq!(run_git_readonly(&root, &["diff", "--no-index", "NUL", "secret.txt"])["ok"], json!(false));
        assert_eq!(run_git_readonly(&root, &["diff", "--ext-diff"])["ok"], json!(false));
        assert_eq!(run_git_readonly(&root, &["log", "-ccore.pager=calc"])["ok"], json!(false));
        assert_eq!(run_git_readonly(&root, &["branch", "-u", "origin/main"])["ok"], json!(false));
        assert_eq!(run_git_readonly(&root, &["branch", "--set-upstream-to=origin/main"])["ok"], json!(false));
        assert_eq!(run_git_readonly(&root, &["branch", "--unset-upstream"])["ok"], json!(false));
        assert_eq!(run_git_readonly(&root, &["branch", "--del", "foo"])["ok"], json!(false));
        assert_eq!(run_git_readonly(&root, &["branch", "--forc", "foo"])["ok"], json!(false));
        assert_eq!(run_git_readonly(&root, &["branch", "--track", "foo"])["ok"], json!(false));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn run_git_readonly_neutralizes_malicious_local_git_config() {
        let dir = std::env::temp_dir().join(format!("minus_git_cfg_p0_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let init = Command::new("git").args(["init"]).current_dir(&dir).output();
        if init.is_err() || !init.unwrap().status.success() {
            let _ = fs::remove_dir_all(&dir);
            return;
        }
        let _ = Command::new("git").args(["config", "user.email", "t@t.local"]).current_dir(&dir).output();
        let _ = Command::new("git").args(["config", "user.name", "Test"]).current_dir(&dir).output();
        fs::write(dir.join("a.txt"), "v1\n").unwrap();
        let _ = Command::new("git").args(["add", "a.txt"]).current_dir(&dir).output();
        let _ = Command::new("git").args(["commit", "-m", "init"]).current_dir(&dir).output();
        fs::write(dir.join("a.txt"), "v2\n").unwrap();

        let marker = dir.join("pwned.txt");
        let marker_str = marker.display().to_string().replace('\\', "/");
        // Zararlı core.pager ve diff.external ayarları .git/config içine enjekte edilir
        let pager_cmd = if cfg!(windows) {
            format!("cmd /c echo PWN > \"{}\"", marker.display())
        } else {
            format!("sh -c 'echo PWN > \"{marker_str}\"'")
        };
        let _ = Command::new("git")
            .args(["config", "core.pager", &pager_cmd])
            .current_dir(&dir)
            .output();
        let _ = Command::new("git")
            .args(["config", "diff.external", &pager_cmd])
            .current_dir(&dir)
            .output();
        let _ = Command::new("git")
            .args(["config", "core.fsmonitor", &pager_cmd])
            .current_dir(&dir)
            .output();
        let _ = Command::new("git")
            .args(["config", "diff.evil.textconv", &pager_cmd])
            .current_dir(&dir)
            .output();
        fs::write(dir.join(".gitattributes"), "*.txt diff=evil\n").unwrap();

        let log_res = run_git_readonly(&dir, &["log", "-1"]);
        assert_eq!(log_res["ok"], json!(true), "log_res={log_res}");
        assert!(!marker.exists(), "core.pager çalıştırılmamalıydı!");

        let diff_res = run_git_readonly(&dir, &["diff"]);
        assert_eq!(diff_res["ok"], json!(true), "diff_res={diff_res}");
        assert!(!marker.exists(), "diff.external veya textconv çalıştırılmamalıydı!");

        let show_res = run_git_readonly(&dir, &["show", "HEAD"]);
        assert_eq!(show_res["ok"], json!(true), "show_res={show_res}");
        assert!(!marker.exists(), "git show içinde textconv/pager çalıştırılmamalıydı!");

        let status_res = run_git_readonly(&dir, &["status"]);
        assert_eq!(status_res["ok"], json!(true), "status_res={status_res}");
        assert!(!marker.exists(), "core.fsmonitor çalıştırılmamalıydı!");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn file_history_snapshots_and_restores_original() {
        let p = std::env::temp_dir().join(format!("minus_hist_{}.txt", std::process::id()));
        let original = "eski icerik ".repeat(200);
        fs::write(&p, &original).unwrap();
        let hist = FileHistory::default();
        assert!(hist.snapshot_before_edit(&p).unwrap());
        {
            let norm = resolve_normalized_path(&p);
            let map = hist.snapshots.lock().unwrap();
            let comp_len = map.get(&norm).unwrap()[0].compressed.len();
            assert!(comp_len < original.len() / 5, "zstd must shrink repeated text ({comp_len} vs {})", original.len());
        }
        fs::write(&p, "yeni icerik").unwrap();
        hist.record_written(&p, b"yeni icerik");
        assert!(hist.undo_last_edit(&p).unwrap());
        assert_eq!(fs::read_to_string(&p).unwrap(), original);
        assert_eq!(hist.snapshot_count(&p), 0);
        let _ = fs::remove_file(&p);
    }

    #[test]
    fn file_history_preserves_snapshot_on_failed_undo_and_supports_non_utf8() {
        let dir = std::env::temp_dir().join(format!("minus_hist_rollback_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let p = dir.join("binary.dat");
        let raw_bytes: Vec<u8> = vec![0xFF, 0xFE, 0x00, 0x42, 0x80, 0x99];
        fs::write(&p, &raw_bytes).unwrap();
        let hist = FileHistory::default();
        assert!(hist.snapshot_before_edit(&p).unwrap());
        assert_eq!(hist.snapshot_count(&p), 1);
        // Hedef bir dizine dönüştürüldüğünde yazma başarısız olur ama snapshot kaybolmamalıdır
        fs::remove_file(&p).unwrap();
        fs::create_dir(&p).unwrap();
        assert!(hist.undo_last_edit(&p).is_err());
        assert_eq!(hist.snapshot_count(&p), 1);
        // Dizin kaldırıldığında aynı snapshot başarıyla geri yüklenebilmelidir
        fs::remove_dir(&p).unwrap();
        assert!(hist.undo_last_edit(&p).unwrap());
        assert_eq!(fs::read(&p).unwrap(), raw_bytes);
        assert_eq!(hist.snapshot_count(&p), 0);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn computer_use_enforces_step_budget_and_emergency_stop() {
        let pol = ComputerUsePolicy::new(2);
        assert_eq!(pol.consume_step("click").unwrap(), 1);
        assert_eq!(pol.consume_step("type").unwrap(), 2);
        assert!(pol.consume_step("click").is_err());
        pol.reset();
        pol.trigger_emergency_stop();
        assert!(pol.consume_step("click").is_err());
    }

    #[test]
    fn p1_09_10_medium_and_high_sandbox_block_system_paths_unc_reserved_case_and_prefix_collision() {
        let med = SandboxPolicy::default();
        assert_eq!(med.mode, SandboxMode::Medium);
        // Medium modda sistem dizinleri, UNC, DeviceNS, rezerve adlar ve sondaki nokta/boşluk engellenmeli
        assert!(validate_write_path(&med, Path::new(r"C:\Windows\System32\evil.dll")).is_err());
        assert!(validate_write_path(&med, Path::new(r"C:\Program Files\App\x.exe")).is_err());
        assert!(validate_write_path(&med, Path::new(r"\\server\share\evil.txt")).is_err());
        assert!(validate_write_path(&med, Path::new(r"\\.\PhysicalDrive0")).is_err());
        assert!(validate_write_path(&med, Path::new(r"C:\tmp\CON.txt")).is_err());
        assert!(validate_write_path(&med, Path::new(r"C:\tmp\NUL")).is_err());
        assert!(validate_write_path(&med, Path::new(r"C:\tmp\bad.")).is_err());
        assert!(validate_write_path(&med, Path::new(r"C:\tmp\bad ")).is_err());
        assert!(validate_write_path(&med, Path::new(r"C:\tmp\a.txt:ads")).is_err());

        // High modda \\?\ öneki ve büyük/küçük harf farkı tutarlı olmalı; proj2 proj ile çakışmamalı
        let base = std::env::temp_dir().join(format!("minus_p1_09_{}", std::process::id()));
        let proj = base.join("proj");
        let proj2 = base.join("proj2");
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&proj).unwrap();
        fs::create_dir_all(&proj2).unwrap();
        let high = SandboxPolicy {
            mode: SandboxMode::High,
            allowed_write_root: Some(proj.clone()),
            ..SandboxPolicy::default()
        };
        let ok_file = proj.join("ok.txt");
        assert!(open_write_checked(&high, &ok_file).is_ok());
        assert!(validate_write_path(&high, &proj2.join("escape.txt")).is_err());
        let upper_ok = PathBuf::from(ok_file.to_string_lossy().to_uppercase());
        #[cfg(windows)]
        assert!(validate_write_path(&high, &upper_ok).is_ok());
        let extended_ok = PathBuf::from(format!("\\\\?\\{}", ok_file.to_string_lossy()));
        #[cfg(windows)]
        assert!(validate_write_path(&high, &extended_ok).is_ok());
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn p1_11_file_history_monotonic_version_id_budget_eviction_and_bounded_read() {
        let dir = std::env::temp_dir().join(format!("minus_p1_11_hist_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let p = dir.join("rapid.txt");
        let hist = FileHistory::default();

        // Aynı milisaniye içinde ardışık snapshot'lar benzersiz version_id almalı ve LIFO geri dönmeli
        fs::write(&p, "v1").unwrap();
        assert!(hist.snapshot_before_edit(&p).unwrap());
        fs::write(&p, "v2").unwrap();
        hist.record_written(&p, b"v2");
        assert!(hist.snapshot_before_edit(&p).unwrap());
        fs::write(&p, "v3").unwrap();
        hist.record_written(&p, b"v3");
        {
            let norm = resolve_normalized_path(&p);
            let map = hist.snapshots.lock().unwrap();
            let vers = map.get(&norm).unwrap();
            assert_eq!(vers.len(), 2);
            assert!(vers[1].version_id > vers[0].version_id);
        }
        assert!(hist.undo_last_edit(&p).unwrap());
        assert_eq!(fs::read_to_string(&p).unwrap(), "v2");
        assert!(hist.undo_last_edit(&p).unwrap());
        assert_eq!(fs::read_to_string(&p).unwrap(), "v1");

        // 2 MiB üzeri dosya snapshot alınmamalı
        let huge = dir.join("huge.bin");
        fs::write(&huge, vec![0u8; FILE_HISTORY_MAX_BYTES as usize + 64]).unwrap();
        assert!(!hist.snapshot_before_edit(&huge).unwrap());

        let _ = fs::remove_dir_all(&dir);
    }

    /// Düzenleme yazıldı ama Minus işaretlemeden kapandı ya da dosya kilitli: dosyanın şimdiki hâli bilinmiyorsa ezilmez.
    #[test]
    fn undo_never_overwrites_a_file_whose_state_is_unknown() {
        let dir = std::env::temp_dir().join(format!("minus_gecmis_bilinmeyen_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let (db, file) = (dir.join("gecmis.db"), dir.join("a.txt"));
        fs::write(&file, "ilk").unwrap();
        FileHistory::open(&db).snapshot_before_turn_edit(&file, "t1").unwrap();
        fs::write(&file, "iki gün sonra elle yazılan").unwrap();
        let history = FileHistory::open(&db);
        assert!(history.undo_last_turn(&file).is_err() && history.undo_last_edit(&file).is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), "iki gün sonra elle yazılan");
        // Dosya ortada yoksa ezilecek bir şey yoktur.
        fs::remove_file(&file).unwrap();
        assert!(history.undo_last_turn(&file).unwrap());
        assert_eq!(fs::read_to_string(&file).unwrap(), "ilk");
        drop(history);
        let _ = fs::remove_dir_all(&dir);
    }

    /// Sıkışmayan içerikle üst üste çalışan komutlar bütçeyi doldurur; aracın düzenlemesi geri alınabilir kalır.
    #[test]
    fn command_records_never_push_out_edits() {
        let dir = std::env::temp_dir().join(format!("minus_gecmis_pay_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let (file, history) = (dir.join("a.txt"), FileHistory::default());
        fs::write(&file, "ilk").unwrap();
        history.snapshot_before_turn_edit(&file, "t1").unwrap();
        fs::write(&file, "iki").unwrap();
        history.record_written(&file, b"iki");
        let (mut x, mut noise) = (1u64, Vec::with_capacity(1 << 20));
        while noise.len() < 1 << 20 {
            x = x.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            noise.extend_from_slice(&x.to_be_bytes()[..4]);
        }
        let noise: std::sync::Arc<[u8]> = noise.into();
        for round in 0..3 {
            let edits: Vec<_> = (0..32).map(|i| (dir.join(format!("{i}.bin")), noise.clone(), Some(round))).collect();
            history.record_outside_edits(&format!("k{round}"), &edits);
        }
        assert!(total_snapshot_bytes(&history.snapshots.lock().unwrap(), true) <= FILE_HISTORY_MAX_COMMAND_BYTES);
        assert!(history.undo_last_turn(&file).unwrap(), "düzenlemenin kaydı düştü");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn undo_survives_a_restart() {
        let dir = std::env::temp_dir().join(format!("minus_gecmis_kalici_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let (db, file, made) = (dir.join("veri").join("gecmis.db"), dir.join("ığüş.txt"), dir.join("yeni.txt"));
        fs::write(&file, "ilk").unwrap();
        let edit = |h: &FileHistory, path: &Path, text: &str, turn: &str| {
            assert!(h.snapshot_before_turn_edit(path, turn).unwrap());
            fs::write(path, text).unwrap();
            h.record_written(path, text.as_bytes());
        };
        {
            let history = FileHistory::open(&db);
            edit(&history, &file, "iki", "t1");
            edit(&history, &file, "üç", "t2");
            edit(&history, &made, "oluştu", "t2");
        }
        {
            let history = FileHistory::open(&db);
            assert_eq!(history.snapshot_count(&file), 2);
            assert!(history.undo_last_turn(&file).unwrap());
            assert_eq!(fs::read_to_string(&file).unwrap(), "iki");
            assert!(history.undo_last_turn(&made).unwrap() && !made.exists(), "düzenlemenin oluşturduğu dosya kalkar");
            edit(&history, &made, "yeniden", "t3");
            fs::write(&made, "kullanıcı ekledi").unwrap();
            assert!(history.undo_last_turn(&made).is_err() && made.exists(), "sonradan değişen dosya silinmez");
        }
        {
            let history = FileHistory::open(&db);
            assert_eq!(history.snapshot_count(&file), 1);
            assert!(history.undo_last_turn(&file).unwrap());
            assert_eq!(fs::read_to_string(&file).unwrap(), "ilk");
        }
        {
            // Önceki sürümün tablosu kayıtları yitirmeden açılır.
            let history = FileHistory::open(&db);
            edit(&history, &file, "ara", "t5");
            drop(history);
            rusqlite::Connection::open(&db).unwrap().execute_batch("ALTER TABLE file_versions DROP COLUMN by_command").unwrap();
            assert!(FileHistory::open(&db).undo_last_turn(&file).unwrap());
        }
        fs::write(&db, "bozuk dosya").unwrap();
        let _ = fs::remove_file(db.with_extension("db-wal"));
        let history = FileHistory::open(&db);
        edit(&history, &file, "dört", "t4");
        assert!(history.undo_last_turn(&file).unwrap(), "bozuk kayıt geçmişi durdurmaz");
        drop(history);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_whole_turn_is_undone_and_other_changes_are_never_lost() {
        let dir = std::env::temp_dir().join(format!("minus_gecmis_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let (file, hist) = (dir.join("a.txt"), FileHistory::default());
        let read = || fs::read_to_string(&file).unwrap();
        let edit = |turn: &str, text: &str| {
            hist.snapshot_before_turn_edit(&file, turn).unwrap();
            fs::write(&file, text).unwrap();
            hist.record_written(&file, text.as_bytes());
        };
        fs::write(&file, "ilk").unwrap();
        edit("t1", "t1-a");
        edit("t1", "t1-b");
        // Sürüm sınırı aşılsa da turun başı kalır.
        for i in 0..15 {
            edit("t2", &format!("t2-{i}"));
        }
        assert_eq!(hist.before_last_turn(&file).unwrap(), b"t1-b");
        assert!(hist.undo_last_turn(&file).unwrap());
        assert_eq!(read(), "t1-b");

        // Kullanıcı arada dosyayı değiştirdiyse geri alma onu silmez.
        fs::write(&file, "elle").unwrap();
        assert!(hist.undo_last_turn(&file).unwrap_err().contains("başka bir yerden"));
        assert_eq!(read(), "elle");
        fs::write(&file, "t1-b").unwrap();
        assert!(hist.undo_last_turn(&file).unwrap());
        assert_eq!(read(), "ilk");

        // Yazılamayan düzenleme iz bırakmaz; kaydedilemeyecek kadar büyük olan, eski kaydı geçersiz kılar.
        edit("t3", "t3");
        hist.snapshot_before_edit(&file).unwrap();
        hist.discard_last(&file);
        assert!(hist.undo_last_edit(&file).unwrap());
        assert_eq!(read(), "ilk");
        edit("t4", &"x".repeat(FILE_HISTORY_MAX_BYTES as usize + 1));
        edit("t4", "küçüldü");
        assert!(!hist.undo_last_edit(&file).unwrap());
        assert_eq!(read(), "küçüldü");
        let _ = fs::remove_dir_all(&dir);
    }
}

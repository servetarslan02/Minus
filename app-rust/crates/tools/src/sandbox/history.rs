//! Dosya geçmişi: kaydet, listele, geri al.

use minus_core::Locked as _;
use super::*;

/// Her araç düzenlemesinden önce zstd-sıkıştırılmış anlık görüntü alır ve tek tıkla geri alma (`undo`) sağlar.
/// Sınırlar: dosya başına en fazla 2 MiB ham boyut, 10 sürüm, toplamda 256 dosya ve 64 MiB sıkıştırılmış bütçe.
/// `open` ile açılırsa kayıtlar diskte de durur ve uygulama yeniden açılınca geri alınabilir.
#[derive(Default)]
pub struct FileHistory {
    pub(super) snapshots: Mutex<SnapshotHistoryMap>,
    pub(super) disk: Option<Mutex<HistoryDisk>>,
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

    pub(super) fn save(&self, map: &SnapshotHistoryMap) {
        if let Some(disk) = &self.disk
            && let Err(e) = disk.locked().save(map)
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

    pub(super) fn forget(&self, path: &Path) {
        let mut map = self.snapshots.locked();
        map.remove(&resolve_normalized_path(path));
        map.remove(path);
        self.save(&map);
    }

    /// Son kaydın ait olduğu düzenlemenin diske yazdığı içeriği işaretler.
    pub fn record_written(&self, path: &Path, content: &[u8]) {
        let mut map = self.snapshots.locked();
        if let Some(entry) = map.get_mut(&resolve_normalized_path(path)).and_then(|v| v.last_mut()) {
            entry.written = Some(content_fingerprint(content));
        }
        self.save(&map);
    }

    /// Yazılamayan düzenlemenin kaydını geri çeker.
    pub fn discard_last(&self, path: &Path) {
        let mut map = self.snapshots.locked();
        if let Some(entries) = map.get_mut(&resolve_normalized_path(path)) {
            entries.pop();
            if entries.is_empty() {
                map.remove(&resolve_normalized_path(path));
            }
        }
        self.save(&map);
    }

    pub(super) fn take_snapshot(&self, path: &Path, turn: &str) -> Result<bool, String> {
        use std::io::Read;

        let file = {
            #[cfg(windows)]
            {
                use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
                match fs::OpenOptions::new()
                    .read(true)
                    .custom_flags(minus_core::limits::FILE_FLAG_OPEN_REPARSE_POINT)
                    .open(path)
                {
                    Ok(f) => {
                        let meta = f.metadata().map_err(|e| e.to_string())?;
                        if (meta.file_attributes() & minus_core::limits::FILE_ATTRIBUTE_REPARSE_POINT) != 0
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
        let mut map = self.snapshots.locked();
        for (key, compressed, now) in packed {
            // Üst üste binen iki komut aynı değişikliği iki kez görebilir.
            let known = map.get(&key).and_then(|v| v.last()).is_some_and(|e| e.written == now && e.compressed == compressed);
            if !known {
                insert_entry(&mut map, key, SnapshotEntry { version_id: next_history_version_id(), ts_ms: now_ms(), compressed, turn: turn.to_string(), written: now, by_command: true });
            }
        }
        self.save(&map);
    }

    pub(super) fn push(&self, path: &Path, turn: &str, compressed: Vec<u8>) -> bool {
        let mut map = self.snapshots.locked();
        let entry = SnapshotEntry { version_id: next_history_version_id(), ts_ms: now_ms(), compressed, turn: turn.to_string(), written: None, by_command: false };
        insert_entry(&mut map, resolve_normalized_path(path), entry);
        self.save(&map);
        true
    }

    #[cfg(test)]
    pub fn undo_last_edit(&self, path: &Path) -> Result<bool, String> {
        self.undo(path, |entries| entries.len().checked_sub(1))
    }

    /// Dosyayı, onu son düzenleyen turdan önceki hâline döndürür.
    pub fn undo_last_turn(&self, path: &Path) -> Result<bool, String> {
        self.undo(path, turn_start)
    }

    /// Dosyayı verilen kayıttaki hâline döndürür; kayıt düşmüşse son turun öncesine.
    pub fn undo_to(&self, path: &Path, version: u64) -> Result<bool, String> {
        self.undo(path, |entries| entries.iter().position(|e| e.version_id == version).or_else(|| turn_start(entries)))
    }

    /// Son kaydın numarası.
    pub fn last_version(&self, path: &Path) -> Option<u64> {
        let map = self.snapshots.locked();
        map.get(&resolve_normalized_path(path)).or_else(|| map.get(path))?.last().map(|e| e.version_id)
    }

    /// Dosyanın verilen kayıttaki içeriği.
    pub fn content_at(&self, path: &Path, version: u64) -> Option<Vec<u8>> {
        let map = self.snapshots.locked();
        let entries = map.get(&resolve_normalized_path(path)).or_else(|| map.get(path))?;
        zstd::stream::decode_all(&entries.iter().find(|e| e.version_id == version)?.compressed[..]).ok()
    }

    pub(super) fn undo(&self, path: &Path, pick: impl Fn(&[SnapshotEntry]) -> Option<usize>) -> Result<bool, String> {
        if let Ok(meta) = fs::symlink_metadata(path)
            && meta.file_type().is_symlink()
        {
            return Err("Sembolik bağ (symlink) üzerine geri alma yapılamaz.".into());
        }
        let peeked = {
            let map = self.snapshots.locked();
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
            let mut map = self.snapshots.locked();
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
        Self::replace_unchanged(path, &raw, written)?;
        // Yalnızca disk yazımı başarıyla tamamlandıktan sonra ilgili version_id düşürülür.
        let mut map = self.snapshots.locked();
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

    /// Geçici dosyaya yazıp yerine taşır; bu sırada dosya değiştiyse dokunmaz.
    fn replace_unchanged(path: &Path, raw: &[u8], written: Option<u64>) -> Result<(), String> {
        use std::io::Write;
        use std::sync::atomic::AtomicU64;
        static UNDO_SEQ: AtomicU64 = AtomicU64::new(0);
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
            f.write_all(raw)?;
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
        Ok(())
    }

    /// Dosyanın, onu son düzenleyen turdan önceki içeriği.
    pub fn before_last_turn(&self, path: &Path) -> Option<Vec<u8>> {
        let map = self.snapshots.locked();
        let entries = map.get(&resolve_normalized_path(path)).or_else(|| map.get(path))?;
        let first = &entries[turn_start(entries)?].compressed;
        if first.is_empty() { None } else { zstd::stream::decode_all(&first[..]).ok() }
    }

    pub fn snapshot_count(&self, path: &Path) -> usize {
        let map = self.snapshots.locked();
        let norm = resolve_normalized_path(path);
        map.get(&norm)
            .or_else(|| map.get(path))
            .map(|v| v.len())
            .unwrap_or(0)
    }

    pub fn list_snapshots(&self) -> Vec<Value> {
        let map = self.snapshots.locked();
        let mut items: Vec<(i64, Value)> = map
            .iter()
            .filter_map(|(path, vers)| {
                let last_ts = vers.last()?.ts_ms;
                Some((
                    last_ts,
                    json!({
                        // Windows'un `\\?\` öneki ekranda gösterilmez; geri alma yolu yeniden çözer.
                        "path": path.to_string_lossy().trim_start_matches(r"\\?\"),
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

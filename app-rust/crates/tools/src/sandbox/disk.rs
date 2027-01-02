//! Geri alma kayıtlarını diske yazar ve okur.

use super::*;

/// Kayıtların diskteki eşi. Bellekteki liste asıldır; her değişiklikten sonra yalnız fark yazılır.
pub(super) struct HistoryDisk {
    pub(super) db: rusqlite::Connection,
    /// Diskteki kayıtlar: sürüm numarası ve yazılan içeriğin özeti.
    pub(super) stored: HashMap<u64, Option<u64>>,
}

impl HistoryDisk {
    pub(super) fn open(path: &Path) -> rusqlite::Result<(Self, SnapshotHistoryMap)> {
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

    pub(super) fn save(&mut self, map: &SnapshotHistoryMap) -> rusqlite::Result<()> {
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

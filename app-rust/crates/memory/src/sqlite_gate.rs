//! Merkezi SQLite yazma kapısı (`sqlite_gate`) ve WAL bağlantı yardımcıları.
//! Eşzamanlı iş parçacıklarının aynı DB dosyasına yazarken `SQLITE_BUSY`
//! almasını önlemek için yol bazlı kilitleme + WAL + `busy_timeout` uygular.

use minus_core::Locked as _;
use rusqlite::{Connection, ErrorCode, OpenFlags};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, SystemTime},
};

const MAX_GATE_CACHE_ENTRIES: usize = 128;
const BUSY_RETRY_ATTEMPTS: u32 = 6;

fn db_locks() -> &'static Mutex<HashMap<PathBuf, Arc<Mutex<()>>>> {
    static LOCKS: OnceLock<Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>> = OnceLock::new();
    LOCKS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn wal_ready_cache() -> &'static Mutex<HashMap<PathBuf, Option<SystemTime>>> {
    static WAL_READY: OnceLock<Mutex<HashMap<PathBuf, Option<SystemTime>>>> = OnceLock::new();
    WAL_READY.get_or_init(|| Mutex::new(HashMap::new()))
}

fn is_sqlite_busy(err: &rusqlite::Error) -> bool {
    matches!(
        err.sqlite_error_code(),
        Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked)
    )
}

fn busy_jitter_sleep(attempt: u32) {
    let nanos = u64::from(minus_core::since_epoch(SystemTime::now()).subsec_nanos());
    let jitter = nanos % 17;
    let backoff_ms = 8 + (attempt as u64) * 14 + jitter;
    std::thread::sleep(Duration::from_millis(backoff_ms));
}

fn canonical_key(path: &Path) -> PathBuf {
    if let Ok(c) = fs::canonicalize(path) {
        return c;
    }
    // En derin mevcut atayı kanonikleştirerek henüz oluşturulmamış DB yolları için de
    // eşzamanlı çağrılarda tekil ve tutarlı mutex anahtarı üret.
    let mut tail_parts: Vec<std::ffi::OsString> = Vec::new();
    let mut cur = path;
    while !cur.exists() {
        if let Some(name) = cur.file_name() {
            tail_parts.push(name.to_os_string());
        } else {
            break;
        }
        match cur.parent() {
            Some(p) if !p.as_os_str().is_empty() && p != cur => cur = p,
            _ => break,
        }
    }
    if cur.exists()
        && let Ok(mut base) = fs::canonicalize(cur)
    {
        for part in tail_parts.into_iter().rev() {
            base.push(part);
        }
        return base;
    }
    path.to_path_buf()
}

fn lock_for(path: &Path) -> Arc<Mutex<()>> {
    let key = canonical_key(path);
    let mut map = db_locks().locked();
    if map.len() >= MAX_GATE_CACHE_ENTRIES && !map.contains_key(&key) {
        map.retain(|_, v| Arc::strong_count(v) > 1);
        if map.len() >= MAX_GATE_CACHE_ENTRIES {
            map.retain(|p, v| Arc::strong_count(v) > 1 || p.exists());
        }
    }
    map.entry(key)
        .or_insert_with(|| Arc::new(Mutex::new(())))
        .clone()
}

/// WAL modu, `NORMAL` senkronizasyon, `5000 ms` busy_timeout ve `foreign_keys` ile
/// yazılabilir SQLite bağlantısı açar (gerekirse üst klasörü oluşturur).
/// `WAL_READY` önbelleği dosya oluşturma zamanı ve `PRAGMA journal_mode` ile doğrulanır;
/// dosya silinip yeniden oluşturulsa veya rollback-journal modunda geri yüklense bile WAL yeniden kurulur.
pub fn open_sqlite_wal(path: &Path) -> Result<Connection, rusqlite::Error> {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let conn = Connection::open(path)?;
    conn.busy_timeout(Duration::from_millis(5000))?;
    let key = canonical_key(path);
    let cur_created = fs::metadata(path).ok().and_then(|m| m.created().ok());

    let cached_sig_matches = {
        let map = wal_ready_cache().locked();
        map.get(&key).is_some_and(|sig| *sig == cur_created)
    };
    let is_wal = if cached_sig_matches {
        conn.query_row("PRAGMA journal_mode", [], |r| r.get::<_, String>(0))
            .map(|m| m.eq_ignore_ascii_case("wal"))
            .unwrap_or(false)
    } else {
        false
    };

    if !is_wal {
        let mut last_err = None;
        for attempt in 0..BUSY_RETRY_ATTEMPTS {
            match conn.execute_batch(
                "PRAGMA journal_mode = WAL;
                 PRAGMA wal_autocheckpoint = 1000;",
            ) {
                Ok(()) => {
                    last_err = None;
                    break;
                }
                Err(e) if is_sqlite_busy(&e) && attempt + 1 < BUSY_RETRY_ATTEMPTS => {
                    last_err = Some(e);
                    busy_jitter_sleep(attempt);
                }
                Err(e) => return Err(e),
            }
        }
        if let Some(e) = last_err {
            return Err(e);
        }
        let updated_created = fs::metadata(path).ok().and_then(|m| m.created().ok());
        let mut map = wal_ready_cache().locked();
        if map.len() >= MAX_GATE_CACHE_ENTRIES && !map.contains_key(&key) {
            map.retain(|p, _| p.exists());
            if map.len() >= MAX_GATE_CACHE_ENTRIES {
                map.clear();
            }
        }
        map.insert(key, updated_created);
    }

    conn.execute_batch(
        "PRAGMA synchronous = NORMAL;
         PRAGMA foreign_keys = ON;
         PRAGMA temp_store = MEMORY;
         PRAGMA cache_size = -8000;
         PRAGMA wal_autocheckpoint = 1000;",
    )?;
    Ok(conn)
}

/// Merkezi `sqlite_gate` üzerinden salt-okunur SQLite bağlantısı açar.
/// `busy_timeout`, `query_only = ON` ve `foreign_keys = ON` ayarlarını uygular.
pub fn open_sqlite_ro(path: &Path) -> Result<Connection, rusqlite::Error> {
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    let _ = conn.busy_timeout(Duration::from_millis(5000));
    let _ = conn.execute_batch(
        "PRAGMA query_only = ON;
         PRAGMA foreign_keys = ON;
         PRAGMA temp_store = MEMORY;
         PRAGMA cache_size = -4000;",
    );
    Ok(conn)
}

/// Dosyanın yazma kilidini, bağlantı açmadan, iş bitene dek tutar.
pub(crate) fn with_write_lock<T>(path: &Path, work: impl FnOnce() -> T) -> T {
    let gate = lock_for(path);
    let _guard = gate.locked();
    work()
}

/// Verilen veritabanı dosyası için yol bazlı yazma kilidini alıp WAL bağlantısıyla
/// işlemi güvenle çalıştırır.
pub fn with_db_write<T, F>(path: &Path, f: F) -> Result<T, String>
where
    F: FnOnce(&mut Connection) -> Result<T, rusqlite::Error>,
{
    let gate = lock_for(path);
    let _guard = gate.locked();
    let mut conn = open_sqlite_wal(path).map_err(|e| e.to_string())?;
    f(&mut conn).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;

    #[test]
    fn t2_p2_1_open_sqlite_ro_enforces_query_only_and_foreign_keys() {
        let tmp = std::env::temp_dir().join(format!(
            "minus_sqlite_ro_t2_p2_1_{}.db",
            std::process::id()
        ));
        let _ = fs::remove_file(&tmp);
        with_db_write(&tmp, |conn| {
            conn.execute_batch("CREATE TABLE t (id INTEGER PRIMARY KEY);")
        })
        .expect("db init");

        let ro = open_sqlite_ro(&tmp).expect("ro open");
        let fk: i64 = ro.query_row("PRAGMA foreign_keys", [], |r| r.get(0)).unwrap();
        let qo: i64 = ro.query_row("PRAGMA query_only", [], |r| r.get(0)).unwrap();
        assert_eq!(fk, 1, "foreign_keys ON olmalı");
        assert_eq!(qo, 1, "query_only ON olmalı");
        assert!(ro.execute("INSERT INTO t (id) VALUES (1)", []).is_err());
        drop(ro);
        let _ = fs::remove_file(&tmp);
        let _ = fs::remove_file(tmp.with_extension("db-wal"));
        let _ = fs::remove_file(tmp.with_extension("db-shm"));
    }

    #[test]
    fn t2_16_p2_1_sqlite_gate_caches_evict_above_cap() {
        let base = std::env::temp_dir().join(format!("minus_gate_evict_{}", std::process::id()));
        for i in 0..(MAX_GATE_CACHE_ENTRIES + 20) {
            let _ = lock_for(&base.join(format!("missing_{i}.db")));
        }
        let len = db_locks().lock().unwrap().len();
        assert!(
            len <= MAX_GATE_CACHE_ENTRIES + 1,
            "LOCKS haritası sınırı aşmamalı: {len}"
        );
    }

    #[test]
    fn parallel_writes_via_gate_zero_busy_errors() {
        let tmp = std::env::temp_dir().join(format!(
            "minus_sqlite_gate_test_{}.db",
            std::process::id()
        ));
        let _ = fs::remove_file(&tmp);

        with_db_write(&tmp, |conn| {
            conn.execute_batch("CREATE TABLE items (id INTEGER PRIMARY KEY, val TEXT NOT NULL);")
        })
        .expect("tablo oluşturulamadı");

        let mut handles = Vec::new();
        for t in 0..8 {
            let p = tmp.clone();
            handles.push(thread::spawn(move || {
                for i in 0..20 {
                    with_db_write(&p, |conn| {
                        conn.execute(
                            "INSERT INTO items (val) VALUES (?1)",
                            rusqlite::params![format!("t{t}-i{i}")],
                        )
                    })
                    .expect("paralel yazma hatası");
                }
            }));
        }
        for h in handles {
            h.join().expect("thread panic");
        }

        let count: i64 = with_db_write(&tmp, |conn| {
            conn.query_row("SELECT COUNT(*) FROM items", [], |r| r.get(0))
        })
        .expect("sayım hatası");
        assert_eq!(count, 160);

        let _ = fs::remove_file(&tmp);
        let _ = fs::remove_file(format!("{}-wal", tmp.display()));
        let _ = fs::remove_file(format!("{}-shm", tmp.display()));
    }

    #[test]
    fn wal_ready_recovers_after_delete_and_rollback_restore() {
        let tmp = std::env::temp_dir().join(format!(
            "minus_sqlite_wal_stale_{}.db",
            std::process::id()
        ));
        let _ = fs::remove_file(&tmp);
        let _ = fs::remove_file(format!("{}-wal", tmp.display()));
        let _ = fs::remove_file(format!("{}-shm", tmp.display()));

        with_db_write(&tmp, |conn| {
            conn.execute_batch("CREATE TABLE t (id INTEGER PRIMARY KEY);")
        })
        .unwrap();

        // Dosyayı sil ve aynı yola rollback-journal (DELETE) modunda yeni bir DB koy
        let _ = fs::remove_file(&tmp);
        let _ = fs::remove_file(format!("{}-wal", tmp.display()));
        let _ = fs::remove_file(format!("{}-shm", tmp.display()));
        {
            let raw = Connection::open(&tmp).unwrap();
            raw.execute_batch("PRAGMA journal_mode = DELETE; CREATE TABLE t (id INTEGER PRIMARY KEY);")
                .unwrap();
        }

        let (mode, auto_ckpt): (String, i64) = with_db_write(&tmp, |conn| {
            let m: String = conn.query_row("PRAGMA journal_mode", [], |r| r.get(0))?;
            let c: i64 = conn.query_row("PRAGMA wal_autocheckpoint", [], |r| r.get(0))?;
            Ok((m, c))
        })
        .unwrap();
        assert_eq!(mode.to_ascii_lowercase(), "wal");
        assert_eq!(auto_ckpt, 1000);

        let _ = fs::remove_file(&tmp);
        let _ = fs::remove_file(format!("{}-wal", tmp.display()));
        let _ = fs::remove_file(format!("{}-shm", tmp.display()));
    }

}

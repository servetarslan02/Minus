//! Merkezi SQLite yazma kapısı (`sqlite_gate`) ve WAL bağlantı yardımcıları.
//! Eşzamanlı iş parçacıklarının aynı DB dosyasına yazarken `SQLITE_BUSY`
//! almasını önlemek için yol bazlı kilitleme + WAL + `busy_timeout` uygular.

use rusqlite::Connection;
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
    time::Duration,
};

fn db_locks() -> &'static Mutex<HashMap<PathBuf, Arc<Mutex<()>>>> {
    static LOCKS: OnceLock<Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>> = OnceLock::new();
    LOCKS.get_or_init(|| Mutex::new(HashMap::new()))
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
    let mut map = db_locks().lock().unwrap_or_else(|e| e.into_inner());
    map.entry(key)
        .or_insert_with(|| Arc::new(Mutex::new(())))
        .clone()
}

/// WAL modu, `NORMAL` senkronizasyon, `5000 ms` busy_timeout ve `foreign_keys` ile
/// yazılabilir SQLite bağlantısı açar (gerekirse üst klasörü oluşturur).
/// `journal_mode = WAL` dosya başına yalnızca bir kez uygulanarak tekrarlı yazmalarda
/// gereksiz WAL kilidi ve disk overhead'i önlenir.
pub fn open_sqlite_wal(path: &Path) -> Result<Connection, rusqlite::Error> {
    use std::collections::HashSet;
    static WAL_READY: OnceLock<Mutex<HashSet<PathBuf>>> = OnceLock::new();

    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let conn = Connection::open(path)?;
    conn.busy_timeout(Duration::from_millis(5000))?;
    let key = canonical_key(path);
    let need_wal = {
        let set = WAL_READY
            .get_or_init(|| Mutex::new(HashSet::new()))
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        !set.contains(&key)
    };
    if need_wal {
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA foreign_keys = ON;
             PRAGMA temp_store = MEMORY;
             PRAGMA cache_size = -8000;
             PRAGMA wal_autocheckpoint = 1000;",
        )?;
        let mut set = WAL_READY
            .get_or_init(|| Mutex::new(HashSet::new()))
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        set.insert(key);
    } else {
        conn.execute_batch(
            "PRAGMA synchronous = NORMAL;
             PRAGMA foreign_keys = ON;
             PRAGMA temp_store = MEMORY;
             PRAGMA cache_size = -8000;",
        )?;
    }
    Ok(conn)
}

/// Verilen veritabanı dosyası için yol bazlı yazma kilidini alıp WAL bağlantısıyla
/// işlemi güvenle çalıştırır.
pub fn with_db_write<T, F>(path: &Path, f: F) -> Result<T, String>
where
    F: FnOnce(&mut Connection) -> Result<T, rusqlite::Error>,
{
    let gate = lock_for(path);
    let _guard = gate.lock().unwrap_or_else(|e| e.into_inner());
    let mut conn = open_sqlite_wal(path).map_err(|e| e.to_string())?;
    f(&mut conn).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;

    #[test]
    fn parallel_writes_via_gate_zero_busy_errors() {
        let tmp = std::env::temp_dir().join(format!(
            "jarvis_sqlite_gate_test_{}.db",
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
}

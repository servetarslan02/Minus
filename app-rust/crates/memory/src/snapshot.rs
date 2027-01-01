//! Veritabanlarının çalışırken alınan, doğrulanmış kopyaları ve geri yüklenmesi.

use crate::{open_sqlite_ro, sqlite_gate::with_write_lock, MAX_BACKUPS};
use minus_core::now_ms;
use rusqlite::{backup::Backup, Connection};
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    time::{Duration, UNIX_EPOCH},
};

const WEEKS_KEPT: usize = 4;
const WEEK_MS: i64 = 7 * 86_400_000;

/// Veritabanının `dest` dosyasına tutarlı kopyası. Yazanları bekletmez. Kopya sağlam değilse `dest` oluşmaz.
pub fn snapshot_db(db: &Path, dest: &Path) -> Result<u64, String> {
    let failed = |e: String| format!("{} kopyalanamadı: {e}", db.file_name().unwrap_or_default().to_string_lossy());
    let parent = dest.parent().ok_or_else(|| failed("hedef klasör yok".into()))?;
    fs::create_dir_all(parent).map_err(|e| failed(e.to_string()))?;
    let tmp = PathBuf::from(format!("{}.tmp", dest.display()));
    let _ = fs::remove_file(&tmp);
    let copied = || -> Result<u64, String> {
        let conn = open_sqlite_ro(db).map_err(|e| e.to_string())?;
        // Bağlantı zaten salt okunur; bu ayar kopya dosyasına yazmayı da engellerdi.
        conn.execute_batch("PRAGMA query_only = OFF;").map_err(|e| e.to_string())?;
        conn.execute("VACUUM INTO ?1", [tmp.to_string_lossy()]).map_err(|e| e.to_string())?;
        check_db(&tmp)?;
        let size = fs::metadata(&tmp).map_err(|e| e.to_string())?.len();
        minus_core::persist_file(&tmp, dest).map_err(|e| e.to_string())?;
        Ok(size)
    };
    copied().map_err(|e| {
        let _ = fs::remove_file(&tmp);
        failed(e)
    })
}

/// SQLite'ın bütünlük denetimi. `VACUUM INTO` kopyasının dizinleri yeniden kurulduğundan hızlı denetim yeter.
pub fn check_db(db: &Path) -> Result<(), String> {
    let conn = open_sqlite_ro(db).map_err(|e| e.to_string())?;
    // Sayfa sayfa okumak yerine dosya belleğe eşlenir; olmazsa denetim yalnızca yavaşlar.
    let _ = conn.query_row("PRAGMA mmap_size = 1073741824", [], |_| Ok(()));
    let report: String = conn.query_row("PRAGMA quick_check(1)", [], |r| r.get(0)).map_err(|e| e.to_string())?;
    if report == "ok" { Ok(()) } else { Err(format!("bütünlük denetimi: {report}")) }
}

/// `db` içeriğini `source` ile değiştirir. Dosya yerinde kalır; açık bağlantılar yeni içeriği görür, yarıda kalırsa eskisi
/// durur. Bozuk veritabanı önce `.bozuk-<zaman>` adıyla saklanır.
pub fn overwrite_db(db: &Path, source: &Path) -> Result<(), String> {
    with_write_lock(db, || {
        let from = open_sqlite_ro(source).map_err(|e| e.to_string())?;
        if let Some(parent) = db.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        if db.exists() && check_db(db).is_err() {
            let aside = format!("{}.bozuk-{}", db.display(), now_ms());
            for end in ["", "-wal", "-shm"] {
                let part = format!("{}{end}", db.display());
                if Path::new(&part).exists() {
                    fs::rename(&part, format!("{aside}{end}")).map_err(|e| format!("bozuk dosya kenara alınamadı: {e}"))?;
                }
            }
        }
        copy_pages(&from, db).map_err(|e| e.to_string())
    })
}

fn copy_pages(from: &Connection, db: &Path) -> rusqlite::Result<()> {
    let mut to = Connection::open(db)?;
    to.busy_timeout(Duration::from_secs(10))?;
    Backup::new(from, &mut to)?.run_to_completion(i32::MAX, Duration::from_millis(50), None)
}

/// Yedeklerden silinebilecekler: son `MAX_BACKUPS` kopya ve son haftaların en yenileri kalır.
pub fn outdated<T>(mut backups: Vec<(i64, T)>) -> Vec<T> {
    backups.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
    let mut weeks = HashSet::new();
    let mut old = Vec::new();
    for (index, (at, backup)) in backups.into_iter().enumerate() {
        let new_week = weeks.len() < WEEKS_KEPT && weeks.insert(at.div_euclid(WEEK_MS));
        if index >= MAX_BACKUPS && !new_week {
            old.push(backup);
        }
    }
    old
}

pub(crate) fn modified_ms(path: &Path) -> i64 {
    let modified = fs::metadata(path).and_then(|m| m.modified()).ok();
    modified.and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as i64)
}

/// `minus-memory-yedek-<zaman>.db` dosyaları ve eski sürümün `minus-memory-YYYYMMDD` klasörleri.
fn is_memory_backup(path: &Path, name: &str) -> bool {
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit() || b == b'-');
    let Some(rest) = name.strip_prefix("minus-memory-") else { return false };
    match rest.strip_prefix("yedek-") {
        Some(file) => path.is_file() && file.strip_suffix(".db").is_some_and(digits),
        None => path.is_dir() && rest.len() == 8 && digits(rest),
    }
}

/// Hafızanın tek başına yedeği. Her çağrı yeni dosya açar; aynı günün önceki yedeğinin üstüne yazmaz.
pub fn backup_memory_db(db_path: &Path, backup_dir: &Path) -> Result<String, String> {
    if !db_path.exists() {
        return Err("Hafıza veritabanı bulunamadı".into());
    }
    let dest = backup_dir.join(format!("minus-memory-yedek-{}-{}.db", now_ms(), crate::next_seq()));
    snapshot_db(db_path, &dest)?;
    let all = fs::read_dir(backup_dir).into_iter().flatten().flatten().map(|e| e.path());
    let ours = all.filter(|p| p.file_name().is_some_and(|n| is_memory_backup(p, &n.to_string_lossy()))).map(|p| (modified_ms(&p), p)).collect();
    for old in outdated(ours) {
        let _ = if old.is_dir() { fs::remove_dir_all(old) } else { fs::remove_file(old) };
    }
    Ok(dest.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::with_db_write;

    fn dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("minus_kopya_{name}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn rows(db: &Path) -> i64 {
        open_sqlite_ro(db).unwrap().query_row("SELECT count(*) FROM t", [], |r| r.get(0)).unwrap()
    }

    fn fill(db: &Path, count: i64) {
        with_db_write(db, |conn| {
            conn.execute_batch("CREATE TABLE IF NOT EXISTS t (x TEXT); PRAGMA user_version = 7;")?;
            (0..count).try_for_each(|i| conn.execute("INSERT INTO t VALUES (?1)", [format!("satır {i}")]).map(drop))
        })
        .unwrap();
    }

    #[test]
    fn a_snapshot_is_whole_and_does_not_wait_for_a_writer() {
        let dir = dir("yazan");
        let (db, copy) = (dir.join("a.db"), dir.join("yedek").join("a.db"));
        fill(&db, 50);
        with_db_write(&db, |conn| {
            let tx = conn.transaction()?;
            tx.execute("INSERT INTO t VALUES ('yarım')", [])?;
            // Yazma kilidi elde ve işlem açıkken kopya alınır; yarım satır görünmez.
            snapshot_db(&db, &copy).unwrap();
            tx.commit()
        })
        .unwrap();
        assert_eq!((rows(&copy), rows(&db)), (50, 51));
        let version: i64 = open_sqlite_ro(&copy).unwrap().query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        assert_eq!(version, 7);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_damaged_database_gives_an_error_and_no_file() {
        let dir = dir("bozuk");
        let db = dir.join("a.db");
        fill(&db, 3000);
        with_db_write(&db, |conn| conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))).unwrap();
        let mut bytes = fs::read(&db).unwrap();
        let middle = bytes.len() / 2;
        bytes[middle..middle + 8192].fill(0xAB);
        fs::write(&db, bytes).unwrap();
        let copy = dir.join("kopya.db");
        assert!(snapshot_db(&db, &copy).is_err());
        assert!(!copy.exists() && fs::read_dir(&dir).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().ends_with(".tmp")));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn restoring_replaces_the_content_under_open_connections_and_over_garbage() {
        let dir = dir("geri");
        let (db, copy) = (dir.join("a.db"), dir.join("kopya.db"));
        fill(&db, 5);
        snapshot_db(&db, &copy).unwrap();
        fill(&db, 20);
        let open = open_sqlite_ro(&db).unwrap();
        overwrite_db(&db, &copy).unwrap();
        assert_eq!(open.query_row("SELECT count(*) FROM t", [], |r| r.get::<_, i64>(0)).unwrap(), 5);
        drop(open);
        fill(&db, 1);
        assert_eq!(rows(&db), 6, "geri yüklenen veritabanına yazılabilmeli");

        let broken = dir.join("b.db");
        fs::write(&broken, b"veritabani degil ".repeat(500)).unwrap();
        overwrite_db(&broken, &copy).unwrap();
        assert_eq!(rows(&broken), 5);
        assert!(fs::read_dir(&dir).unwrap().flatten().any(|e| e.file_name().to_string_lossy().starts_with("b.db.bozuk-")), "bozuk dosya saklanır");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn recent_and_weekly_backups_are_kept() {
        let day = 86_400_000;
        let daily: Vec<(i64, i64)> = (0..60).map(|d| (60 * day + 20_000 * WEEK_MS - d * day, d)).collect();
        let old: HashSet<i64> = outdated(daily).into_iter().collect();
        let kept: Vec<i64> = (0..60).filter(|d| !old.contains(d)).collect();
        assert_eq!(kept[..4], [0, 1, 2, 3]);
        assert!(kept.len() >= 6 && *kept.last().unwrap() >= 18, "haftalık kopyalar da kalmalı: {kept:?}");
        assert!(outdated(vec![(1, ()), (2, ()), (3, ())]).is_empty());
    }

    #[test]
    fn a_second_backup_on_the_same_day_keeps_the_first() {
        let dir = dir("ayni_gun");
        let db = dir.join("m.db");
        fill(&db, 2);
        let first = backup_memory_db(&db, &dir.join("yedekler")).unwrap();
        with_db_write(&db, |conn| conn.execute("DELETE FROM t", [])).unwrap();
        let second = backup_memory_db(&db, &dir.join("yedekler")).unwrap();
        assert_eq!((rows(Path::new(&first)), rows(Path::new(&second))), (2, 0));
        let _ = fs::remove_dir_all(dir);
    }
}

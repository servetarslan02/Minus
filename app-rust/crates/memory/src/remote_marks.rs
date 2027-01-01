//! Uzaktaki bir cihazın mesaj yazdığı sohbetler. İşaretli sohbetin metni bilgisayarın sahibinin ağzından sayılmaz: o sohbette
//! tehlikeli araçlar onay ister, oradan hafıza öğrenilmez, başka sohbetler onu okumaz. İşaret mesajlarla aynı dosyada durur ki
//! yedekle, geri yüklemeyle ve dallandırmayla birlikte gitsin.

use crate::{open_sqlite_ro, sqlite_gate::with_db_write};
use rusqlite::{params, Connection, OptionalExtension};
use std::{collections::HashSet, path::Path};

const TABLE: &str = "CREATE TABLE IF NOT EXISTS remote_sessions (session_id TEXT PRIMARY KEY, device TEXT NOT NULL, marked_ms INTEGER NOT NULL)";

fn has_table(conn: &Connection) -> rusqlite::Result<bool> {
    Ok(conn.query_row("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'remote_sessions'", [], |_| Ok(())).optional()?.is_some())
}

/// Sohbeti son yazan cihazla işaretler. Hata dönerse mesaj da kabul edilmemeli.
pub fn mark(session_db: &Path, sid: &str, device: &str) -> Result<(), String> {
    with_db_write(session_db, |conn| {
        conn.execute_batch(TABLE)?;
        let now = minus_core::now_ms();
        // Silinen sohbetin süren turu onu yeniden oluşturabilir; işareti o yüzden bir gün daha kalır.
        conn.execute("DELETE FROM remote_sessions WHERE marked_ms < ?1 AND session_id NOT IN (SELECT id FROM sessions)", [now - 24 * 60 * 60 * 1000])?;
        conn.execute("INSERT OR REPLACE INTO remote_sessions VALUES (?1, ?2, ?3)", params![sid, device, now])?;
        Ok(())
    })
}

/// Kullanıcı bilgisayarda sohbete güvendiğini söyledi.
pub fn unmark(session_db: &Path, sid: &str) -> Result<bool, String> {
    with_db_write(session_db, |conn| {
        conn.execute_batch(TABLE)?;
        Ok(conn.execute("DELETE FROM remote_sessions WHERE session_id = ?1", [sid])? > 0)
    })
}

/// Dallanan sohbet kaynağının işaretini taşır.
pub fn copy_mark(conn: &Connection, from: &str, to: &str) -> rusqlite::Result<()> {
    if has_table(conn)? {
        conn.execute("INSERT OR REPLACE INTO remote_sessions SELECT ?2, device, marked_ms FROM remote_sessions WHERE session_id = ?1", [from, to])?;
    }
    Ok(())
}

fn read_marks(session_db: &Path) -> rusqlite::Result<Vec<(String, String)>> {
    let conn = open_sqlite_ro(session_db)?;
    if !has_table(&conn)? {
        return Ok(Vec::new());
    }
    conn.prepare("SELECT session_id, device FROM remote_sessions")?.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect()
}

/// İşaretli sohbetler ve son yazan cihazları. Dosya yoksa boştur; okunamıyorsa hata döner.
pub fn marks(session_db: &Path) -> Result<Vec<(String, String)>, String> {
    if !session_db.exists() {
        return Ok(Vec::new());
    }
    read_marks(session_db).map_err(|e| e.to_string())
}

/// Okunamayan dosyada her sohbet işaretli sayılır: kilitlenen iş onaya düşer, izinsiz geçmez.
pub fn is_marked(session_db: &Path, sid: &str) -> bool {
    if !session_db.exists() {
        return false;
    }
    let find = || -> rusqlite::Result<bool> {
        let conn = open_sqlite_ro(session_db)?;
        Ok(has_table(&conn)? && conn.query_row("SELECT 1 FROM remote_sessions WHERE session_id = ?1", [sid], |_| Ok(())).optional()?.is_some())
    };
    find().unwrap_or(true)
}

/// Başka sohbetlere ve belge aramasına gösterilmeyecek sohbetleri eler.
pub struct Hidden(Option<HashSet<String>>);

impl Hidden {
    pub fn load(session_db: &Path) -> Self {
        Self(marks(session_db).ok().map(|all| all.into_iter().map(|(sid, _)| sid).collect()))
    }

    pub fn contains(&self, sid: &str) -> bool {
        self.0.as_ref().is_none_or(|set| set.contains(sid))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mark_sticks_follows_forks_and_fails_closed() {
        let dir = std::env::temp_dir().join(format!("minus_marks_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("s.db");
        assert!(!is_marked(&db, "a") && marks(&db).unwrap().is_empty());
        with_db_write(&db, |c| c.execute_batch("CREATE TABLE sessions (id TEXT PRIMARY KEY); INSERT INTO sessions VALUES ('a'), ('b'), ('c');")).unwrap();
        assert!(!is_marked(&db, "a") && !Hidden::load(&db).contains("a"));
        with_db_write(&db, |c| copy_mark(c, "a", "b")).unwrap();
        mark(&db, "a", "tel").unwrap();
        mark(&db, "silinmis", "tel").unwrap();
        mark(&db, "a", "tablet").unwrap();
        assert!(is_marked(&db, "silinmis"), "yeni silinen sohbetin işareti durur");
        with_db_write(&db, |c| c.execute("UPDATE remote_sessions SET marked_ms = 5 WHERE session_id = 'silinmis'", [])).unwrap();
        mark(&db, "a", "tablet").unwrap();
        assert_eq!(marks(&db).unwrap(), [("a".to_string(), "tablet".to_string())]);
        with_db_write(&db, |c| copy_mark(c, "a", "b").and_then(|()| copy_mark(c, "c", "c"))).unwrap();
        assert!(is_marked(&db, "b") && !is_marked(&db, "c") && Hidden::load(&db).contains("b"));
        assert!(unmark(&db, "a").unwrap() && !unmark(&db, "a").unwrap() && !is_marked(&db, "a"));
        let broken = dir.join("bozuk.db");
        std::fs::write(&broken, "veritabanı değil, düz yazı; sqlite bunu açamaz".repeat(20)).unwrap();
        assert!(is_marked(&broken, "a") && Hidden::load(&broken).contains("a"), "okunamayan dosya izin sayılmaz");
        let _ = std::fs::remove_dir_all(dir);
    }
}

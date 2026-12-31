//! Sohbet sıkıştırma kayıtları.
//!
//! Sıkıştırma hiçbir mesajı silmez: `session_compactions` satırı, `first_kept_position` öncesindeki mesajların
//! modele `block` metniyle anlatılacağını söyler. Kullanıcı sohbetin tamamını görmeye devam eder.
//! `session_prunings` ise `before_position` öncesindeki uzun araç çıktılarının modele kısaltılmış gittiğini söyler.

use crate::table_exists;
use rusqlite::{params, Connection, OptionalExtension, Result};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Compaction {
    /// Modele olduğu gibi giden ilk mesajın `session_items.position` değeri.
    pub first_kept_position: i64,
    /// Önceki mesajların yerine geçen metin.
    pub block: String,
    pub created_at: String,
}

const TABLE: &str = "session_compactions";
const PRUNINGS: &str = "session_prunings";

pub fn save_pruning(conn: &Connection, sid: &str, before_position: i64) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS session_prunings (session_id TEXT NOT NULL, before_position INTEGER NOT NULL, PRIMARY KEY (session_id, before_position));",
    )?;
    conn.execute("INSERT OR IGNORE INTO session_prunings (session_id, before_position) VALUES (?1, ?2)", params![sid, before_position])?;
    Ok(())
}

/// Bu konumdan önceki uzun araç çıktıları budanmıştır.
pub fn pruned_before(conn: &Connection, sid: &str) -> Result<Option<i64>> {
    if !table_exists(conn, PRUNINGS) {
        return Ok(None);
    }
    conn.query_row("SELECT MAX(before_position) FROM session_prunings WHERE session_id = ?1", params![sid], |r| r.get(0))
}

pub fn save_compaction(conn: &Connection, sid: &str, first_kept_position: i64, block: &str) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS session_compactions (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            session_id TEXT NOT NULL,
            first_kept_position INTEGER NOT NULL,
            block TEXT NOT NULL,
            created_at TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_session_compactions_session ON session_compactions(session_id, first_kept_position);",
    )?;
    conn.execute(
        "INSERT INTO session_compactions (session_id, first_kept_position, block, created_at) VALUES (?1, ?2, ?3, strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))",
        params![sid, first_kept_position, block],
    )?;
    Ok(())
}

/// Sohbetin sıkıştırmaları, eskiden yeniye. Geçerli olan sonuncusudur.
pub fn list_compactions(conn: &Connection, sid: &str) -> Result<Vec<Compaction>> {
    if !table_exists(conn, TABLE) {
        return Ok(Vec::new());
    }
    conn.prepare("SELECT first_kept_position, block, created_at FROM session_compactions WHERE session_id = ?1 ORDER BY first_kept_position, id")?
        .query_map(params![sid], |r| Ok(Compaction { first_kept_position: r.get(0)?, block: r.get(1)?, created_at: r.get(2)? }))?
        .collect()
}

pub fn latest_compaction(conn: &Connection, sid: &str) -> Result<Option<Compaction>> {
    if !table_exists(conn, TABLE) {
        return Ok(None);
    }
    conn.query_row(
        "SELECT first_kept_position, block, created_at FROM session_compactions WHERE session_id = ?1 ORDER BY first_kept_position DESC, id DESC LIMIT 1",
        params![sid],
        |r| Ok(Compaction { first_kept_position: r.get(0)?, block: r.get(1)?, created_at: r.get(2)? }),
    )
    .optional()
}

/// `position` ve sonrası silindiğinde silinen mesajları anlatan özetleri ve budamaları da kaldırır; daha eskisi yeniden
/// geçerli olur.
pub fn drop_compactions_beyond(conn: &Connection, sid: &str, position: i64) -> Result<usize> {
    if table_exists(conn, PRUNINGS) {
        conn.execute("DELETE FROM session_prunings WHERE session_id = ?1 AND before_position > ?2", params![sid, position])?;
    }
    if !table_exists(conn, TABLE) {
        return Ok(0);
    }
    conn.execute("DELETE FROM session_compactions WHERE session_id = ?1 AND first_kept_position > ?2", params![sid, position])
}

pub fn delete_compactions(conn: &Connection, sid: &str) -> Result<usize> {
    if table_exists(conn, PRUNINGS) {
        conn.execute("DELETE FROM session_prunings WHERE session_id = ?1", params![sid])?;
    }
    if !table_exists(conn, TABLE) {
        return Ok(0);
    }
    conn.execute("DELETE FROM session_compactions WHERE session_id = ?1", params![sid])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compactions_follow_truncate_and_delete() -> Result<()> {
        let conn = Connection::open_in_memory()?;
        assert_eq!(latest_compaction(&conn, "s")?, None);
        assert_eq!(drop_compactions_beyond(&conn, "s", 0)?, 0);
        assert_eq!(delete_compactions(&conn, "s")?, 0);
        save_compaction(&conn, "s", 10, "ilk")?;
        save_compaction(&conn, "s", 30, "ikinci")?;
        save_compaction(&conn, "baska", 5, "x")?;
        let latest = |sid: &str| latest_compaction(&conn, sid).map(|c| c.map(|c| c.block));
        assert_eq!(latest("s")?.as_deref(), Some("ikinci"));
        assert_eq!(list_compactions(&conn, "s")?.len(), 2);
        drop_compactions_beyond(&conn, "s", 30)?;
        assert_eq!(latest("s")?.as_deref(), Some("ikinci"), "özet yalnızca 30 öncesini anlatır");
        drop_compactions_beyond(&conn, "s", 29)?;
        assert_eq!(latest("s")?.as_deref(), Some("ilk"));
        delete_compactions(&conn, "s")?;
        assert_eq!(latest("s")?, None);
        assert_eq!(latest("baska")?.as_deref(), Some("x"));
        Ok(())
    }

    #[test]
    fn prunings_follow_truncate_and_delete() -> Result<()> {
        let conn = Connection::open_in_memory()?;
        assert_eq!(pruned_before(&conn, "s")?, None);
        assert_eq!(drop_compactions_beyond(&conn, "s", 0)?, 0);
        for position in [10, 30, 30] {
            save_pruning(&conn, "s", position)?;
        }
        save_pruning(&conn, "baska", 5)?;
        assert_eq!(pruned_before(&conn, "s")?, Some(30));
        drop_compactions_beyond(&conn, "s", 29)?;
        assert_eq!(pruned_before(&conn, "s")?, Some(10));
        delete_compactions(&conn, "s")?;
        assert_eq!(pruned_before(&conn, "s")?, None);
        assert_eq!(pruned_before(&conn, "baska")?, Some(5));
        Ok(())
    }
}

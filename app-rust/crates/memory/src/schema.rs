//! Hafıza veritabanının tek şeması. Eski sürümler ilk açılışta bir kez buraya taşınır.

use crate::{normalize_tr_lower, open_sqlite_ro, table_exists, with_db_write};
use rusqlite::{params, Connection};
use std::path::Path;

const VERSION: i64 = 3;

const CREATE_ITEMS: &str = "CREATE TABLE IF NOT EXISTS memory_items (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    memory_type TEXT NOT NULL DEFAULT 'semantic',
    category TEXT NOT NULL DEFAULT 'genel',
    content TEXT NOT NULL,
    normalized_content TEXT NOT NULL DEFAULT '',
    keywords TEXT NOT NULL DEFAULT '',
    importance REAL NOT NULL DEFAULT 0.7,
    confidence REAL NOT NULL DEFAULT 0.8,
    status TEXT NOT NULL DEFAULT 'active',
    valid_from TEXT NOT NULL DEFAULT (datetime('now')),
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);";

/// Eski Python sürümünden kalan, hiçbir kodun kullanmadığı tablolar. Yalnızca boşsa kaldırılır.
const UNUSED_TABLES: &[&str] = &[
    "retrieval_logs", "query_cache", "memory_versions", "memory_relations", "entity_aliases", "entities", "procedures",
    "messages", "sessions",
];

pub(crate) fn column_names(conn: &Connection, table: &str) -> rusqlite::Result<Vec<String>> {
    conn.prepare(&format!("PRAGMA table_info({table})"))?.query_map([], |r| r.get(1))?.collect()
}

fn version(conn: &Connection) -> i64 {
    conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap_or(0)
}

/// Hafızayı okumak için açar; dosya yoksa ya da içinde hafıza tablosu yoksa `None`.
pub(crate) fn open_memory(db_path: &Path) -> Option<Connection> {
    if !db_path.exists() {
        return None;
    }
    let conn = open_sqlite_ro(db_path).ok()?;
    if version(&conn) >= VERSION {
        return table_exists(&conn, "memory_items").then_some(conn);
    }
    if !table_exists(&conn, "memory_items") && !table_exists(&conn, "memories") {
        return None;
    }
    drop(conn);
    if let Err(e) = with_db_write(db_path, prepare) {
        eprintln!("[minus-memory] şema taşınamadı ({}): {e}", db_path.display());
        return None;
    }
    open_sqlite_ro(db_path).ok()
}

/// Yazmadan önce şemayı hazırlar; güncelse hiçbir şey yapmaz.
pub(crate) fn prepare(conn: &mut Connection) -> rusqlite::Result<()> {
    if version(conn) >= VERSION && table_exists(conn, "memory_items") {
        return Ok(());
    }
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    migrate(&tx)?;
    tx.execute_batch(&format!("PRAGMA user_version = {VERSION};"))?;
    tx.commit()
}

fn migrate(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(CREATE_ITEMS)?;
    let columns = column_names(conn, "memory_items")?;
    for (name, definition) in [
        ("workspace", "TEXT NOT NULL DEFAULT ''"),
        ("access_count", "INTEGER NOT NULL DEFAULT 0"),
        ("last_accessed_at", "TEXT"),
        ("merged_into", "INTEGER"),
        ("verified", "INTEGER NOT NULL DEFAULT 0"),
    ] {
        if !columns.iter().any(|c| c == name) {
            conn.execute_batch(&format!("ALTER TABLE memory_items ADD COLUMN {name} {definition};"))?;
        }
    }
    // Vektörler artık modeline göre ayrı tabloda; bunlar tek modele bağlıydı ve arka planda yeniden üretilir.
    // Kalite puanı da her okumada hesaplanıyor.
    for name in ["embedding", "quality_score"] {
        if columns.iter().any(|c| c == name) {
            conn.execute_batch(&format!("ALTER TABLE memory_items DROP COLUMN {name};"))?;
        }
    }
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS memory_vectors (
            memory_id INTEGER NOT NULL,
            model TEXT NOT NULL,
            vector BLOB NOT NULL,
            PRIMARY KEY (memory_id, model)
         );
         CREATE INDEX IF NOT EXISTS idx_memory_items_status_norm ON memory_items(status, normalized_content);
         CREATE INDEX IF NOT EXISTS idx_memory_items_status_imp_id ON memory_items(status, importance DESC, id DESC);
         DROP TABLE IF EXISTS memory_items_fts;
         CREATE VIRTUAL TABLE memory_items_fts USING fts5(content, keywords, category, tokenize='unicode61');",
    )?;
    if table_exists(conn, "memories") {
        conn.execute_batch(
            "INSERT INTO memory_items (memory_type, content, normalized_content, category, keywords, importance, confidence, status, valid_from, created_at, updated_at)
             SELECT 'semantic', content, '', COALESCE(category, 'genel'), COALESCE(keywords, ''), COALESCE(importance, 0.5), 0.8, 'active', created_at, created_at, created_at
             FROM memories WHERE TRIM(COALESCE(content, '')) != '';
             DROP TABLE memories;",
        )?;
    }
    let mut rows = conn.prepare("SELECT id, content, COALESCE(keywords, ''), COALESCE(category, 'genel'), status FROM memory_items")?;
    let items: Vec<(i64, String, String, String, String)> =
        rows.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?.collect::<Result<_, _>>()?;
    for (id, content, keywords, category, status) in items {
        conn.execute("UPDATE memory_items SET normalized_content = ?1 WHERE id = ?2", params![normalize_tr_lower(content.trim()), id])?;
        if status == "active" {
            index_text(conn, id, &content, &keywords, &category)?;
        }
    }
    migrate_episodes(conn)?;
    for table in UNUSED_TABLES {
        if table_exists(conn, table)
            && conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get::<_, i64>(0))? == 0
        {
            conn.execute_batch(&format!("DROP TABLE {table};"))?;
        }
    }
    Ok(())
}

pub(crate) const CREATE_EPISODES: &str = "CREATE TABLE IF NOT EXISTS episodes (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    session_id TEXT NOT NULL DEFAULT '',
    title TEXT NOT NULL,
    summary TEXT NOT NULL,
    event_date TEXT NOT NULL DEFAULT (date('now')),
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);";

/// Eski `episodes` tablosu hep boş kalan `sessions` tablosuna bağlıydı; bu yüzden hiçbir özet yazılamıyordu.
fn migrate_episodes(conn: &Connection) -> rusqlite::Result<()> {
    if !table_exists(conn, "episodes") {
        return conn.execute_batch(CREATE_EPISODES);
    }
    let columns = column_names(conn, "episodes")?;
    let pick = |name: &str, fallback: &str| if columns.iter().any(|c| c == name) { format!("COALESCE({name}, {fallback})") } else { fallback.into() };
    let copy = format!(
        "INSERT INTO episodes (id, session_id, title, summary, event_date, created_at)
         SELECT id, {}, {}, {}, {}, {} FROM episodes_old;",
        pick("session_id", "''"),
        pick("title", "''"),
        pick("summary", "''"),
        pick("event_date", "date('now')"),
        pick("created_at", "datetime('now')")
    );
    conn.execute_batch(&format!(
        "ALTER TABLE episodes RENAME TO episodes_old;\n{CREATE_EPISODES}\n{copy}\nDROP TABLE episodes_old;"
    ))
}

/// Aramanın kelime dizini; Türkçe büyük/küçük harf farkı burada giderilir.
pub(crate) fn index_text(conn: &Connection, id: i64, content: &str, keywords: &str, category: &str) -> rusqlite::Result<()> {
    unindex_text(conn, id)?;
    conn.execute(
        "INSERT INTO memory_items_fts (rowid, content, keywords, category) VALUES (?1, ?2, ?3, ?4)",
        params![id, normalize_tr_lower(content), normalize_tr_lower(keywords), normalize_tr_lower(category)],
    )?;
    Ok(())
}

pub(crate) fn unindex_text(conn: &Connection, id: i64) -> rusqlite::Result<()> {
    conn.execute("DELETE FROM memory_items_fts WHERE rowid = ?1", params![id])?;
    Ok(())
}

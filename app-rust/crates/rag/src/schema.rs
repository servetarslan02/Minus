//! `rag.db` tabloları ve eski sürümden geçiş.

use crate::text;
use minus_memory::with_db_write;
use rusqlite::{params, Connection};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock, PoisonError},
};

const VERSION: i64 = 3;

/// Parçalama yöntemi değişince artar; eski yöntemle bölünmüş dosyalar ilk eşitlemede yeniden bölünür.
pub(crate) const CHUNKER: i64 = 2;

/// Tabloları kurar ya da yükseltir; dosya başına bir kez iş yapar.
pub(crate) fn prepare(path: &Path) -> Result<(), String> {
    static READY: OnceLock<Mutex<HashSet<PathBuf>>> = OnceLock::new();
    let ready = READY.get_or_init(Default::default);
    if std::fs::metadata(path).is_ok_and(|m| m.len() > 0) && ready.lock().unwrap_or_else(PoisonError::into_inner).contains(path) {
        return Ok(());
    }
    let upgraded = upgrade_file(path).or_else(|e| {
        // Dosyanın başı bozuksa hiçbir bölümü açılamaz. Kenara alınır; klasörler yeni dosyaya yeniden eşitlenir.
        if !e.contains("not a database") {
            return Err(e);
        }
        set_aside(path).map_err(|moved| format!("{e}; kenara da alınamadı: {moved}"))?;
        upgrade_file(path)
    });
    upgraded.map_err(|e| format!("Belge veritabanı açılamadı: {e}"))?;
    ready.lock().unwrap_or_else(PoisonError::into_inner).insert(path.to_path_buf());
    Ok(())
}

fn upgrade_file(path: &Path) -> Result<(), String> {
    with_db_write(path, |conn| {
        let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if version < VERSION {
            if version < 2 {
                keep_copy(conn, path)?;
            }
            let tx = conn.transaction()?;
            if version < 2 {
                upgrade(&tx)?;
            }
            index_words(&tx)?;
            tx.commit()?;
        }
        Ok(())
    })
}

fn set_aside(path: &Path) -> std::io::Result<()> {
    let name = path.with_file_name(format!("rag-bozuk-{}.db", minus_core::now_ms()));
    eprintln!("[minus-rag] {} bozuk; {} adıyla saklandı", path.display(), name.display());
    for end in ["-wal", "-shm"] {
        let side = PathBuf::from(format!("{}{end}", path.display()));
        if side.exists() {
            std::fs::rename(&side, format!("{}{end}", name.display()))?;
        }
    }
    std::fs::rename(path, name)
}

fn has_table(conn: &Connection, name: &str) -> rusqlite::Result<bool> {
    conn.query_row("SELECT count(*) > 0 FROM sqlite_master WHERE name = ?1", [name], |r| r.get(0))
}

/// Önceki Minus sürümü yeni tabloları okuyamaz; ona dönülürse bu kopya geri konabilir.
fn keep_copy(conn: &Connection, path: &Path) -> rusqlite::Result<()> {
    let copy = path.with_file_name("rag-v1.db");
    if !has_table(conn, "chunks")? || copy.exists() {
        return Ok(());
    }
    conn.execute("VACUUM INTO ?1", [copy.to_string_lossy()]).map(|_| ())
}

fn upgrade(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS documents (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            path TEXT NOT NULL UNIQUE,
            source_kind TEXT NOT NULL DEFAULT 'file',
            content_hash TEXT NOT NULL,
            mtime_ms INTEGER NOT NULL DEFAULT 0,
            updated_at_ms INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS chunks (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            doc_id INTEGER NOT NULL REFERENCES documents(id) ON DELETE CASCADE,
            chunk_index INTEGER NOT NULL,
            content TEXT NOT NULL,
            embedding BLOB NOT NULL
        );
        CREATE TABLE IF NOT EXISTS sync_roots (
            path TEXT PRIMARY KEY,
            enabled INTEGER NOT NULL DEFAULT 1,
            last_sync_ms INTEGER NOT NULL DEFAULT 0
        );
        CREATE INDEX IF NOT EXISTS idx_chunks_doc ON chunks(doc_id);
        ALTER TABLE documents ADD COLUMN size_bytes INTEGER NOT NULL DEFAULT -1;
        ALTER TABLE documents ADD COLUMN chunker INTEGER NOT NULL DEFAULT 0;
        ALTER TABLE chunks ADD COLUMN heading TEXT NOT NULL DEFAULT '';
        -- Vektörü üreten model; vektörü olmayan parçada boş.
        ALTER TABLE chunks ADD COLUMN model TEXT NOT NULL DEFAULT '';
        -- Eski vektörlerin hangi modelden geldiği bilinmiyor; karşılaştırılamaz, yeniden üretilir.
        UPDATE chunks SET embedding = X'';
        CREATE INDEX idx_chunks_model ON chunks(model, id);
        DROP TABLE IF EXISTS chunks_fts;
        DROP TABLE IF EXISTS doc_embed_sig;
        CREATE VIRTUAL TABLE chunk_words USING fts5(words, stems, title, content='', contentless_delete=1, tokenize='unicode61 remove_diacritics 0');
        -- Her değişiklikte artar; bellekteki vektörler bununla tazelenir.
        CREATE TABLE revision (n INTEGER NOT NULL);
        INSERT INTO revision VALUES (1);
        -- Aynı dosya hem `C:\\x` hem `\\\\?\\C:\\x` adıyla kayıtlı olabiliyordu.
        UPDATE OR IGNORE documents SET path = substr(path, 5) WHERE path LIKE '\\\\?\\_:\\%';
        DELETE FROM chunks WHERE doc_id IN (SELECT id FROM documents WHERE path LIKE '\\\\?\\_:\\%');
        DELETE FROM documents WHERE path LIKE '\\\\?\\_:\\%';
        DELETE FROM chunks WHERE doc_id NOT IN (SELECT id FROM documents);
        UPDATE OR IGNORE sync_roots SET path = substr(path, 5) WHERE path LIKE '\\\\?\\_:\\%';
        DELETE FROM sync_roots WHERE path LIKE '\\\\?\\_:\\%';
        -- Tek tek eklenen dosyaların türü uzantısıydı; silinen dosya bu yüzden aramada kalıyordu.
        UPDATE documents SET source_kind = 'file' WHERE source_kind NOT IN ('file', 'api', 'agent', 'web', 'conversation');",
    )
}

/// Arama dizinini parçaların metninden baştan kurar; `text::words` değişince sürüm artar ve eski kayıtlar da yeni sözcüklerle aranır.
fn index_words(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute("DELETE FROM chunk_words", [])?;
    let mut read = conn.prepare("SELECT c.id, c.content, d.path, c.heading FROM chunks c JOIN documents d ON d.id = c.doc_id")?;
    let mut rows = read.query([])?;
    while let Some(row) = rows.next()? {
        add_words(conn, row.get(0)?, row.get_ref(1)?.as_str()?, row.get_ref(2)?.as_str()?, row.get_ref(3)?.as_str()?)?;
    }
    conn.execute_batch(&format!("PRAGMA user_version = {VERSION};"))
}

/// Parçanın sözcüklerini arama dizinine yazar.
pub(crate) fn add_words(conn: &Connection, chunk_id: i64, content: &str, path: &str, heading: &str) -> rusqlite::Result<()> {
    let words = text::words(content);
    let stems: Vec<&str> = words.iter().map(|w| text::stem(w)).collect();
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let title = text::words(&format!("{name} {heading}"));
    let title: Vec<&str> = title.iter().map(String::as_str).chain(title.iter().map(|w| text::stem(w))).collect();
    conn.prepare_cached("INSERT INTO chunk_words (rowid, words, stems, title) VALUES (?1, ?2, ?3, ?4)")?
        .execute(params![chunk_id, words.join(" "), stems.join(" "), title.join(" ")])
        .map(|_| ())
}

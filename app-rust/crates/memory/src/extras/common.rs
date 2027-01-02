//! Kütüphane kayıtları için ortak metin ve satır işlemleri.

use super::*;

pub const MAX_TEMPLATE_TITLE_CHARS: usize = 200;

pub const MAX_TEMPLATE_CATEGORY_CHARS: usize = 64;

pub const MAX_TEMPLATE_CONTENT_CHARS: usize = 64_000;

pub const MAX_CHARACTER_NAME_CHARS: usize = 120;

pub const MAX_CHARACTER_SYSTEM_PROMPT_CHARS: usize = 32_000;

pub const MAX_CHARACTER_FIRST_MSG_CHARS: usize = 16_000;

pub const MAX_CHARACTER_TAGS_CHARS: usize = 512;

/// Başlık gibi kısa alanlar: tek satıra iner, uzunu kırpılır.
pub(super) fn clip_single_line(s: &str, max_chars: usize) -> String {
    let cleaned: String = s
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() <= max_chars {
        collapsed
    } else {
        collapsed.chars().take(max_chars).collect::<String>().trim_end().to_string()
    }
}

/// Uzun metin alanları sessizce kırpılmaz: kullanıcı sonunun kaybolduğunu fark etmezdi.
pub(super) fn bounded_text(what: &str, s: &str, max_chars: usize) -> Result<String, String> {
    let cleaned: String = s
        .chars()
        .filter(|&c| !c.is_control() || matches!(c, '\n' | '\r' | '\t'))
        .collect();
    let text = cleaned.trim();
    let length = text.chars().count();
    if length > max_chars {
        return Err(format!("{what} en fazla {max_chars} karakter olabilir ({length} karakter verildi)."));
    }
    Ok(text.to_string())
}

/// Tablodaki satırlar. Dosya ya da tablo henüz yoksa liste boştur; okunamıyorsa hata döner ki kayıtlar silinmiş sanılmasın.
pub(super) fn read_rows<T>(db_path: &Path, table: &str, sql: &str, row: impl Fn(&rusqlite::Row) -> rusqlite::Result<T>) -> Result<Vec<T>, String> {
    if !db_path.exists() {
        return Ok(Vec::new());
    }
    let failed = |e: rusqlite::Error| format!("{} okunamadı: {e}", db_path.file_name().unwrap_or_default().to_string_lossy());
    let conn = open_sqlite_ro(db_path).map_err(failed)?;
    conn.query_row("SELECT count(*) FROM sqlite_master", [], |r| r.get::<_, i64>(0)).map_err(failed)?;
    if !crate::table_exists(&conn, table) {
        return Ok(Vec::new());
    }
    let mut stmt = conn.prepare(sql).map_err(failed)?;
    stmt.query_map([], |r| row(r)).and_then(Iterator::collect).map_err(failed)
}

pub(super) fn delete_row(db_path: &Path, table: &str, id: i64) -> Result<usize, String> {
    if id <= 0 || !db_path.exists() {
        return Ok(0);
    }
    with_db_write(db_path, |conn| {
        if crate::table_exists(conn, table) {
            conn.execute(&format!("DELETE FROM {table} WHERE id = ?1"), params![id])
        } else {
            Ok(0)
        }
    })
}

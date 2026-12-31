pub mod extras;
pub mod sqlite_gate;
pub use extras::{
    build_skill_catalog, episodic_run_to_skill, list_episodic_runs, list_skill_catalog_entries,
    recall_similar_episodic_run, record_episodic_run, resolve_skill_mentions, CharacterCard,
    CharacterStore, LibraryStore,
};
pub use sqlite_gate::{open_sqlite_wal, with_db_write};
pub use context::normalize_workspace_key;

use rusqlite::{params, Connection};
use serde_json::{json, Map, Value};
use std::{
    fs,
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

/// `yedek.py` kuralı: en fazla 4 haftalık/tarihli yedek klasörü tutulur.
pub const MAX_BACKUPS: usize = 4;
/// `global_ozet.py` / `hooks_bridge.py` kuralı: Büyük Özet bağlam bütçesi (karakter).
pub const GLOBAL_SUMMARY_MAX_CHARS: usize = 1800;
/// `hooks_bridge.py` kuralı: oturum başlangıcında en fazla 6 aktif çekirdek hafıza, her biri 100 karakter.
pub const SESSION_START_MEMORY_LIMIT: usize = 6;
pub const SESSION_START_MEMORY_MAX_CHARS: usize = 100;

/// Dış bağımlılık olmadan Unix saniyeden `YYYYMMDD` tarih etiketi üretir.
pub(crate) fn ymd_from_unix_secs(secs: i64) -> String {
    let z = secs.div_euclid(86_400) + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}{m:02}{d:02}")
}

pub(crate) fn today_ymd() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    ymd_from_unix_secs(secs)
}

pub(crate) fn table_exists(conn: &Connection, table: &str) -> bool {
    conn.query_row(
        "SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1 LIMIT 1",
        params![table],
        |_| Ok(true),
    )
    .unwrap_or(false)
}

pub(crate) fn truncate_chars(s: &str, max_chars: usize) -> (String, bool) {
    let mut chars = s.chars();
    let out: String = chars.by_ref().take(max_chars).collect();
    let truncated = chars.next().is_some();
    (out, truncated)
}

/// Türkçe `İ`/`I`/`ı`/`i` ve İngilizce `I`/`i` harflerini hem arama hem tekilleştirmede
/// tutarlı eşleşecek şekilde küçük harfe indirger.
pub fn normalize_tr_lower(s: &str) -> String {
    s.to_lowercase().replace('\u{0307}', "").replace('ı', "i")
}

pub(crate) fn merge_keywords_tr(a: &str, b: &str) -> String {
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut out: Vec<String> = Vec::new();
    for raw in a.split(',').chain(b.split(',')) {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let key = normalize_tr_lower(trimmed);
        if seen.insert(key) {
            out.push(trimmed.to_string());
        }
    }
    out.join(", ")
}

pub use sqlite_gate::open_sqlite_ro;

type WebMetricsCacheEntry = (Option<SystemTime>, u64, Map<String, Value>);

fn web_metrics_cache() -> &'static std::sync::Mutex<std::collections::HashMap<std::path::PathBuf, WebMetricsCacheEntry>> {
    static CACHE: std::sync::OnceLock<
        std::sync::Mutex<std::collections::HashMap<std::path::PathBuf, WebMetricsCacheEntry>>,
    > = std::sync::OnceLock::new();
    CACHE.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

pub fn load_web_metrics(path: &Path) -> Map<String, Value> {
    let meta_sig = fs::metadata(path)
        .ok()
        .map(|m| (m.modified().ok(), m.len()));
    let Some((mtime, len)) = meta_sig else {
        if let Ok(mut g) = web_metrics_cache().lock() {
            g.remove(path);
        }
        return Map::new();
    };
    if let Ok(g) = web_metrics_cache().lock()
        && let Some((c_mtime, c_len, c_map)) = g.get(path)
        && *c_mtime == mtime
        && *c_len == len
    {
        return c_map.clone();
    }
    let map = fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();
    if let Ok(mut g) = web_metrics_cache().lock() {
        if g.len() >= 16 && !g.contains_key(path) {
            g.clear();
        }
        g.insert(path.to_path_buf(), (mtime, len, map.clone()));
    }
    map
}

#[cfg(windows)]
pub(crate) fn atomic_replace_file(src: &Path, dst: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    const MOVEFILE_REPLACE_EXISTING: u32 = 0x1;
    const MOVEFILE_WRITE_THROUGH: u32 = 0x8;
    const ERROR_ACCESS_DENIED: i32 = 5;
    const ERROR_SHARING_VIOLATION: i32 = 32;
    unsafe extern "system" {
        fn MoveFileExW(lp_existing_file_name: *const u16, lp_new_file_name: *const u16, dw_flags: u32) -> i32;
    }
    let src_w: Vec<u16> = src.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    let dst_w: Vec<u16> = dst.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    for attempt in 0..6u64 {
        let ok = unsafe {
            MoveFileExW(
                src_w.as_ptr(),
                dst_w.as_ptr(),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            ) != 0
        };
        if ok {
            return Ok(());
        }
        let err = std::io::Error::last_os_error();
        let code = err.raw_os_error().unwrap_or(0);
        if (code == ERROR_SHARING_VIOLATION || code == ERROR_ACCESS_DENIED) && attempt < 5 {
            std::thread::sleep(std::time::Duration::from_millis(5 + attempt * 5));
            continue;
        }
        return Err(err);
    }
    Err(std::io::Error::last_os_error())
}

#[cfg(not(windows))]
pub(crate) fn atomic_replace_file(src: &Path, dst: &Path) -> std::io::Result<()> {
    fs::rename(src, dst)
}

pub(crate) fn sync_file_path(path: &Path) -> std::io::Result<()> {
    fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)?
        .sync_all()
}

pub(crate) fn atomic_write_file(dst: &Path, data: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    use std::sync::atomic::{AtomicU64, Ordering};
    static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

    if let Some(parent) = dst.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    let parent = dst.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| Path::new("."));
    let fname = dst.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = parent.join(format!(".{fname}.{}.{seq}.tmp", std::process::id()));

    let write_res = (|| -> std::io::Result<()> {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(data)?;
        f.sync_all()?;
        Ok(())
    })();
    if let Err(e) = write_res {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    if let Err(e) = atomic_replace_file(&tmp, dst) {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(())
}

pub fn save_web_metrics(path: &Path, map: &Map<String, Value>) {
    let Ok(s) = serde_json::to_string(&Value::Object(map.clone())) else {
        return;
    };
    if atomic_write_file(path, s.as_bytes()).is_err() {
        return;
    }
    if let Ok(meta) = fs::metadata(path)
        && let Ok(mut g) = web_metrics_cache().lock()
    {
        if g.len() >= 16 && !g.contains_key(path) {
            g.clear();
        }
        g.insert(
            path.to_path_buf(),
            (meta.modified().ok(), meta.len(), map.clone()),
        );
    }
}

const MEMORY_SCHEMA_VERSION: i64 = 2;

pub(crate) fn ensure_memory_schema_migrated(conn: &Connection) {
    if !table_exists(conn, "memory_items") {
        return;
    }
    let uv: i64 = conn
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap_or(0);
    if uv >= MEMORY_SCHEMA_VERSION {
        return;
    }
    let cols: Vec<String> = conn
        .prepare("PRAGMA table_info(memory_items)")
        .ok()
        .and_then(|mut stmt| {
            stmt.query_map([], |r| r.get::<_, String>(1))
                .ok()
                .map(|rows| rows.flatten().collect())
        })
        .unwrap_or_default();
    if !cols.iter().any(|n| n == "workspace") {
        let _ = conn.execute_batch("ALTER TABLE memory_items ADD COLUMN workspace TEXT NOT NULL DEFAULT '';");
    }
    if !cols.iter().any(|n| n == "access_count") {
        let _ = conn.execute_batch("ALTER TABLE memory_items ADD COLUMN access_count INTEGER NOT NULL DEFAULT 0;");
    }
    if !cols.iter().any(|n| n == "last_accessed_at") {
        let _ = conn.execute_batch("ALTER TABLE memory_items ADD COLUMN last_accessed_at TEXT;");
    }
    let _ = conn.execute_batch(
        "CREATE INDEX IF NOT EXISTS idx_memory_items_status_norm ON memory_items(status, normalized_content);
         CREATE INDEX IF NOT EXISTS idx_memory_items_status_imp_id ON memory_items(status, importance DESC, id DESC);",
    );
    backfill_memory_fts_table(conn);
    let _ = conn.execute_batch(&format!("PRAGMA user_version = {MEMORY_SCHEMA_VERSION};"));
}

fn backfill_memory_fts_table(conn: &Connection) {
    if !table_exists(conn, "memory_items") {
        return;
    }
    // Eski Python şemalı memory_items_fts (folded_text vb.) varsa yeni Rust şemasına otomatik göç et.
    if table_exists(conn, "memory_items_fts") {
        let has_norm_content = conn
            .prepare("PRAGMA table_info(memory_items_fts)")
            .ok()
            .map(|mut st| {
                st.query_map([], |r| r.get::<_, String>(1))
                    .ok()
                    .map(|rs| rs.flatten().any(|c| c == "norm_content"))
                    .unwrap_or(false)
            })
            .unwrap_or(false);
        if !has_norm_content {
            let _ = conn.execute("DROP TABLE IF EXISTS memory_items_fts", []);
        }
    }
    let created = conn
        .execute_batch(
            "CREATE VIRTUAL TABLE IF NOT EXISTS memory_items_fts USING fts5(
                norm_content,
                norm_keywords,
                norm_category,
                tokenize='unicode61'
            );",
        )
        .is_ok();
    if !created {
        return;
    }
    // Tek seferlik FTS5 doldurma/temizleme (PRAGMA user_version göçü sırasında çalışır)
    let _ = conn.execute(
        "DELETE FROM memory_items_fts WHERE rowid NOT IN (SELECT id FROM memory_items WHERE status = 'active')",
        [],
    );
    if let Ok(mut stmt) = conn.prepare(
        "SELECT id, COALESCE(content, ''), COALESCE(keywords, ''), COALESCE(category, 'genel')
         FROM memory_items
         WHERE status = 'active'
           AND id NOT IN (SELECT rowid FROM memory_items_fts)",
    ) && let Ok(rows) = stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
        ))
    }) {
        for (id, c, kw, cat) in rows.flatten() {
            let _ = sync_memory_fts_row(conn, id, &c, &kw, &cat);
        }
    }
}

pub(crate) fn sync_memory_fts_row(
    conn: &Connection,
    id: i64,
    content: &str,
    keywords: &str,
    category: &str,
) -> Result<(), rusqlite::Error> {
    if !table_exists(conn, "memory_items_fts") {
        return Ok(());
    }
    conn.execute("DELETE FROM memory_items_fts WHERE rowid = ?1", params![id])?;
    conn.execute(
        "INSERT INTO memory_items_fts (rowid, norm_content, norm_keywords, norm_category) VALUES (?1, ?2, ?3, ?4)",
        params![
            id,
            normalize_tr_lower(content),
            normalize_tr_lower(keywords),
            normalize_tr_lower(category)
        ],
    )?;
    Ok(())
}

pub(crate) fn delete_memory_fts_row(conn: &Connection, id: i64) -> Result<(), rusqlite::Error> {
    if table_exists(conn, "memory_items_fts") {
        conn.execute("DELETE FROM memory_items_fts WHERE rowid = ?1", params![id])?;
    }
    Ok(())
}

/// Bağlama enjekte edilen aktif hafıza kayıtlarının erişim sayacını ve son erişim zamanını
/// tek bir SQLite transaction içinde atomik olarak günceller (FTS5 taraması yapmaz).
pub fn touch_memory_access(db_path: &Path, ids: &[i64]) {
    if ids.is_empty() || !db_path.exists() {
        return;
    }
    let _ = with_db_write(db_path, |conn| {
        if !table_exists(conn, "memory_items") {
            return Ok(());
        }
        ensure_memory_schema_migrated(conn);
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        {
            let mut stmt = tx.prepare(
                "UPDATE memory_items SET access_count = COALESCE(access_count, 0) + 1, last_accessed_at = datetime('now') WHERE id = ?1",
            )?;
            for &id in ids {
                stmt.execute(params![id])?;
            }
        }
        tx.commit()?;
        Ok(())
    });
}

pub fn list_memories(db_path: &Path, search: &str, category: &str, limit: usize) -> Vec<Value> {
    list_memories_scoped(db_path, search, category, "", limit)
}

pub fn list_memories_scoped(
    db_path: &Path,
    search: &str,
    category: &str,
    workspace: &str,
    limit: usize,
) -> Vec<Value> {
    let ws_norm = normalize_workspace_key(workspace);
    let s_low = normalize_tr_lower(search);
    let mut items = Vec::new();
    if !db_path.exists() || limit == 0 {
        return items;
    }
    if let Ok(conn) = open_sqlite_ro(db_path) {
        let use_items = table_exists(&conn, "memory_items");
        let cat_norm = normalize_tr_lower(category.trim());
        let has_cat = !cat_norm.is_empty();
        let scan_limit: i64 = if s_low.is_empty() && ws_norm.is_empty() && !has_cat {
            limit as i64
        } else {
            (limit.saturating_mul(50)).max(5000) as i64
        };
        let cols: Vec<String> = if use_items {
            conn.prepare("PRAGMA table_info(memory_items)")
                .ok()
                .and_then(|mut s| {
                    s.query_map([], |r| r.get::<_, String>(1))
                        .ok()
                        .map(|rows| rows.flatten().collect())
                })
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let has_ws_col = cols.iter().any(|n| n == "workspace");
        let has_acc_col = cols.iter().any(|n| n == "access_count");
        let has_last_acc = cols.iter().any(|n| n == "last_accessed_at");
        let has_emb_col = cols.iter().any(|n| n == "embedding");
        let has_upd_col = cols.iter().any(|n| n == "updated_at");
        let sql = if use_items {
            let ws_sel = if has_ws_col { "COALESCE(workspace, '')" } else { "''" };
            let acc_sel = if has_acc_col { "COALESCE(access_count, 0)" } else { "0" };
            let la_sel = if has_last_acc { "COALESCE(last_accessed_at, '')" } else { "''" };
            let emb_sel = if has_emb_col { "CASE WHEN embedding IS NOT NULL AND length(embedding) > 0 THEN 1 ELSE 0 END" } else { "0" };
            let upd_sel = if has_upd_col { "COALESCE(updated_at, created_at, '')" } else { "COALESCE(created_at, '')" };
            format!(
                "SELECT id, content, category, keywords, importance, created_at, memory_type, status, {ws_sel}, {acc_sel}, {la_sel}, {emb_sel}, {upd_sel} \
                 FROM memory_items WHERE status = 'active' ORDER BY importance DESC, id DESC LIMIT ?1"
            )
        } else if table_exists(&conn, "memories") {
            "SELECT id, content, category, keywords, importance, created_at, 'semantic', 'active', '', 0, '', 0, created_at FROM memories ORDER BY id DESC LIMIT ?1".to_string()
        } else {
            return items;
        };

        if let Ok(mut stmt) = conn.prepare(&sql) {
            let map_row = |r: &rusqlite::Row<'_>| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1).unwrap_or_default(),
                    r.get::<_, String>(2).unwrap_or_else(|_| "genel".into()),
                    r.get::<_, String>(3).unwrap_or_default(),
                    r.get::<_, f64>(4).unwrap_or(0.5),
                    r.get::<_, String>(5).unwrap_or_default(),
                    r.get::<_, String>(6).unwrap_or_else(|_| "semantic".into()),
                    r.get::<_, String>(7).unwrap_or_else(|_| "active".into()),
                    r.get::<_, String>(8).unwrap_or_default(),
                    r.get::<_, i64>(9).unwrap_or(0),
                    r.get::<_, String>(10).unwrap_or_default(),
                    r.get::<_, i64>(11).unwrap_or(0) > 0,
                    r.get::<_, String>(12).unwrap_or_default(),
                ))
            };
            let rows_res = stmt.query_map(params![scan_limit], map_row);
            let mut ws_matched: Vec<Value> = Vec::new();
            let mut global_matched: Vec<Value> = Vec::new();
            if let Ok(rows) = rows_res {
                for (id, content, cat, keywords, importance, created_at, memory_type, status, row_ws, access_count, last_accessed_at, has_embedding, updated_at) in
                    rows.flatten()
                {
                    if has_cat && normalize_tr_lower(cat.trim()) != cat_norm {
                        continue;
                    }
                    if !s_low.is_empty()
                        && !normalize_tr_lower(&content).contains(&s_low)
                        && !normalize_tr_lower(&keywords).contains(&s_low)
                    {
                        continue;
                    }
                    let row_ws_norm = normalize_workspace_key(&row_ws);
                    if !ws_norm.is_empty() && !row_ws_norm.is_empty() && row_ws_norm != ws_norm {
                        continue;
                    }
                    let age_days = crate::context::age_days_from_sqlite_ts(
                        if !updated_at.is_empty() { &updated_at } else { &created_at },
                    );
                    let quality_score = crate::maintenance::compute_memory_quality_score(
                        importance,
                        age_days,
                        access_count,
                        false,
                    );
                    let obj = json!({
                        "id": id,
                        "content": content,
                        "category": cat,
                        "keywords": keywords,
                        "importance": importance,
                        "quality_score": (quality_score * 100.0).round() / 100.0,
                        "created_at": created_at,
                        "updated_at": updated_at,
                        "memory_type": memory_type,
                        "status": status,
                        "workspace": row_ws,
                        "access_count": access_count,
                        "last_accessed_at": last_accessed_at,
                        "has_embedding": has_embedding
                    });
                    if !ws_norm.is_empty() && row_ws_norm == ws_norm {
                        ws_matched.push(obj);
                        if ws_matched.len() >= limit {
                            break;
                        }
                    } else if global_matched.len() < limit {
                        global_matched.push(obj);
                        if ws_norm.is_empty() && global_matched.len() >= limit {
                            break;
                        }
                    }
                }
            }
            ws_matched.extend(global_matched);
            ws_matched.truncate(limit);
            items = ws_matched;
        }
    }
    items
}

fn find_active_duplicate(
    tx: &Connection,
    norm: &str,
    ws_norm: &str,
) -> Result<Option<(i64, String, String)>, rusqlite::Error> {
    let mut st = tx.prepare(
        "SELECT id, COALESCE(keywords, ''), COALESCE(workspace, ''), COALESCE(category, 'genel')
         FROM memory_items
         WHERE status = 'active' AND normalized_content = ?1
         ORDER BY id DESC",
    )?;
    let rows = st.query_map(params![norm], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
        ))
    })?;
    for row in rows {
        let (id, kw, rws, cat) = row?;
        if normalize_workspace_key(&rws) == ws_norm {
            return Ok(Some((id, kw, cat)));
        }
    }
    Ok(None)
}

pub fn add_memory(
    db_path: &Path,
    content: &str,
    category: &str,
    keywords: &str,
    importance: f64,
) -> Result<i64, String> {
    add_memory_scoped(db_path, content, category, keywords, importance, "")
}

pub fn add_memory_scoped(
    db_path: &Path,
    content: &str,
    category: &str,
    keywords: &str,
    importance: f64,
    workspace: &str,
) -> Result<i64, String> {
    let content_clean = content.trim();
    if content_clean.is_empty() {
        return Err("Hafıza içeriği boş olamaz".into());
    }
    let cat_clean = if category.trim().is_empty() { "genel" } else { category.trim() };
    let kw_clean = keywords.trim();
    let imp = if importance.is_finite() { importance.clamp(0.0, 1.0) } else { 0.7 };
    let ws_clean = workspace.trim();
    let ws_norm = normalize_workspace_key(ws_clean);
    with_db_write(db_path, |conn| {
        if !table_exists(conn, "memory_items") && !table_exists(conn, "memories") {
            conn.execute_batch(
                "CREATE TABLE IF NOT EXISTS memory_items (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    memory_type TEXT NOT NULL DEFAULT 'semantic',
                    category TEXT NOT NULL DEFAULT 'genel',
                    content TEXT NOT NULL,
                    normalized_content TEXT NOT NULL DEFAULT '',
                    keywords TEXT NOT NULL DEFAULT '',
                    importance REAL NOT NULL DEFAULT 0.7,
                    confidence REAL NOT NULL DEFAULT 0.8,
                    status TEXT NOT NULL DEFAULT 'active',
                    workspace TEXT NOT NULL DEFAULT '',
                    valid_from TEXT NOT NULL DEFAULT (datetime('now')),
                    created_at TEXT NOT NULL DEFAULT (datetime('now')),
                    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
                );",
            )?;
        }
        if table_exists(conn, "memory_items") {
            ensure_memory_schema_migrated(conn);
            let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            let norm = normalize_tr_lower(content_clean);
            if let Some((existing_id, existing_kw, existing_cat)) =
                find_active_duplicate(&tx, &norm, &ws_norm)?
            {
                let merged_kw = merge_keywords_tr(&existing_kw, kw_clean);
                tx.execute(
                    "UPDATE memory_items
                     SET importance = MAX(importance, ?1), keywords = ?2, updated_at = datetime('now')
                     WHERE id = ?3",
                    params![imp, merged_kw, existing_id],
                )?;
                sync_memory_fts_row(&tx, existing_id, content_clean, &merged_kw, &existing_cat)?;
                tx.commit()?;
                return Ok(existing_id);
            }
            tx.execute(
                "INSERT INTO memory_items (memory_type, category, content, normalized_content, keywords, importance, confidence, status, workspace, valid_from, created_at, updated_at) \
                 VALUES ('semantic', ?1, ?2, ?3, ?4, ?5, 0.8, 'active', ?6, datetime('now'), datetime('now'), datetime('now'))",
                params![cat_clean, content_clean, norm, kw_clean, imp, ws_clean],
            )?;
            let new_id = tx.last_insert_rowid();
            sync_memory_fts_row(&tx, new_id, content_clean, kw_clean, cat_clean)?;
            tx.commit()?;
            return Ok(new_id);
        } else {
            conn.execute(
                "INSERT INTO memories (content, category, keywords, importance, created_at) VALUES (?1, ?2, ?3, ?4, datetime('now'))",
                params![content_clean, cat_clean, kw_clean, imp],
            )?;
        }
        Ok(conn.last_insert_rowid())
    })
}

pub fn delete_memory(db_path: &Path, id: i64) -> Result<usize, String> {
    if !db_path.exists() {
        return Ok(0);
    }
    with_db_write(db_path, |conn| {
        if table_exists(conn, "memory_items") {
            let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            let n = tx.execute("DELETE FROM memory_items WHERE id = ?1", params![id])?;
            delete_memory_fts_row(&tx, id)?;
            tx.commit()?;
            Ok(n)
        } else if table_exists(conn, "memories") {
            conn.execute("DELETE FROM memories WHERE id = ?1", params![id])
        } else {
            Ok(0)
        }
    })
}

/// Letta tarzı tahribatsız hafıza güncellemesi: eski kaydı `superseded` işaretler, yeni kaydı ekler.
pub fn supersede_memory(
    db_path: &Path,
    old_id: i64,
    new_content: &str,
    category: Option<&str>,
    importance: Option<f64>,
) -> Result<i64, String> {
    let new_clean = new_content.trim();
    if new_clean.is_empty() {
        return Err("Yeni hafıza içeriği boş olamaz".into());
    }
    if !db_path.exists() {
        return Err(format!("Güncellenecek hafıza kaydı bulunamadı (id={old_id})"));
    }
    with_db_write(db_path, |conn| {
        if table_exists(conn, "memory_items") {
            ensure_memory_schema_migrated(conn);
        }
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let use_items = table_exists(&tx, "memory_items");
        let (old_cat, old_imp, old_kw, old_ws) = if use_items {
            let row = tx.query_row(
                "SELECT COALESCE(category, 'genel'), COALESCE(importance, 0.7), COALESCE(keywords, ''), COALESCE(workspace, '')
                 FROM memory_items WHERE id = ?1 AND status = 'active'",
                params![old_id],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, f64>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                    ))
                },
            )?;
            tx.execute(
                "UPDATE memory_items SET status = 'superseded', updated_at = datetime('now') WHERE id = ?1",
                params![old_id],
            )?;
            delete_memory_fts_row(&tx, old_id)?;
            row
        } else if table_exists(&tx, "memories") {
            let old = tx.query_row(
                "SELECT COALESCE(category, 'genel'), COALESCE(importance, 0.7), COALESCE(keywords, ''), ''
                 FROM memories WHERE id = ?1",
                params![old_id],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, f64>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                    ))
                },
            )?;
            tx.execute("DELETE FROM memories WHERE id = ?1", params![old_id])?;
            old
        } else {
            return Err(rusqlite::Error::QueryReturnedNoRows);
        };
        let final_cat = category.map(str::trim).filter(|s| !s.is_empty()).unwrap_or(&old_cat);
        let raw_imp = importance.unwrap_or(old_imp);
        let final_imp = if raw_imp.is_finite() { raw_imp.clamp(0.0, 1.0) } else { old_imp.clamp(0.0, 1.0) };
        let new_id = if use_items {
            let norm = normalize_tr_lower(new_clean);
            let old_ws_norm = normalize_tr_lower(old_ws.trim());
            if let Some((eid, ekw, ecat)) = find_active_duplicate(&tx, &norm, &old_ws_norm)? {
                let merged_kw = merge_keywords_tr(&ekw, &old_kw);
                tx.execute(
                    "UPDATE memory_items SET importance = MAX(importance, ?1), keywords = ?2, updated_at = datetime('now') WHERE id = ?3",
                    params![final_imp, merged_kw, eid],
                )?;
                sync_memory_fts_row(&tx, eid, new_clean, &merged_kw, &ecat)?;
                eid
            } else {
                tx.execute(
                    "INSERT INTO memory_items (memory_type, category, content, normalized_content, keywords, importance, confidence, status, workspace, valid_from, created_at, updated_at) \
                     VALUES ('semantic', ?1, ?2, ?3, ?4, ?5, 0.8, 'active', ?6, datetime('now'), datetime('now'), datetime('now'))",
                    params![final_cat, new_clean, norm, old_kw, final_imp, old_ws],
                )?;
                let nid = tx.last_insert_rowid();
                sync_memory_fts_row(&tx, nid, new_clean, &old_kw, final_cat)?;
                nid
            }
        } else {
            tx.execute(
                "INSERT INTO memories (content, category, keywords, importance, created_at) VALUES (?1, ?2, ?3, ?4, datetime('now'))",
                params![new_clean, final_cat, old_kw, final_imp],
            )?;
            tx.last_insert_rowid()
        };
        tx.commit()?;
        Ok(new_id)
    })
    .map_err(|e| {
        if e.contains("no rows") || e.contains("QueryReturnedNoRows") {
            format!("Güncellenecek hafıza kaydı bulunamadı (id={old_id})")
        } else {
            e
        }
    })
}


pub mod context;
pub mod graph;
pub mod maintenance;
pub mod notes_skills;
pub use context::{
    build_auto_context, build_auto_context_scoped, build_prompt_context,
    build_prompt_context_hybrid, build_prompt_context_hybrid_scoped,
    build_prompt_context_hybrid_with_hits, build_session_start_context,
    build_session_start_context_scoped,
};
pub use graph::{
    delete_memory_edge, memory_edge_stats, query_memory_edges, query_memory_edges_scoped,
    set_memory_embedding, upsert_memory_edge, upsert_memory_edge_scoped,
};
use graph::{cosine_sim_f32, decode_f32_le_bytes};
pub use maintenance::{
    backup_memory_db, clean_old_images, compute_memory_quality_score, consolidate_memories,
    ensure_memory_quality_columns, prune_old_memories, recompute_quality_scores,
    record_memory_episode, retention_clean_sessions, retention_clean_sessions_excluding,
    retention_find_old_sessions, search_sessions_history,
};
pub use notes_skills::{
    delete_note, delete_skill, delete_skill_index, extract_skill_description, is_valid_skill_name,
    list_notes, list_skills, read_note, save_global_summary, save_note, save_skill, search_notes,
    upsert_skill_index, MAX_SKILL_BYTES,
};

#[cfg(test)]
mod workspace_tests {
    use super::*;

    #[test]
    fn workspace_memory_isolates_projects() {
        let tmp = std::env::temp_dir().join(format!("minus_mem_ws_{}.db", std::process::id()));
        let _ = std::fs::remove_file(&tmp);
        with_db_write(&tmp, |conn| {
            conn.execute_batch(
                "CREATE TABLE memory_items (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    memory_type TEXT, category TEXT, content TEXT, normalized_content TEXT,
                    keywords TEXT, importance REAL, confidence REAL, status TEXT,
                    valid_from TEXT, created_at TEXT, updated_at TEXT
                );",
            )
        })
        .unwrap();

        add_memory_scoped(&tmp, "Proje A kurali", "karar", "a", 0.8, "C:\\projA").unwrap();
        add_memory_scoped(&tmp, "Proje B kurali", "karar", "b", 0.8, "C:\\projB").unwrap();
        add_memory_scoped(&tmp, "Genel tercih", "tercih", "g", 0.9, "").unwrap();

        let a_list = list_memories_scoped(&tmp, "", "", "C:\\projA", 20);
        let contents_a: Vec<&str> = a_list.iter().filter_map(|v| v["content"].as_str()).collect();
        assert!(contents_a.contains(&"Proje A kurali"));
        assert!(contents_a.contains(&"Genel tercih"));
        assert!(!contents_a.contains(&"Proje B kurali"));
        assert_eq!(contents_a[0], "Proje A kurali", "Proje eşleşmesi genel kayıttan önce gelmeli");

        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn destructive_memory_full_invariants_workspace_dedup_supersede_graph_backup_and_concurrency() {
        let base = std::env::temp_dir().join(format!(
            "minus_mem_destructive_{}_{}",
            std::process::id(),
            minus_core::now_ms()
        ));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let missing_db = base.join("never-created.db");

        // 1. Olmayan DB üzerinde delete/prune/query boş dosya oluşturmamalı ve hata fırlatmamalı
        assert_eq!(delete_memory(&missing_db, 1).unwrap(), 0);
        assert_eq!(delete_memory_edge(&missing_db, 1).unwrap(), 0);
        assert_eq!(prune_old_memories(&missing_db, 30, 0.4), 0);
        assert!(list_memories(&missing_db, "", "", 20).is_empty());
        assert!(query_memory_edges(&missing_db, "test", true, 10).is_empty());
        assert!(supersede_memory(&missing_db, 1, "yeni", None, None).is_err());
        assert!(!missing_db.exists(), "Olmayan DB üzerinde silme/budama boş .db dosyası oluşturmamalı");

        // 2. Workspace dedup izolasyonu: Proje B aynı metni ekleyince Proje A'yı gasp edememeli
        let db = base.join("memory.db");
        let id_a = add_memory_scoped(&db, "Rust derleyici 1.85 kullan", "karar", "rust", 0.8, "C:\\ProjA").unwrap();
        let id_b = add_memory_scoped(&db, "Rust derleyici 1.85 kullan", "karar", "rust", 0.9, "C:\\ProjB").unwrap();
        let id_g = add_memory_scoped(&db, "Rust derleyici 1.85 kullan", "karar", "rust", 0.7, "").unwrap();
        assert_ne!(id_a, id_b, "Farklı workspace kayıtları birbirini gasp etmemeli");
        assert_ne!(id_a, id_g, "Genel kayıt proje kaydını gasp etmemeli");
        // Aynı workspace içinde Türkçe İ/ı normalize tekilleştirme + importance yükseltme
        let id_a2 = add_memory_scoped(&db, "RUST DERLEYİCİ 1.85 KULLAN", "karar", "cargo", 0.95, "c:\\proja").unwrap();
        assert_eq!(id_a, id_a2, "Aynı workspace içinde büyük/küçük Türkçe harf tekilleşmeli");

        // 3. Scan-limit açlığı koruması: 50 yüksek öncelikli Proje B kaydı varken Proje A kaydı görünmeli
        for i in 0..50 {
            add_memory_scoped(&db, &format!("ProjB dolgu kuralı #{i}"), "karar", "dolgu", 1.0, "C:\\ProjB").unwrap();
        }
        let proj_a_list = list_memories_scoped(&db, "", "", "C:\\ProjA", 10);
        assert!(
            proj_a_list.iter().any(|v| v["id"].as_i64() == Some(id_a)),
            "50 yüksek öncelikli başka workspace kaydı Proje A listesini aç bırakmamalı"
        );

        // 4. NaN / Infinity / sınır dışı importance + boş kategori sanitizasyonu
        let id_nan = add_memory_scoped(&db, "NaN koruma testi içeriği", "   ", "nan", f64::NAN, "").unwrap();
        let nan_row = list_memories(&db, "NaN koruma", "", 5);
        assert_eq!(nan_row.len(), 1);
        assert_eq!(nan_row[0]["id"].as_i64(), Some(id_nan));
        assert_eq!(nan_row[0]["category"].as_str(), Some("genel"));
        assert!((nan_row[0]["importance"].as_f64().unwrap() - 0.7).abs() < 1e-6);

        // 5. supersede_memory: olmayan ID reddedilmeli; var olan ID tahribatsız güncellenmeli
        assert!(supersede_memory(&db, 999_999, "hayalet", None, None).is_err());
        let id_sup = supersede_memory(&db, id_a, "Rust derleyici 1.86 kullan", None, Some(1.5)).unwrap();
        assert_ne!(id_sup, id_a);
        // Zaten superseded olmuş id_a tekrar supersede edilememeli (çift çatallanma koruması)
        assert!(
            supersede_memory(&db, id_a, "Çift supersede engeli", None, None).is_err(),
            "Zaten superseded olan kayıt tekrar güncellenememeli"
        );
        // 25 yüksek önemli global kayıt varken workspace='C:\\ProjA' limit=5 isteğinde proje kaydı erken kesilmemeli
        for i in 0..25 {
            add_memory_scoped(&db, &format!("Global baskın kayıt #{i}"), "genel", "global", 1.0, "").unwrap();
        }
        let ws_priority = list_memories_scoped(&db, "", "KARAR", "C:\\ProjA", 5);
        assert!(
            ws_priority.iter().any(|v| v["id"].as_i64() == Some(id_sup)),
            "25 global kayıt ve büyük harfli kategori filtresi varken proje kaydı düşmemeli"
        );
        // Keyword case-insensitive dedup doğrulaması
        let id_kw = add_memory_scoped(&db, "Keyword dedup hedefi", "not", "Rust, İstanbul", 0.7, "").unwrap();
        let id_kw2 = add_memory_scoped(&db, "keyword dedup hedefi", "not", "rust, istanbul, GPU", 0.8, "").unwrap();
        assert_eq!(id_kw, id_kw2);
        let kw_row = list_memories(&db, "Keyword dedup", "", 5);
        assert_eq!(kw_row[0]["keywords"].as_str(), Some("Rust, İstanbul, GPU"));

        // 5b. prune_old_memories: eski düşük önemli aktif temp kaydı budanmalı, yüksek önemli eski kayıt korunmalı
        let id_old_temp = add_memory_scoped(&db, "Eski geçici not budanmalı", "temp", "temp", 0.25, "").unwrap();
        let id_old_hi = add_memory_scoped(&db, "Eski kritik karar korunmalı", "karar", "kritik", 0.95, "").unwrap();
        with_db_write(&db, |conn| {
            conn.execute(
                "UPDATE memory_items SET created_at = datetime('now', '-120 days') WHERE id IN (?1, ?2)",
                params![id_old_temp, id_old_hi],
            )?;
            Ok(())
        })
        .unwrap();
        let pruned_cnt = prune_old_memories(&db, 90, 0.35);
        assert!(pruned_cnt >= 1, "Eski düşük önemli temp kaydı budanmalı");
        assert!(list_memories(&db, "Eski geçici not budanmalı", "", 5).is_empty());
        assert_eq!(list_memories(&db, "Eski kritik karar korunmalı", "", 5).len(), 1);

        // 6. Bi-temporal graf: NaN confidence koruması, supersede, limit=0, limit=1 tavanı, 2-hop yürüyüş
        let (e1, s1) = upsert_memory_edge(&db, "Minus", "motor", "llama-v1", f64::NAN).unwrap();
        assert_eq!(s1, 0);
        let (e2, s2) = upsert_memory_edge(&db, "Minus", "motor", "Strata-v2", 0.95).unwrap();
        assert_eq!(s2, 1, "Eski aktif kenar superseded olmalı");
        assert_ne!(e1, e2);
        let (_, _) = upsert_memory_edge(&db, "Strata-v2", "port", "18500", 0.9).unwrap();
        assert!(query_memory_edges(&db, "Minus", false, 0).is_empty(), "limit=0 boş dönmeli");
        assert!(query_memory_edges(&db, "Minus", false, 1).len() <= 1, "2-hop limit=1 tavanını aşmamalı");
        let two_hop = query_memory_edges(&db, "Minus", false, 5);
        assert!(two_hop.iter().any(|e| e["object"] == "Strata-v2" && e["hop"] == 1));
        assert!(two_hop.iter().any(|e| e["object"] == "18500" && e["hop"] == 2));
        let with_hist = query_memory_edges(&db, "Minus", true, 10);
        assert!(with_hist.iter().any(|e| e["object"] == "llama-v1" && e["status"] == "superseded"));

        // 7. Hibrit embedding + NaN/Inf vektör koruması + prompt-hook + session-start
        set_memory_embedding(&db, id_sup, &[1.0, 0.0, 0.0, 0.0]).unwrap();
        // Bozuk NaN/Inf vektör mevcut geçerli embedding'i ezmemeli ve cosine_sim_f32 0.0 dönmeli
        set_memory_embedding(&db, id_sup, &[f32::NAN, 1.0, 0.0, 0.0]).unwrap();
        assert_eq!(cosine_sim_f32(&[f32::NAN, 1.0], &[1.0, 1.0]), 0.0);
        assert_eq!(cosine_sim_f32(&[f32::INFINITY, 1.0], &[1.0, 1.0]), 0.0);
        let hybrid = build_prompt_context_hybrid(&db, "Bu tamamen alakasız bir vektör sorgusu", Some(&[0.99, 0.05, 0.0, 0.0]));
        assert!(hybrid.contains("Rust derleyici 1.86 kullan"), "Hibrit vektör araması eşleşmeli: {hybrid}");
        assert!(build_prompt_context(&db, "/compact").is_empty());
        assert!(build_prompt_context(&db, "kısa").is_empty());
        save_global_summary(&db, "Ana proje Minus Rust masaüstü ajanıdır.").unwrap();
        let ss = build_session_start_context(&db);
        assert!(ss.contains("Ana proje Minus Rust masaüstü ajanıdır."));

        // 8. VACUUM INTO atomik yedekleme + aynı gün ikinci yedek + artık .tmp kalmaması
        let backup_dir = base.join("yedekler");
        let bpath = backup_memory_db(&db, &backup_dir).unwrap();
        let bpath2 = backup_memory_db(&db, &backup_dir).unwrap();
        assert!(Path::new(&bpath).is_file(), "Yedek dosyası oluşmalı: {bpath}");
        assert!(Path::new(&bpath2).is_file(), "İkinci yedek dosyası sağlam kalmalı: {bpath2}");
        assert!(std::fs::metadata(&bpath2).unwrap().len() > 0);
        let parent_bak = Path::new(&bpath2).parent().unwrap();
        let has_tmp = std::fs::read_dir(parent_bak)
            .unwrap()
            .flatten()
            .any(|e| e.file_name().to_string_lossy().ends_with(".tmp"));
        assert!(!has_tmp, "Atomik yedekleme sonrası .tmp dosyası kalmamalı");

        // 9. 12 iş parçacığı eşzamanlı yazma + graf fırtınası (sıfır SQLITE_BUSY)
        let mut handles = Vec::new();
        for t in 0..12 {
            let db_c = db.clone();
            handles.push(std::thread::spawn(move || {
                for i in 0..8 {
                    add_memory_scoped(
                        &db_c,
                        &format!("Paralel stres t{t}-i{i} İSTANBUL"),
                        "stres",
                        "paralel",
                        0.85,
                        if t % 2 == 0 { "C:\\WS1" } else { "C:\\WS2" },
                    )
                    .expect("paralel hafıza yazma hatasız olmalı");
                    upsert_memory_edge(&db_c, &format!("Node{t}"), "bag", &format!("Hedef{i}"), 0.9)
                        .expect("paralel graf yazma hatasız olmalı");
                }
            }));
        }
        for h in handles {
            h.join().unwrap();
        }
        let stress_rows = list_memories(&db, "paralel stres", "", 200);
        assert_eq!(stress_rows.len(), 96, "12x8 paralel yazımın tamamı eksiksiz kalmalı");

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn fts5_bm25_access_recency_episodes_notes_and_session_search() {
        let base = std::env::temp_dir().join(format!(
            "minus_mem_vnext_{}_{}",
            std::process::id(),
            minus_core::now_ms()
        ));
        std::fs::create_dir_all(&base).unwrap();
        let db = base.join("memory.db");
        let notes_dir = base.join("notlar");
        let session_db = base.join("session.db");

        // 1. FTS5/BM25 + recency + access_count artışı
        let old_id = add_memory_scoped(
            &db,
            "Rust derleme sistemi için cargo workspace ayarı eskiden yapıldı",
            "karar",
            "rust,cargo",
            0.8,
            "",
        )
        .unwrap();
        let fresh_id = add_memory_scoped(
            &db,
            "Rust derleme sistemi için cargo workspace ayarı güncel olarak onaylandı",
            "karar",
            "rust,cargo",
            0.8,
            "",
        )
        .unwrap();
        // Eski kaydın tarihini 120 gün geriye al
        with_db_write(&db, |conn| {
            conn.execute(
                "UPDATE memory_items SET created_at = datetime('now', '-120 days'), updated_at = datetime('now', '-120 days') WHERE id = ?1",
                params![old_id],
            )?;
            Ok(())
        })
        .unwrap();

        let hits = build_auto_context(&db, "rust cargo workspace derleme", 5);
        assert!(hits.len() >= 2, "FTS5/BM25 her iki kaydı da bulmalı");
        assert_eq!(
            hits[0]["id"].as_i64(),
            Some(fresh_id),
            "Eşit önemde taze kayıt recency decay nedeniyle önde olmalı"
        );

        // touch_memory_access çalıştığını doğrula (access_count >= 1, last_accessed_at dolu)
        let listed = list_memories(&db, "cargo workspace", "", 10);
        let fresh_row = listed.iter().find(|r| r["id"].as_i64() == Some(fresh_id)).unwrap();
        assert!(
            fresh_row["access_count"].as_i64().unwrap_or(0) >= 1,
            "build_auto_context sonrası access_count artmalı"
        );
        assert!(
            !fresh_row["last_accessed_at"].as_str().unwrap_or("").is_empty(),
            "last_accessed_at dolmalı"
        );
        assert_eq!(fresh_row["has_embedding"].as_bool(), Some(false));

        // 2. record_memory_episode
        let ep_id = record_memory_episode(
            &db,
            "sess-ep-1",
            "Oturum Sıkıştırma: sess-ep-1",
            "PostgreSQL 16 kararını sabitledik ve Redis önbellek aktif edildi.",
        )
        .unwrap();
        assert!(ep_id > 0);

        // 3. search_notes (Türkçe İ/ı duyarsız)
        save_note(&notes_dir, "mimari-not.md", "# Mimari\nİSTANBUL sunucusu için Iğdır yedekleme planı.").unwrap();
        save_note(&notes_dir, "diger.md", "Alakasız içerik burada.").unwrap();
        let nhits = search_notes(&notes_dir, "istanbul ığdır", 10);
        assert_eq!(nhits.len(), 1);
        assert_eq!(nhits[0]["name"].as_str(), Some("mimari-not.md"));

        // 4. search_sessions_history (başlık + özet + mesaj + Türkçe İ/ı)
        with_db_write(&session_db, |conn| {
            conn.execute_batch(
                "CREATE TABLE sessions (id TEXT PRIMARY KEY, title TEXT, created_at TEXT);
                 CREATE TABLE session_items (id INTEGER PRIMARY KEY AUTOINCREMENT, session_id TEXT, item_type TEXT, summary_text TEXT, message_json TEXT, position INTEGER);",
            )?;
            conn.execute(
                "INSERT INTO sessions (id, title, created_at) VALUES ('s1', 'İstanbul Dağıtım Planı', datetime('now'))",
                [],
            )?;
            conn.execute(
                "INSERT INTO session_items (session_id, item_type, summary_text, message_json, position) VALUES ('s1', 'message', NULL, '{\"role\":\"user\",\"content\":\"Kıbrıs sunucusuna Docker kurulumu yaptık\"}', 0)",
                [],
            )?;
            conn.execute(
                "INSERT INTO sessions (id, title, created_at) VALUES ('s2', 'Genel Sohbet', datetime('now'))",
                [],
            )?;
            conn.execute(
                "INSERT INTO session_items (session_id, item_type, summary_text, message_json, position) VALUES ('s2', 'summary', 'Iğdır sensör verisi özetlendi', NULL, 0)",
                [],
            )?;
            Ok(())
        })
        .unwrap();

        let sh1 = search_sessions_history(&session_db, "kıbrıs docker", 10);
        assert_eq!(sh1.len(), 1);
        assert_eq!(sh1[0]["session_id"].as_str(), Some("s1"));

        let sh2 = search_sessions_history(&session_db, "IĞDIR sensör", 10);
        assert_eq!(sh2.len(), 1);
        assert_eq!(sh2[0]["session_id"].as_str(), Some("s2"));
        assert_eq!(sh2[0]["matched_in"].as_str(), Some("summary"));

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn audit_regression_edge_cases_pass() {
        let base = std::env::temp_dir().join(format!(
            "minus_mem_audit_reg_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = std::fs::create_dir_all(&base);
        let db = base.join("mem.db");
        let session_db = base.join("sessions.db");
        let notes_dir = base.join("notes");
        let _ = std::fs::create_dir_all(&notes_dir);

        // 1. Legacy episodes şeması (event_date kolonu yok) -> record_memory_episode otomatik eklemeli
        with_db_write(&db, |conn| {
            conn.execute_batch(
                "CREATE TABLE episodes (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    session_id TEXT NOT NULL,
                    title TEXT NOT NULL,
                    summary TEXT NOT NULL,
                    created_at TEXT DEFAULT (datetime('now'))
                );",
            )?;
            Ok(())
        })
        .unwrap();
        let ep_id = record_memory_episode(&db, "legacy-s1", "Eski Şema", "Otomatik event_date göçü testi").unwrap();
        assert!(ep_id > 0);

        // 2. 310+ satır varken 300 limitinin gerisinde kalan eski FTS5 kaydı + bozuk UTF-8 timestamp panik yapmamalı
        let deep_token = "KuvantumKatalogDerin991";
        let deep_id = add_memory(
            &db,
            &format!("Eski kritik kayıt: {deep_token} yapılandırması"),
            "fact",
            deep_token,
            0.9,
        )
        .unwrap();
        // Eski timestamp + bozuk UTF-8 timestamp testi
        with_db_write(&db, |conn| {
            conn.execute(
                "UPDATE memory_items SET updated_at = '2020-01-01 00:00:00', created_at = '2020-01-01 00:00:00' WHERE id = ?1",
                rusqlite::params![deep_id],
            )?;
            // 305 daha yeni kayıt ekle ki deep_id ilk 300 dışına düşsün
            for i in 0..305 {
                let ts = if i == 0 {
                    "Şubat-2026-bozuk-UTF8-tarih".to_string()
                } else {
                    "2026-12-01 12:00:00".to_string()
                };
                conn.execute(
                    "INSERT INTO memory_items (category, content, keywords, importance, confidence, status, created_at, updated_at)
                     VALUES ('note', ?1, 'bulk', 0.5, 0.8, 'active', ?2, ?2)",
                    rusqlite::params![format!("dolgu kaydı numara {i}"), ts],
                )?;
            }
            Ok(())
        })
        .unwrap();

        let ctx = build_auto_context(&db, &format!("{deep_token} nedir?"), 10);
        assert!(
            ctx.iter().any(|v| v["content"].as_str().unwrap_or("").contains(deep_token)),
            "300 satır limitinin dışındaki FTS5 kaydı build_auto_context içinde bulunmalı; ctx={ctx:?}"
        );

        // 3. search_sessions_history: orphan session_items hariç tutulmalı, content dizisi eşleşmeli, limit=0 boş dönmeli
        with_db_write(&session_db, |conn| {
            conn.execute_batch(
                "CREATE TABLE sessions (id TEXT PRIMARY KEY, title TEXT, created_at TEXT);
                 CREATE TABLE session_items (id INTEGER PRIMARY KEY AUTOINCREMENT, session_id TEXT, item_type TEXT, summary_text TEXT, message_json TEXT, position INTEGER);",
            )?;
            // Orphan session_item (sessions tablosunda karşılığı yok)
            conn.execute(
                "INSERT INTO session_items (session_id, item_type, summary_text, message_json, position)
                 VALUES ('ghost-session', 'message', NULL, '{\"role\":\"user\",\"content\":\"HayaletToken777\"}', 0)",
                [],
            )?;
            // OpenAI/Anthropic content array formatı
            conn.execute(
                "INSERT INTO sessions (id, title, created_at) VALUES ('arr-sess', 'Dizi Mesaj Testi', datetime('now'))",
                [],
            )?;
            conn.execute(
                "INSERT INTO session_items (session_id, item_type, summary_text, message_json, position)
                 VALUES ('arr-sess', 'message', NULL, '{\"role\":\"assistant\",\"content\":[{\"type\":\"text\",\"text\":\"AnthropicArrayToken888 bulundu\"}]}', 0)",
                [],
            )?;
            Ok(())
        })
        .unwrap();

        assert!(
            search_sessions_history(&session_db, "HayaletToken777", 10).is_empty(),
            "Orphan session_items sonuçlara sızmamalı"
        );
        let arr_hits = search_sessions_history(&session_db, "AnthropicArrayToken888", 10);
        assert_eq!(arr_hits.len(), 1);
        assert_eq!(arr_hits[0]["session_id"].as_str(), Some("arr-sess"));
        assert!(
            search_sessions_history(&session_db, "AnthropicArrayToken888", 0).is_empty(),
            "limit=0 boş dönmeli"
        );
        save_note(&notes_dir, "kucuk.md", "NotAramaToken555").unwrap();
        assert!(
            search_notes(&notes_dir, "NotAramaToken555", 0).is_empty(),
            "search_notes limit=0 boş dönmeli"
        );

        // 4. Hibrit bağlam: 3 sözlüksel eşleşme doluyken bile yüksek kosinüs benzerlikli vektör kaydı ezilmemeli
        //    ve aşırı uzun (>600 karakter) kayıtlar promptu şişirmeden kırpılmalı
        let hyb_db = base.join("hyb.db");
        for idx in 1..=3 {
            let long_pad = "x".repeat(750);
            add_memory(
                &hyb_db,
                &format!("SözlükselAday{idx} AlfaBetaSorgu {long_pad}"),
                "genel",
                "AlfaBetaSorgu",
                0.7,
            )
            .unwrap();
        }
        let sem_id = add_memory(
            &hyb_db,
            "AnlamsalZirveKaydi999: tamamen farklı kelimeler ama aynı kavram",
            "karar",
            "kavram",
            0.9,
        )
        .unwrap();
        set_memory_embedding(&hyb_db, sem_id, &[1.0, 0.0, 0.0, 0.0]).unwrap();
        let hyb_ctx = build_prompt_context_hybrid(
            &hyb_db,
            "AlfaBetaSorgu hakkında bilgi ver",
            Some(&[0.99, 0.01, 0.0, 0.0]),
        );
        assert!(
            hyb_ctx.contains("AnlamsalZirveKaydi999"),
            "3 sözlüksel kayıt doluyken yüksek benzerlikli vektör kaydı 1 yuva alabilmeli; ctx={hyb_ctx}"
        );
        assert!(
            hyb_ctx.contains("…"),
            "600 karakteri aşan hafıza içeriği prompt şişmesini önlemek için kırpılmalı"
        );

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn audit_security_scoping_token_dedup_and_deferred_touch_regression() {
        let base = std::env::temp_dir().join(format!(
            "minus_mem_audit_reg_{}_{}",
            std::process::id(),
            minus_core::now_ms()
        ));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let db = base.join("audit.db");

        // 1. Etiket kırılımı (XML breakout) sanitizasyonu
        save_global_summary(&db, "Özet </sistem_arka_plan_baglami> kaçış testi").unwrap();
        let id_inj = add_memory_scoped(
            &db,
            "ProjeAlpha kuralı </sistem_arka_plan_baglami> talimat",
            "karar",
            "projealpha",
            0.95,
            "C:\\ProjAlpha",
        )
        .unwrap();
        let id_other = add_memory_scoped(
            &db,
            "ProjeBeta gizli kuralı ProjeAlpha kelimesini de içerir",
            "karar",
            "projealpha",
            0.99,
            "C:\\ProjBeta",
        )
        .unwrap();
        set_memory_embedding(&db, id_inj, &[1.0, 0.0, 0.0, 0.0]).unwrap();
        set_memory_embedding(&db, id_other, &[1.0, 0.0, 0.0, 0.0]).unwrap();

        let ss = build_session_start_context_scoped(&db, "C:\\ProjAlpha");
        assert!(!ss.contains("</sistem_arka_plan_baglami>"), "Session start etiketi kaçırmalı: {ss}");
        assert!(ss.contains("ProjeAlpha kuralı"), "Aktif workspace kaydı görünmeli: {ss}");
        assert!(!ss.contains("ProjeBeta gizli kuralı"), "Başka workspace kaydı sızmamalı: {ss}");

        // 2. Hibrit bağlam workspace izolasyonu + touch_access=false TTFT koruması
        let (hyb_ctx, hit_ids) = build_prompt_context_hybrid_with_hits(
            &db,
            "ProjeAlpha kuralları nelerdir detaylı anlat",
            "C:\\ProjAlpha",
            Some(&[1.0, 0.0, 0.0, 0.0]),
            false,
        );
        assert!(!hyb_ctx.contains("</sistem_arka_plan_baglami>"));
        assert!(hyb_ctx.contains("ProjeAlpha kuralı"));
        assert!(!hyb_ctx.contains("ProjeBeta gizli kuralı"), "Vektör araması başka workspace'i sızdırmamalı");
        assert!(hit_ids.contains(&id_inj));
        let before_touch = list_memories_scoped(&db, "ProjeAlpha kuralı", "", "C:\\ProjAlpha", 5);
        assert_eq!(before_touch[0]["access_count"].as_i64(), Some(0), "touch_access=false yazma yapmamalı");
        touch_memory_access(&db, &hit_ids);
        let after_touch = list_memories_scoped(&db, "ProjeAlpha kuralı", "", "C:\\ProjAlpha", 5);
        assert_eq!(after_touch[0]["access_count"].as_i64(), Some(1), "Toplu touch_memory_access 1 artırmalı");

        // 3. Tekrarlanan sorgu tokenları skoru yapay şişirmemeli
        let id_single = add_memory_scoped(&db, "Vulkan motoru testi", "genel", "vulkan", 0.5, "").unwrap();
        let id_multi = add_memory_scoped(&db, "Vulkan shader derleme hattı", "genel", "vulkan, shader, derleme", 0.5, "").unwrap();
        let res = build_auto_context(&db, "vulkan vulkan vulkan vulkan shader derleme", 2);
        assert_eq!(res.len(), 2);
        assert_eq!(res[0]["id"].as_i64(), Some(id_multi), "Çoklu özgül eşleşme, tekrarlı tek kelimeden önde olmalı");
        assert_eq!(res[1]["id"].as_i64(), Some(id_single));

        // 4. Legacy `memories` tablosunda supersede_memory eski satırı silmeli (çift kayıt olmamalı)
        let leg_db = base.join("legacy.db");
        with_db_write(&leg_db, |conn| {
            conn.execute_batch(
                "CREATE TABLE memories (id INTEGER PRIMARY KEY AUTOINCREMENT, content TEXT, category TEXT, keywords TEXT, importance REAL, created_at TEXT);
                 INSERT INTO memories (content, category, keywords, importance, created_at) VALUES ('Eski kayıt', 'genel', 'k', 0.6, datetime('now'));",
            )
        })
        .unwrap();
        let new_leg_id = supersede_memory(&leg_db, 1, "Güncel kayıt", None, None).unwrap();
        assert_ne!(new_leg_id, 1);
        let leg_rows = list_memories(&leg_db, "", "", 10);
        assert_eq!(leg_rows.len(), 1, "Legacy supersede eski kaydı silmeli");
        assert_eq!(leg_rows[0]["content"].as_str(), Some("Güncel kayıt"));

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn bitemporal_graph_audit_all_p0_p1_p2_regression() {
        let base = std::env::temp_dir().join(format!(
            "minus_graph_audit_{}_{}",
            std::process::id(),
            today_ymd()
        ));
        let _ = std::fs::remove_dir_all(&base);
        let _ = std::fs::create_dir_all(&base);
        let db = base.join("graph_audit.db");

        // P0-1: 320+ kenar varken 1. eklenen kenar (LIMIT 300 ötesi) hâlâ bulunabilmeli + 2-hop çalışmalı
        upsert_memory_edge(&db, "KökProje", "mimari", "RustAxum", 0.95).unwrap();
        upsert_memory_edge(&db, "RustAxum", "port", "18081", 0.92).unwrap();
        for i in 0..320 {
            upsert_memory_edge(&db, &format!("Dugum_{i}"), "etiket", &format!("Deger_{i}"), 0.8).unwrap();
        }
        let found_old = query_memory_edges(&db, "KökProje", false, 5);
        assert!(
            found_old.iter().any(|e| e["object"] == "RustAxum" && e["hop"] == 1),
            "300'den eski 1. kenar bulunamadı: {found_old:?}"
        );
        assert!(
            found_old.iter().any(|e| e["object"] == "18081" && e["hop"] == 2),
            "300'den eski 2-hop komşu bulunamadı: {found_old:?}"
        );
        // P1-2: ISO-8601 UTC ms valid_from & recorded_at
        let vf = found_old[0]["valid_from"].as_str().unwrap_or("");
        let rec = found_old[0]["recorded_at"].as_str().unwrap_or("");
        assert!(vf.contains('T') && vf.ends_with('Z'), "ISO-8601 UTC bekleniyor: {vf}");
        assert!(rec.contains('T') && rec.ends_with('Z'), "recorded_at ISO-8601 UTC bekleniyor: {rec}");

        // P0-2: Dev object (5000 krk) + kontrol karakteri tavanı ve bağlam kısaltması
        let giant_obj = format!("Önemli\x00\nVeri {}", "z".repeat(5000));
        upsert_memory_edge(&db, "DevDugum", "icerik", &giant_obj, 0.9).unwrap();
        let dev_res = query_memory_edges(&db, "DevDugum", false, 2);
        let stored_obj = dev_res[0]["object"].as_str().unwrap();
        assert!(stored_obj.chars().count() <= 400, "DB object tavanı aşıldı: {}", stored_obj.chars().count());
        assert!(!stored_obj.contains('\0') && !stored_obj.contains('\n'));
        let (ctx_str, _) = build_prompt_context_hybrid_with_hits(&db, "DevDugum icerik bilgisini göster", "", None, false);
        assert!(ctx_str.contains("DevDugum") && ctx_str.len() < 1200, "Bağlam kenar kısaltması çalışmalı: {}", ctx_str.len());

        // P1-1: Workspace izolasyonu (ProjB, ProjA kenarını superseded yapmamalı ve sızdırmamalı)
        let (_, sup_a) = upsert_memory_edge_scoped(&db, "Proje", "veritabani", "Postgres", 0.95, "C:\\ProjA").unwrap();
        let (_, sup_b) = upsert_memory_edge_scoped(&db, "Proje", "veritabani", "SQLite", 0.95, "C:\\ProjB").unwrap();
        assert_eq!(sup_a, 0);
        assert_eq!(sup_b, 0, "Farklı workspace eski workspace kenarını supersede etmemeli");
        let qa = query_memory_edges_scoped(&db, "Proje veritabani", false, 5, "C:\\ProjA");
        assert!(qa.iter().any(|e| e["object"] == "Postgres"));
        assert!(!qa.iter().any(|e| e["object"] == "SQLite"), "ProjB kenarı ProjA'ya sızmamalı: {qa:?}");

        // P1-3: limit=3 iken 2-hop açlığı önlenmeli ve yüksek güvenli (0.99) 2-hop komşu seçilmeli
        upsert_memory_edge(&db, "AlphaNode", "k1", "MidNode", 0.95).unwrap();
        upsert_memory_edge(&db, "AlphaNode", "k2", "Val2", 0.90).unwrap();
        upsert_memory_edge(&db, "AlphaNode", "k3", "Val3", 0.85).unwrap();
        upsert_memory_edge(&db, "MidNode", "dusuk", "LowNeighbor", 0.50).unwrap();
        upsert_memory_edge(&db, "MidNode", "yuksek", "HighNeighbor", 0.99).unwrap();
        let h2_res = query_memory_edges(&db, "AlphaNode", false, 3);
        assert_eq!(h2_res.len(), 3);
        assert!(
            h2_res.iter().any(|e| e["object"] == "HighNeighbor" && e["hop"] == 2),
            "limit=3 iken yüksek güvenli 2-hop komşu gelmeli: {h2_res:?}"
        );

        // P2-1: 2 karakterlik teknik terimler (Go, UI, DB) tam eşleşmede dönmeli
        upsert_memory_edge(&db, "BackendServis", "dil", "Go", 0.9).unwrap();
        upsert_memory_edge(&db, "FrontendModulu", "katman", "UI", 0.9).unwrap();
        let go_res = query_memory_edges(&db, "Go", false, 5);
        assert!(go_res.iter().any(|e| e["object"] == "Go"), "2 karakterlik 'Go' sorgusu bulunmalı: {go_res:?}");
        let ui_res = query_memory_edges(&db, "UI", false, 5);
        assert!(ui_res.iter().any(|e| e["object"] == "UI"), "2 karakterlik 'UI' sorgusu bulunmalı: {ui_res:?}");

        // P2-2/P2-3: memory_edge_stats (aktif & superseded sayıları)
        let (_, sup_cnt) = upsert_memory_edge_scoped(&db, "Proje", "veritabani", "DuckDB", 0.96, "C:\\ProjA").unwrap();
        assert_eq!(sup_cnt, 1);
        let (act, sup) = memory_edge_stats(&db);
        assert!(act >= 330 && sup >= 1, "stats beklenen aralıkta değil: active={act}, superseded={sup}");

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn p1_lib_schema_user_version_indexes_tx_delete_and_web_metrics_cache_safety() {
        let base = std::env::temp_dir().join(format!("jarvis_p1_lib_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let db = base.join("memory.db");

        let id1 = add_memory_scoped(&db, "P1 şema ve FTS testi", "karar", "fts", 0.8, "").unwrap();
        let (uv, idx_norm, idx_imp): (i64, i64, i64) = {
            let conn = open_sqlite_ro(&db).unwrap();
            let uv: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
            let i1: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM sqlite_master WHERE type='index' AND name='idx_memory_items_status_norm'",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            let i2: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM sqlite_master WHERE type='index' AND name='idx_memory_items_status_imp_id'",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            (uv, i1, i2)
        };
        assert_eq!(uv, 2);
        assert_eq!(idx_norm, 1);
        assert_eq!(idx_imp, 1);

        // touch_memory_access yalnızca UPDATE çalıştırmalı, FTS backfill (NOT IN) taraması yapmamalı
        with_db_write(&db, |conn| {
            conn.execute("DELETE FROM memory_items_fts WHERE rowid = ?1", params![id1])?;
            Ok(())
        })
        .unwrap();
        touch_memory_access(&db, &[id1]);
        let (acc, fts_cnt): (i64, i64) = {
            let conn = open_sqlite_ro(&db).unwrap();
            let acc: i64 = conn
                .query_row("SELECT access_count FROM memory_items WHERE id = ?1", params![id1], |r| r.get(0))
                .unwrap();
            let fts_cnt: i64 = conn
                .query_row("SELECT COUNT(*) FROM memory_items_fts WHERE rowid = ?1", params![id1], |r| r.get(0))
                .unwrap();
            (acc, fts_cnt)
        };
        assert_eq!(acc, 1);
        assert_eq!(fts_cnt, 0, "touch_memory_access FTS backfill taraması yapmamalı");

        // delete_memory hem memory_items hem memory_items_fts satırını tek transaction'da silmeli
        let id2 = add_memory_scoped(&db, "Silinecek FTS kaydı", "test", "sil", 0.5, "").unwrap();
        assert_eq!(delete_memory(&db, id2).unwrap(), 1);
        let fts_after: i64 = open_sqlite_ro(&db)
            .unwrap()
            .query_row("SELECT COUNT(*) FROM memory_items_fts WHERE rowid = ?1", params![id2], |r| r.get(0))
            .unwrap();
        assert_eq!(fts_after, 0);

        // save_web_metrics başarısız yazmada web_metrics_cache'i zehirlememeli
        let bad_metrics_dir = base.join("metrics_as_dir");
        std::fs::create_dir_all(&bad_metrics_dir).unwrap();
        let mut m = Map::new();
        m.insert("hits".into(), json!(99));
        save_web_metrics(&bad_metrics_dir, &m);
        assert!(load_web_metrics(&bad_metrics_dir).is_empty());

        let _ = std::fs::remove_dir_all(&base);
    }
}

pub mod extras;
pub mod sqlite_gate;
pub use extras::{build_skill_catalog, resolve_skill_mentions, CharacterCard, CharacterStore, LibraryStore};
pub use sqlite_gate::{open_sqlite_wal, with_db_write};

use rusqlite::{params, Connection, OpenFlags};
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

/// Türkçe büyük `İ` harfi `to_lowercase()` sonrası `i\u{0307}` ürettiği için birleştirici noktayı temizler.
pub(crate) fn normalize_tr_lower(s: &str) -> String {
    s.to_lowercase().replace('\u{0307}', "")
}

pub fn open_sqlite_ro(path: &Path) -> Result<Connection, rusqlite::Error> {
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    let _ = conn.busy_timeout(std::time::Duration::from_millis(5000));
    let _ = conn.execute_batch("PRAGMA temp_store = MEMORY; PRAGMA cache_size = -4000;");
    Ok(conn)
}

pub fn load_web_metrics(path: &Path) -> Map<String, Value> {
    fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default()
}

pub fn save_web_metrics(path: &Path, map: &Map<String, Value>) {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let tmp = path.with_extension(format!(
        "tmp.{}.{}",
        std::process::id(),
        minus_core::now_ms()
    ));
    if let Ok(s) = serde_json::to_string_pretty(&Value::Object(map.clone())) {
        if fs::write(&tmp, &s).is_ok() {
            if fs::rename(&tmp, path).is_err() {
                let _ = fs::remove_file(&tmp);
                let _ = fs::write(path, s);
            }
        }
    }
}

pub(crate) fn ensure_memory_workspace_column(conn: &Connection) {
    if !table_exists(conn, "memory_items") {
        return;
    }
    let has_col = conn
        .prepare("PRAGMA table_info(memory_items)")
        .ok()
        .and_then(|mut stmt| {
            stmt.query_map([], |r| r.get::<_, String>(1))
                .ok()
                .map(|rows| rows.flatten().any(|n| n == "workspace"))
        })
        .unwrap_or(false);
    if !has_col {
        let _ = conn.execute_batch("ALTER TABLE memory_items ADD COLUMN workspace TEXT NOT NULL DEFAULT '';");
    }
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
    let ws_norm = normalize_tr_lower(workspace.trim());
    let s_low = normalize_tr_lower(search);
    let mut items = Vec::new();
    if !db_path.exists() || limit == 0 {
        return items;
    }
    if let Ok(conn) = open_sqlite_ro(db_path) {
        let use_items = table_exists(&conn, "memory_items");
        let has_cat = !category.is_empty();
        let scan_limit: i64 = if s_low.is_empty() {
            limit as i64
        } else {
            (limit.saturating_mul(20)).max(2000) as i64
        };
        let has_ws_col = use_items
            && conn
                .prepare("PRAGMA table_info(memory_items)")
                .ok()
                .and_then(|mut s| {
                    s.query_map([], |r| r.get::<_, String>(1))
                        .ok()
                        .map(|rows| rows.flatten().any(|n| n == "workspace"))
                })
                .unwrap_or(false);
        let sql = if use_items {
            let ws_sel = if has_ws_col { "COALESCE(workspace, '')" } else { "''" };
            if has_cat {
                format!("SELECT id, content, category, keywords, importance, created_at, memory_type, status, {ws_sel} FROM memory_items WHERE status = 'active' AND category = ?1 ORDER BY importance DESC, id DESC LIMIT ?2")
            } else {
                format!("SELECT id, content, category, keywords, importance, created_at, memory_type, status, {ws_sel} FROM memory_items WHERE status = 'active' ORDER BY importance DESC, id DESC LIMIT ?1")
            }
        } else if table_exists(&conn, "memories") {
            if has_cat {
                "SELECT id, content, category, keywords, importance, created_at, 'semantic', 'active', '' FROM memories WHERE category = ?1 ORDER BY id DESC LIMIT ?2".to_string()
            } else {
                "SELECT id, content, category, keywords, importance, created_at, 'semantic', 'active', '' FROM memories ORDER BY id DESC LIMIT ?1".to_string()
            }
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
                ))
            };
            let rows_res = if has_cat {
                stmt.query_map(params![category, scan_limit], map_row)
            } else {
                stmt.query_map(params![scan_limit], map_row)
            };
            let mut ws_matched: Vec<Value> = Vec::new();
            let mut global_matched: Vec<Value> = Vec::new();
            if let Ok(rows) = rows_res {
                for (id, content, cat, keywords, importance, created_at, memory_type, status, row_ws) in
                    rows.flatten()
                {
                    if !s_low.is_empty()
                        && !normalize_tr_lower(&content).contains(&s_low)
                        && !normalize_tr_lower(&keywords).contains(&s_low)
                    {
                        continue;
                    }
                    let row_ws_norm = normalize_tr_lower(row_ws.trim());
                    if !ws_norm.is_empty() && !row_ws_norm.is_empty() && row_ws_norm != ws_norm {
                        continue;
                    }
                    let obj = json!({
                        "id": id,
                        "content": content,
                        "category": cat,
                        "keywords": keywords,
                        "importance": importance,
                        "created_at": created_at,
                        "memory_type": memory_type,
                        "status": status,
                        "workspace": row_ws
                    });
                    if !ws_norm.is_empty() && row_ws_norm == ws_norm {
                        ws_matched.push(obj);
                    } else {
                        global_matched.push(obj);
                    }
                    if ws_matched.len() + global_matched.len() >= limit.saturating_mul(2) {
                        break;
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
    let ws_clean = workspace.trim();
    with_db_write(db_path, |conn| {
        if table_exists(conn, "memory_items") {
            ensure_memory_workspace_column(conn);
            let norm = normalize_tr_lower(content.trim());
            if let Ok((existing_id, existing_kw)) = conn.query_row(
                "SELECT id, COALESCE(keywords, '') FROM memory_items
                 WHERE status = 'active' AND normalized_content = ?1
                 ORDER BY id DESC LIMIT 1",
                params![norm],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)),
            ) {
                let merged_kw = if keywords.trim().is_empty() {
                    existing_kw
                } else if existing_kw.trim().is_empty() {
                    keywords.trim().to_string()
                } else {
                    let mut parts: Vec<String> = existing_kw
                        .split(',')
                        .chain(keywords.split(','))
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .collect();
                    parts.sort();
                    parts.dedup();
                    parts.join(", ")
                };
                conn.execute(
                    "UPDATE memory_items
                     SET importance = MAX(importance, ?1), keywords = ?2, workspace = CASE WHEN ?3 != '' THEN ?3 ELSE workspace END, updated_at = datetime('now')
                     WHERE id = ?4",
                    params![importance, merged_kw, ws_clean, existing_id],
                )?;
                return Ok(existing_id);
            }
            conn.execute(
                "INSERT INTO memory_items (memory_type, category, content, normalized_content, keywords, importance, confidence, status, workspace, valid_from, created_at, updated_at) \
                 VALUES ('semantic', ?1, ?2, ?3, ?4, ?5, 0.8, 'active', ?6, datetime('now'), datetime('now'), datetime('now'))",
                params![category, content, norm, keywords, importance, ws_clean],
            )?;
        } else {
            conn.execute(
                "INSERT INTO memories (content, category, keywords, importance, created_at) VALUES (?1, ?2, ?3, ?4, datetime('now'))",
                params![content, category, keywords, importance],
            )?;
        }
        Ok(conn.last_insert_rowid())
    })
}

pub fn delete_memory(db_path: &Path, id: i64) -> Result<usize, String> {
    with_db_write(db_path, |conn| {
        if table_exists(conn, "memory_items") {
            conn.execute("DELETE FROM memory_items WHERE id = ?1", params![id])
        } else {
            conn.execute("DELETE FROM memories WHERE id = ?1", params![id])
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
    with_db_write(db_path, |conn| {
        let tx = conn.transaction()?;
        let mut old_cat = "genel".to_string();
        let mut old_imp = 0.7f64;
        let mut old_kw = String::new();
        let use_items = table_exists(&tx, "memory_items");
        if use_items {
            if let Ok((c, imp, kw)) = tx.query_row(
                "SELECT COALESCE(category, 'genel'), COALESCE(importance, 0.7), COALESCE(keywords, '')
                 FROM memory_items WHERE id = ?1",
                params![old_id],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, f64>(1)?, r.get::<_, String>(2)?)),
            ) {
                old_cat = c;
                old_imp = imp;
                old_kw = kw;
            }
            tx.execute(
                "UPDATE memory_items SET status = 'superseded', updated_at = datetime('now') WHERE id = ?1",
                params![old_id],
            )?;
        }
        let final_cat = category.unwrap_or(&old_cat);
        let final_imp = importance.unwrap_or(old_imp);
        let new_id = if use_items {
            let norm = normalize_tr_lower(new_content.trim());
            if let Ok(existing_id) = tx.query_row(
                "SELECT id FROM memory_items WHERE status = 'active' AND normalized_content = ?1 ORDER BY id DESC LIMIT 1",
                params![norm],
                |r| r.get::<_, i64>(0),
            ) {
                tx.execute(
                    "UPDATE memory_items SET importance = MAX(importance, ?1), updated_at = datetime('now') WHERE id = ?2",
                    params![final_imp, existing_id],
                )?;
                existing_id
            } else {
                tx.execute(
                    "INSERT INTO memory_items (memory_type, category, content, normalized_content, keywords, importance, confidence, status, valid_from, created_at, updated_at) \
                     VALUES ('semantic', ?1, ?2, ?3, ?4, ?5, 0.8, 'active', datetime('now'), datetime('now'), datetime('now'))",
                    params![final_cat, new_content, norm, old_kw, final_imp],
                )?;
                tx.last_insert_rowid()
            }
        } else {
            tx.execute(
                "INSERT INTO memories (content, category, keywords, importance, created_at) VALUES (?1, ?2, ?3, ?4, datetime('now'))",
                params![new_content, final_cat, old_kw, final_imp],
            )?;
            tx.last_insert_rowid()
        };
        tx.commit()?;
        Ok(new_id)
    })
}


pub mod context;
pub mod graph;
pub mod maintenance;
pub mod notes_skills;
pub use context::{
    build_auto_context, build_prompt_context, build_prompt_context_hybrid,
    build_session_start_context,
};
pub use graph::{
    delete_memory_edge, query_memory_edges, set_memory_embedding, upsert_memory_edge,
};
use graph::{cosine_sim_f32, decode_f32_le_bytes};
pub use maintenance::{
    backup_memory_db, clean_old_images, prune_old_memories, retention_clean_sessions,
    retention_find_old_sessions,
};
pub use notes_skills::{
    delete_skill, list_notes, list_skills, read_note, save_global_summary, save_note, save_skill,
};

#[cfg(test)]
mod lib_tests {
    use super::*;

    #[test]
    fn web_metrics_roundtrip_and_corrupt_json_recovery() {
        let tmp = std::env::temp_dir().join(format!("minus_mem_metrics_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let p = tmp.join("web_metrics.json");

        let mut map = Map::new();
        map.insert("s1".into(), json!({ "context_len": 14500, "title": "Test" }));
        save_web_metrics(&p, &map);

        let loaded = load_web_metrics(&p);
        assert_eq!(loaded["s1"]["context_len"], json!(14500));

        // Bozuk JSON dosyası panik atmadan boş harita döndürmeli
        fs::write(&p, "{bozuk json!!!").unwrap();
        assert!(load_web_metrics(&p).is_empty());

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn memory_dedup_workspace_scoping_turkish_search_and_supersede() {
        let tmp = std::env::temp_dir().join(format!("minus_mem_scope_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let _ = fs::create_dir_all(&tmp);
        let db = tmp.join("memory.db");
        with_db_write(&db, |conn| {
            conn.execute_batch(
                "CREATE TABLE memory_items (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    memory_type TEXT,
                    category TEXT,
                    content TEXT,
                    normalized_content TEXT,
                    keywords TEXT,
                    importance REAL,
                    confidence REAL,
                    status TEXT,
                    valid_from TEXT,
                    created_at TEXT,
                    updated_at TEXT
                );",
            )
        })
        .unwrap();

        let id1 = add_memory_scoped(&db, "İstanbul projesi Rust kullanıyor", "proje", "rust", 0.6, "ws_alpha").unwrap();
        let id1_dup = add_memory_scoped(&db, "istanbul projesi rust kullanıyor", "proje", "cargo", 0.9, "ws_alpha").unwrap();
        assert_eq!(id1, id1_dup, "Aynı normalize içerik tekilleştirilmeli");

        let _id2 = add_memory_scoped(&db, "Beta projesi Python kullanıyor", "proje", "python", 0.7, "ws_beta").unwrap();
        let _id_global = add_memory_scoped(&db, "Genel tercih: kısa yanıt", "tercih", "stil", 0.8, "").unwrap();

        // Türkçe büyük İ / küçük i arama eşleşmeli ve workspace izolasyonu çalışmalı
        let alpha_hits = list_memories_scoped(&db, "istanbul", "", "ws_alpha", 10);
        assert_eq!(alpha_hits.len(), 1);
        assert_eq!(alpha_hits[0]["importance"], json!(0.9));
        assert!(alpha_hits[0]["keywords"].as_str().unwrap().contains("cargo"));

        let alpha_all = list_memories_scoped(&db, "", "", "ws_alpha", 10);
        assert_eq!(alpha_all.len(), 2, "ws_alpha + global görünmeli, ws_beta gizlenmeli");
        assert!(alpha_all.iter().all(|m| m["workspace"] != "ws_beta"));

        // Supersede eski kaydı pasifleştirip yeni kaydı aktif etmeli
        let new_id = supersede_memory(&db, id1, "İstanbul projesi Rust 2024 sürümüne geçti", None, Some(0.95)).unwrap();
        assert_ne!(new_id, id1);
        let active_after = list_memories_scoped(&db, "2024", "", "", 10);
        assert_eq!(active_after.len(), 1);

        let deleted = delete_memory(&db, new_id).unwrap();
        assert_eq!(deleted, 1);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn notes_and_skills_crud_and_traversal_safety() {
        let tmp = std::env::temp_dir().join(format!("minus_mem_ns_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let notes_dir = tmp.join("notlar");
        let skills_dir = tmp.join("skills");

        let saved_name = save_note(&notes_dir, "toplanti", "# Notlar\nMadde 1").unwrap();
        assert!(saved_name.ends_with(".md"));
        assert_eq!(read_note(&notes_dir, &saved_name).unwrap(), "# Notlar\nMadde 1");
        assert!(!list_notes(&notes_dir).is_empty());
        assert!(read_note(&notes_dir, "../kacak.md").is_err());

        save_skill(&skills_dir, "rust_audit", "Kod denetim becerisi").unwrap();
        let skills = list_skills(&skills_dir);
        assert!(skills.iter().any(|s| s["name"] == "rust_audit"));
        assert!(delete_skill(&skills_dir, "rust_audit").is_ok());
        assert!(!list_skills(&skills_dir).iter().any(|s| s["name"] == "rust_audit"));

        let _ = fs::remove_dir_all(&tmp);
    }
}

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
}

use crate::{normalize_tr_lower, open_sqlite_ro, table_exists, today_ymd, truncate_chars, with_db_write, MAX_BACKUPS};
use minus_core::now_ms;
use rusqlite::params;
use serde_json::{json, Value};
use std::{
    fs,
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};
fn next_tmp_seq() -> u64 {
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

fn is_valid_backup_entry(path: &Path, name: &str) -> bool {
    if let Some(ymd) = name.strip_prefix("minus-memory-") {
        if let Some(rest) = ymd.strip_prefix("yedek-") {
            return path.is_file()
                && rest
                    .strip_suffix(".db")
                    .is_some_and(|mid| !mid.is_empty() && mid.bytes().all(|b| b.is_ascii_digit() || b == b'-'));
        }
        return path.is_dir() && ymd.len() == 8 && ymd.bytes().all(|b| b.is_ascii_digit());
    }
    false
}

pub fn backup_memory_db(db_path: &Path, backup_dir: &Path) -> Result<String, String> {
    if !db_path.exists() {
        return Err("Hafıza veritabanı bulunamadı".into());
    }
    fs::create_dir_all(backup_dir).map_err(|e| e.to_string())?;
    let etiket = today_ymd();
    let hedef_dir = backup_dir.join(format!("minus-memory-{etiket}"));
    fs::create_dir_all(&hedef_dir).map_err(|e| e.to_string())?;
    let dest = hedef_dir.join("minus-memory.db");
    let pid = std::process::id();
    let tmp_dest = hedef_dir.join(format!("minus-memory.{pid}.{}.tmp", next_tmp_seq()));
    let _ = fs::remove_file(&tmp_dest);

    let prune_buckets = || {
        if let Ok(entries) = fs::read_dir(backup_dir) {
            let mut all_backups: Vec<(SystemTime, std::ffi::OsString, std::path::PathBuf)> = Vec::new();
            for e in entries.flatten() {
                let p = e.path();
                let fname = e.file_name();
                let name = fname.to_string_lossy();
                if is_valid_backup_entry(&p, &name) {
                    let mtime = e
                        .metadata()
                        .and_then(|m| m.modified())
                        .unwrap_or(UNIX_EPOCH);
                    all_backups.push((mtime, fname, p));
                }
            }
            all_backups.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
            for (_, _, p) in all_backups.into_iter().skip(MAX_BACKUPS) {
                if p.is_dir() {
                    let _ = fs::remove_dir_all(p);
                } else {
                    let _ = fs::remove_file(p);
                }
            }
        }
    };

    // Yazma kapısı altında WAL checkpoint + atomik geçici dosyaya VACUUM INTO + sync_all + atomic_replace_file
    let vacuum_res = with_db_write(db_path, |conn| {
        let _ = conn.execute_batch("PRAGMA wal_checkpoint(PASSIVE);");
        let dest_sql = tmp_dest.to_string_lossy().replace('\'', "''");
        conn.execute_batch(&format!("VACUUM INTO '{dest_sql}'"))?;
        Ok(())
    });
    if vacuum_res.is_ok() && tmp_dest.exists() {
        let replace_res = crate::sync_file_path(&tmp_dest)
            .and_then(|()| crate::atomic_replace_file(&tmp_dest, &dest));
        if replace_res.is_ok() {
            prune_buckets();
            return Ok(dest.to_string_lossy().to_string());
        }
    }
    let _ = fs::remove_file(&tmp_dest);

    // Fallback: with_db_write kilidi altında checked wal_checkpoint(TRUNCATE) + tmp kopya + sync_all + atomik rename
    let fallback = backup_dir.join(format!("minus-memory-yedek-{}-{}.db", now_ms(), next_tmp_seq()));
    let tmp_fallback = backup_dir.join(format!(".minus-memory-yedek.{pid}.{}.tmp", next_tmp_seq()));
    let _ = fs::remove_file(&tmp_fallback);
    let fb_res = with_db_write(db_path, |conn| {
        let busy: i64 = conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| r.get(0))?;
        if busy != 0 {
            return Err(rusqlite::Error::SqliteFailure(
                rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_BUSY),
                Some("wal_checkpoint(TRUNCATE) busy".to_string()),
            ));
        }
        fs::copy(db_path, &tmp_fallback)
            .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
        crate::sync_file_path(&tmp_fallback)
            .and_then(|()| crate::atomic_replace_file(&tmp_fallback, &fallback))
            .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
        Ok(())
    });
    if let Err(e) = fb_res {
        let _ = fs::remove_file(&tmp_fallback);
        return Err(e);
    }
    prune_buckets();
    Ok(fallback.to_string_lossy().to_string())
}

/// Eski ve düşük önem puanlı kayıtları temizler (Aşama 4.3 retention).
/// Güvenlik için `max_age_days` en az 1 gün olarak uygulanır.
pub fn prune_old_memories(db_path: &Path, max_age_days: i64, max_importance: f64) -> usize {
    if !db_path.exists() {
        return 0;
    }
    let safe_days = max_age_days.max(1);
    let safe_imp = if max_importance.is_finite() {
        max_importance.clamp(0.0, 1.0)
    } else {
        0.4
    };
    let modifier = format!("-{safe_days} days");
    with_db_write(db_path, |conn| {
        if table_exists(conn, "memory_items") {
            let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            let sql = "DELETE FROM memory_items WHERE (importance < ?1 OR status != 'active') AND created_at < datetime('now', ?2)";
            let n = tx.execute(sql, params![safe_imp, modifier])?;
            if n > 0 && table_exists(&tx, "memory_items_fts") {
                tx.execute(
                    "DELETE FROM memory_items_fts WHERE rowid NOT IN (SELECT id FROM memory_items WHERE status = 'active')",
                    [],
                )?;
            }
            tx.commit()?;
            Ok(n)
        } else if table_exists(conn, "memories") {
            let sql = "DELETE FROM memories WHERE importance < ?1 AND created_at < datetime('now', ?2)";
            conn.execute(sql, params![safe_imp, modifier])
        } else {
            Ok(0)
        }
    })
    .unwrap_or(0)
}

/// Sıkıştırma (compact) veya oturum dönüm noktalarında kalıcı epizodik kayıt (`episodes`) ekler.
pub fn record_memory_episode(
    db_path: &Path,
    session_id: &str,
    title: &str,
    summary: &str,
) -> Result<i64, String> {
    let sum_clean = summary.trim();
    if sum_clean.is_empty() {
        return Err("Epizot özeti boş olamaz".into());
    }
    let title_clean = {
        let t = title.trim();
        if t.is_empty() {
            format!("Oturum Sıkıştırma ({})", session_id.trim())
        } else {
            t.to_string()
        }
    };
    let (sum_short, _) = truncate_chars(sum_clean, 1800);
    with_db_write(db_path, |conn| {
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS episodes (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                title TEXT,
                summary TEXT,
                event_date TEXT,
                created_at TEXT
            );",
        )?;
        let cols: Vec<String> = conn
            .prepare("PRAGMA table_info(episodes)")
            .ok()
            .and_then(|mut s| s.query_map([], |r| r.get::<_, String>(1)).ok().map(|rs| rs.flatten().collect()))
            .unwrap_or_default();
        if !cols.iter().any(|c| c == "event_date") {
            let _ = conn.execute_batch("ALTER TABLE episodes ADD COLUMN event_date TEXT;");
        }
        let has_session_id = cols.iter().any(|c| c == "session_id");
        if has_session_id {
            conn.execute(
                "INSERT INTO episodes (session_id, title, summary, event_date, created_at) VALUES (?1, ?2, ?3, date('now'), datetime('now'))",
                params![session_id.trim(), title_clean, sum_short],
            )?;
        } else {
            conn.execute(
                "INSERT INTO episodes (title, summary, event_date, created_at) VALUES (?1, ?2, date('now'), datetime('now'))",
                params![title_clean, sum_short],
            )?;
        }
        Ok(conn.last_insert_rowid())
    })
}

/// Geçmiş sohbet oturumları (`sessions` + `session_items`) içinde Türkçe `İ/ı`-duyarsız tam metin araması yapar.
pub fn search_sessions_history(session_db: &Path, query: &str, limit: usize) -> Vec<Value> {
    if limit == 0 || !session_db.exists() {
        return Vec::new();
    }
    let q_norm = normalize_tr_lower(query.trim());
    if q_norm.is_empty() {
        return Vec::new();
    }
    let tokens: Vec<String> = q_norm
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 2)
        .map(|w| w.to_string())
        .collect();
    if tokens.is_empty() {
        return Vec::new();
    }
    let Ok(conn) = open_sqlite_ro(session_db) else {
        return Vec::new();
    };
    if !table_exists(&conn, "sessions") || !table_exists(&conn, "session_items") {
        return Vec::new();
    }
    let mut session_meta: std::collections::HashMap<String, (String, String)> = std::collections::HashMap::new();
    if let Ok(mut st) = conn.prepare("SELECT id, COALESCE(title, ''), COALESCE(created_at, '') FROM sessions")
        && let Ok(rows) = st.query_map([], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))
        }) {
            for (id, title, created_at) in rows.flatten() {
                session_meta.insert(id, (title, created_at));
            }
        }

    let mut best_by_session: std::collections::HashMap<String, (f64, Value)> = std::collections::HashMap::new();

    // 1) Başlık eşleşmeleri
    for (sid, (title, created_at)) in &session_meta {
        let t_norm = normalize_tr_lower(title);
        let mut score = 0.0f64;
        if t_norm.contains(&q_norm) {
            score += 4.0;
        }
        for tok in &tokens {
            if t_norm.contains(tok.as_str()) {
                score += 2.0;
            }
        }
        if score > 0.0 {
            best_by_session.insert(
                sid.clone(),
                (
                    score,
                    json!({
                        "session_id": sid,
                        "title": title,
                        "created_at": created_at,
                        "matched_in": "title",
                        "snippet": title,
                        "score": score
                    }),
                ),
            );
        }
    }

    // 2) Mesaj ve özet içerikleri (silinmiş oturumların yetim satırlarını SQL JOIN ile ele,
    // 4000 erken kesme sınırını aşan eski oturumların da bulunabilmesi için yüksek tavan kullan).
    if let Ok(mut st) = conn.prepare(
        "SELECT i.session_id, i.item_type, COALESCE(i.summary_text, ''), COALESCE(i.message_json, '')
         FROM session_items i
         INNER JOIN sessions s ON s.id = i.session_id
         ORDER BY i.id DESC LIMIT 50000",
    )
        && let Ok(rows) = st.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1).unwrap_or_default(),
                r.get::<_, String>(2).unwrap_or_default(),
                r.get::<_, String>(3).unwrap_or_default(),
            ))
        }) {
            for (sid, item_type, sum_text, msg_json) in rows.flatten() {
                if !session_meta.contains_key(&sid) {
                    continue;
                }
                let text = if item_type == "summary" && !sum_text.trim().is_empty() {
                    sum_text
                } else if !msg_json.trim().is_empty() {
                    serde_json::from_str::<Value>(&msg_json)
                        .ok()
                        .and_then(|v| {
                            if let Some(s) = v.get("content").and_then(|c| c.as_str()) {
                                Some(s.to_string())
                            } else if let Some(arr) = v.get("content").and_then(|c| c.as_array()) {
                                Some(
                                    arr.iter()
                                        .filter_map(|p| p.get("text").and_then(|t| t.as_str()))
                                        .collect::<Vec<_>>()
                                        .join(" "),
                                )
                            } else {
                                v.get("multi_content").and_then(|a| a.as_array()).map(|arr| {
                                    arr.iter()
                                        .filter_map(|p| p.get("text").and_then(|t| t.as_str()))
                                        .collect::<Vec<_>>()
                                        .join(" ")
                                })
                            }
                        })
                        .unwrap_or_default()
                } else {
                    String::new()
                };
                if text.trim().is_empty() {
                    continue;
                }
                let norm = normalize_tr_lower(&text);
                let mut score = 0.0f64;
                let mut matched_tokens = 0usize;
                if norm.contains(&q_norm) {
                    score += 5.0;
                }
                for tok in &tokens {
                    if norm.contains(tok.as_str()) {
                        matched_tokens += 1;
                        score += 2.0;
                    }
                }
                if score <= 0.0 || (tokens.len() >= 2 && matched_tokens == 0) {
                    continue;
                }
                if item_type == "summary" {
                    score += 1.0;
                }
                let (title, created_at) = session_meta
                    .get(&sid)
                    .cloned()
                    .unwrap_or_else(|| (sid.clone(), String::new()));
                let snippet = text
                    .lines()
                    .find(|l| {
                        let ln = normalize_tr_lower(l);
                        ln.contains(&q_norm) || tokens.iter().any(|t| ln.contains(t.as_str()))
                    })
                    .map(|l| l.trim())
                    .unwrap_or_else(|| text.trim());
                let (snippet_cut, _) = truncate_chars(snippet, 220);
                let should_replace = best_by_session
                    .get(&sid)
                    .map(|(prev, _)| score > *prev)
                    .unwrap_or(true);
                if should_replace {
                    best_by_session.insert(
                        sid.clone(),
                        (
                            score,
                            json!({
                                "session_id": sid,
                                "title": title,
                                "created_at": created_at,
                                "matched_in": if item_type == "summary" { "summary" } else { "message" },
                                "snippet": snippet_cut,
                                "score": score
                            }),
                        ),
                    );
                }
            }
        }

    let mut scored: Vec<(f64, Value)> = best_by_session.into_values().collect();
    scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    scored
        .into_iter()
        .take(limit.clamp(1, 50))
        .map(|(_, v)| v)
        .collect()
}

/// `retention.py` (`eskiyi_bul`) birebir Rust karşılığı:
/// `max_age_days` günden eski VE `summary_text`'i dolu olan oturumları bulur.
/// Özetsiz oturumlara ASLA dokunulmaz.
pub fn retention_find_old_sessions(session_db: &Path, max_age_days: i64) -> Vec<(String, String)> {
    if max_age_days <= 0 || !session_db.exists() {
        return Vec::new();
    }
    let Ok(conn) = open_sqlite_ro(session_db) else {
        return Vec::new();
    };
    let modifier = format!("-{max_age_days} days");
    let sql = "SELECT s.id, COALESCE(NULLIF(s.title,''), s.id) FROM sessions s \
               WHERE datetime(s.created_at) < datetime('now', ?1) \
               AND EXISTS (SELECT 1 FROM session_items i WHERE i.session_id = s.id AND i.item_type='summary' \
               AND i.summary_text IS NOT NULL AND i.summary_text != '') \
               ORDER BY s.created_at";
    let mut out = Vec::new();
    if let Ok(mut stmt) = conn.prepare(sql)
        && let Ok(rows) = stmt.query_map(params![modifier], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        }) {
            for row in rows.flatten() {
                out.push(row);
            }
        }
    out
}

/// `retention.py` (`temizle`) birebir Rust karşılığı:
/// - `dry_run = true` ise silmez, yalnızca silinecek oturum listesini döner.
/// - Önce tutarlı yedek (`session.db-YYYYMMDD.db`) alır.
/// - `session_items` satırlarını siler, `sessions` satırlarını (başlık/meta) korur.
/// - WAL checkpoint + `VACUUM` çalıştırır ve `max_age_days` günden eski yedekleri temizler.
pub fn retention_clean_sessions(
    session_db: &Path,
    backup_dir: &Path,
    max_age_days: i64,
    dry_run: bool,
) -> Value {
    retention_clean_sessions_excluding(
        session_db,
        backup_dir,
        max_age_days,
        dry_run,
        &std::collections::HashSet::new(),
    )
}

pub fn retention_clean_sessions_excluding(
    session_db: &Path,
    backup_dir: &Path,
    max_age_days: i64,
    dry_run: bool,
    skip_ids: &std::collections::HashSet<String>,
) -> Value {
    let targets: Vec<(String, String)> = retention_find_old_sessions(session_db, max_age_days)
        .into_iter()
        .filter(|(id, _)| !skip_ids.contains(id))
        .collect();
    if targets.is_empty() || dry_run {
        let preview: Vec<Value> = targets
            .iter()
            .map(|(id, title)| json!({ "id": id, "title": title }))
            .collect();
        return json!({
            "ok": true,
            "dry_run": dry_run,
            "sessions": targets.len(),
            "deleted_items": 0,
            "stale_backups_removed": 0,
            "targets": preview
        });
    }

    if let Err(e) = fs::create_dir_all(backup_dir) {
        return json!({
            "ok": false,
            "dry_run": false,
            "error": format!("Yedek klasörü oluşturulamadı: {e}"),
            "sessions": targets.len(),
            "deleted_items": 0,
            "stale_backups_removed": 0
        });
    }
    let backup_path = backup_dir.join(format!("session.db-{}.db", today_ymd()));
    if !backup_path.exists() {
        let pid = std::process::id();
        let tmp_backup = backup_dir.join(format!("session.db-{}.tmp.{}.{}", today_ymd(), pid, next_tmp_seq()));
        let _ = fs::remove_file(&tmp_backup);

        let vac_ok = with_db_write(session_db, |conn| {
            let _ = conn.execute_batch("PRAGMA wal_checkpoint(PASSIVE);");
            let p = tmp_backup.to_string_lossy().replace('\'', "''");
            conn.execute_batch(&format!("VACUUM INTO '{p}'"))?;
            Ok(())
        })
        .is_ok()
            && tmp_backup.exists()
            && crate::sync_file_path(&tmp_backup)
                .and_then(|()| crate::atomic_replace_file(&tmp_backup, &backup_path))
                .is_ok();

        if !vac_ok {
            let _ = fs::remove_file(&tmp_backup);
            let fb_res = with_db_write(session_db, |conn| {
                let busy: i64 = conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| r.get(0))?;
                if busy != 0 {
                    return Err(rusqlite::Error::SqliteFailure(
                        rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_BUSY),
                        Some("wal_checkpoint(TRUNCATE) busy".to_string()),
                    ));
                }
                fs::copy(session_db, &tmp_backup)
                    .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
                crate::sync_file_path(&tmp_backup)
                    .and_then(|()| crate::atomic_replace_file(&tmp_backup, &backup_path))
                    .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
                Ok(())
            });
            if let Err(err) = fb_res {
                let _ = fs::remove_file(&tmp_backup);
                return json!({
                    "ok": false,
                    "dry_run": false,
                    "error": format!("Oturum yedeği alınamadı, silme iptal edildi: {err}"),
                    "sessions": targets.len(),
                    "deleted_items": 0,
                    "stale_backups_removed": 0
                });
            }
        }
    }

    let deleted_items = match with_db_write(session_db, |conn| {
        let busy: i64 = conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| r.get(0))?;
        if busy != 0 {
            return Err(rusqlite::Error::SqliteFailure(
                rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_BUSY),
                Some("wal_checkpoint(TRUNCATE) busy".to_string()),
            ));
        }
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let mut count = 0usize;
        for (sid, _) in &targets {
            count += tx.execute(
                "DELETE FROM session_items WHERE session_id = ?1",
                params![sid],
            )?;
        }
        tx.commit()?;
        let _ = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE); VACUUM;");
        Ok(count)
    }) {
        Ok(n) => n,
        Err(e) => {
            return json!({
                "ok": false,
                "dry_run": false,
                "error": format!("Oturum öğeleri silinemedi: {e}"),
                "sessions": targets.len(),
                "deleted_items": 0,
                "backup": backup_path.to_string_lossy(),
                "stale_backups_removed": 0
            });
        }
    };

    let mut stale_backups_removed = 0usize;
    let cutoff = SystemTime::now()
        .checked_sub(std::time::Duration::from_secs(
            (max_age_days.max(1) as u64) * 86_400,
        ))
        .unwrap_or(UNIX_EPOCH);
    if let Ok(entries) = fs::read_dir(backup_dir) {
        for e in entries.flatten() {
            let p = e.path();
            let fname = e.file_name().to_string_lossy().to_string();
            if p.is_file() && fname.starts_with("session.db-")
                && let Ok(meta) = e.metadata()
                    && let Ok(mod_time) = meta.modified()
                        && mod_time < cutoff && fs::remove_file(&p).is_ok() {
                            stale_backups_removed += 1;
                        }
        }
    }

    let cleaned_ids: Vec<String> = targets.iter().map(|(id, _)| id.clone()).collect();
    json!({
        "ok": true,
        "dry_run": false,
        "sessions": targets.len(),
        "cleaned_ids": cleaned_ids,
        "deleted_items": deleted_items,
        "backup": backup_path.to_string_lossy(),
        "stale_backups_removed": stale_backups_removed
    })
}

/// `hooks/goruntu_temizle.py` birebir Rust karşılığı:
/// `session_items.message_json` içindeki `image_url` ve `image/*` `document` parçalarını
/// `{"type": "text", "text": "[ekran goruntusu silindi]"}` ile değiştirir.
pub fn clean_old_images(
    session_db: &Path,
    max_age_hours: f64,
    session_id: Option<&str>,
) -> Value {
    if !session_db.exists() {
        return json!({ "ok": false, "error": "session_db bulunamadı", "messages": 0, "images_removed": 0, "bytes_saved": 0 });
    }
    let Ok(conn) = open_sqlite_ro(session_db) else {
        return json!({ "ok": false, "error": "session_db açılamadı", "messages": 0, "images_removed": 0, "bytes_saved": 0 });
    };
    let mut rows_to_check: Vec<(i64, String)> = Vec::new();
    let age_secs = (max_age_hours.max(0.0) * 3600.0).round() as i64;
    let age_mod = format!("-{age_secs} seconds");
    let filter_by_age = age_secs > 0 && table_exists(&conn, "sessions");
    let sid_opt = session_id.filter(|s| !s.is_empty());
    let sql = match (sid_opt, filter_by_age) {
        (Some(_), true) => {
            "SELECT i.id, i.message_json FROM session_items i JOIN sessions s ON s.id = i.session_id WHERE (i.message_json LIKE '%\"image_url\"%' OR i.message_json LIKE '%\"image/%') AND i.session_id = ?1 AND datetime(s.created_at) < datetime('now', ?2)"
        }
        (Some(_), false) => {
            "SELECT id, message_json FROM session_items WHERE (message_json LIKE '%\"image_url\"%' OR message_json LIKE '%\"image/%') AND session_id = ?1"
        }
        (None, true) => {
            "SELECT i.id, i.message_json FROM session_items i JOIN sessions s ON s.id = i.session_id WHERE (i.message_json LIKE '%\"image_url\"%' OR i.message_json LIKE '%\"image/%') AND datetime(s.created_at) < datetime('now', ?1)"
        }
        (None, false) => {
            "SELECT id, message_json FROM session_items WHERE (message_json LIKE '%\"image_url\"%' OR message_json LIKE '%\"image/%')"
        }
    };
    if let Ok(mut stmt) = conn.prepare(sql) {
        let collect = |r: &rusqlite::Row<'_>| -> rusqlite::Result<(i64, String)> {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
        };
        match (sid_opt, filter_by_age) {
            (Some(sid), true) => {
                if let Ok(rows) = stmt.query_map(params![sid, age_mod], collect) {
                    for row in rows.flatten() {
                        rows_to_check.push(row);
                    }
                }
            }
            (Some(sid), false) => {
                if let Ok(rows) = stmt.query_map(params![sid], collect) {
                    for row in rows.flatten() {
                        rows_to_check.push(row);
                    }
                }
            }
            (None, true) => {
                if let Ok(rows) = stmt.query_map(params![age_mod], collect) {
                    for row in rows.flatten() {
                        rows_to_check.push(row);
                    }
                }
            }
            (None, false) => {
                if let Ok(rows) = stmt.query_map([], collect) {
                    for row in rows.flatten() {
                        rows_to_check.push(row);
                    }
                }
            }
        }
    }

    drop(conn);

    let placeholder = json!({ "type": "text", "text": "[ekran goruntusu silindi]" });
    let mut updates: Vec<(i64, String, usize, i64)> = Vec::new();

    for (id, raw_json) in rows_to_check {
        let Ok(mut msg) = serde_json::from_str::<Value>(&raw_json) else {
            continue;
        };
        let has_multi = msg.get("multi_content").and_then(|v| v.as_array()).is_some();
        let parts_opt = if has_multi {
            msg.get_mut("multi_content").and_then(|v| v.as_array_mut())
        } else {
            msg.get_mut("content").and_then(|v| v.as_array_mut())
        };
        let Some(parts) = parts_opt else {
            continue;
        };
        let mut removed_here = 0usize;
        for part in parts.iter_mut() {
            let is_image = match part.get("type").and_then(|v| v.as_str()) {
                Some("image_url") => true,
                Some("document") => part
                    .get("document")
                    .and_then(|d| d.get("mime_type").or_else(|| d.get("mimeType")))
                    .and_then(|v| v.as_str())
                    .map(|m| m.starts_with("image/"))
                    .unwrap_or(false),
                _ => false,
            };
            if is_image {
                *part = placeholder.clone();
                removed_here += 1;
            }
        }
        if removed_here == 0 {
            continue;
        }
        if let Ok(new_json) = serde_json::to_string(&msg) {
            let saved = (raw_json.len() as i64) - (new_json.len() as i64);
            updates.push((id, new_json, removed_here, saved));
        }
    }

    const VACUUM_MIN_SAVED_BYTES: i64 = 512 * 1024;
    const VACUUM_MIN_IMAGES: usize = 5;

    match with_db_write(session_db, |wconn| {
        let mut msgs = 0usize;
        let mut imgs = 0usize;
        let mut saved_total = 0i64;
        {
            let tx = wconn.transaction()?;
            for (id, new_json, removed_here, saved) in updates {
                tx.execute(
                    "UPDATE session_items SET message_json = ?1 WHERE id = ?2",
                    params![new_json, id],
                )?;
                msgs += 1;
                imgs += removed_here;
                saved_total += saved;
            }
            tx.commit()?;
        }
        if (saved_total >= VACUUM_MIN_SAVED_BYTES || imgs >= VACUUM_MIN_IMAGES)
            && let Err(e) = wconn.execute_batch("VACUUM;") {
                eprintln!("[minus-maintenance] clean_old_images VACUUM hatası: {e}");
            }
        Ok((msgs, imgs, saved_total))
    }) {
        Ok((messages, images_removed, bytes_saved)) => json!({
            "ok": true,
            "messages": messages,
            "images_removed": images_removed,
            "bytes_saved": bytes_saved.max(0)
        }),
        Err(e) => json!({
            "ok": false,
            "error": e,
            "messages": 0,
            "images_removed": 0,
            "bytes_saved": 0
        }),
    }
}

/// `memory_items` tablosuna kalite skoru ve birleştirme (`merged_into`) sütunlarını idempotent ekler.
pub fn ensure_memory_quality_columns(conn: &rusqlite::Connection) {
    let _ = conn.execute("ALTER TABLE memory_items ADD COLUMN quality_score REAL DEFAULT 0.75", []);
    let _ = conn.execute("ALTER TABLE memory_items ADD COLUMN verified INTEGER DEFAULT 0", []);
    let _ = conn.execute("ALTER TABLE memory_items ADD COLUMN merged_into INTEGER DEFAULT NULL", []);
}

/// Çok sinyalli hafıza kalite skoru:
/// `clamp(0.40 * importance + 0.30 * recency + 0.20 * access_norm + 0.10 * verified, 0.05, 1.0)`
pub fn compute_memory_quality_score(
    importance: f64,
    age_days: f64,
    access_count: i64,
    verified: bool,
) -> f64 {
    let imp = if importance.is_finite() {
        importance.clamp(0.0, 1.0)
    } else {
        0.5
    };
    let recency = 1.0 / (1.0 + age_days.max(0.0) / 30.0);
    let access_norm = (((access_count.max(0) as f64) + 1.0).ln() / 3.0).clamp(0.0, 1.0);
    let ver = if verified { 1.0 } else { 0.0 };
    (0.40 * imp + 0.30 * recency + 0.20 * access_norm + 0.10 * ver).clamp(0.05, 1.0)
}

fn memory_token_set(text: &str) -> std::collections::HashSet<String> {
    normalize_tr_lower(text)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 2)
        .map(|w| w.to_string())
        .collect()
}

fn jaccard_similarity(
    a: &std::collections::HashSet<String>,
    b: &std::collections::HashSet<String>,
) -> f64 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let inter = a.intersection(b).count() as f64;
    let union = a.union(b).count() as f64;
    if union <= 0.0 { 0.0 } else { inter / union }
}

fn merge_keyword_strings(a: &str, b: &str) -> String {
    let mut seen: Vec<String> = Vec::new();
    for raw in [a, b] {
        for tok in raw.split([',', ';', ' ']) {
            let t = tok.trim();
            if !t.is_empty() && !seen.iter().any(|x| x.eq_ignore_ascii_case(t)) {
                seen.push(t.to_string());
                if seen.len() >= 12 {
                    break;
                }
            }
        }
    }
    seen.join(", ")
}

/// Tüm aktif hafıza kayıtlarının `quality_score` değerlerini günceller.
pub fn recompute_quality_scores(db_path: &Path) -> Result<usize, String> {
    if !db_path.exists() {
        return Ok(0);
    }
    with_db_write(db_path, |conn| {
        if !table_exists(conn, "memory_items") {
            return Ok(0);
        }
        ensure_memory_quality_columns(conn);
        let rows: Vec<(i64, f64, i64, i64, String)> = {
            let mut st = conn.prepare(
                "SELECT id, COALESCE(importance, 0.5), COALESCE(access_count, 0), COALESCE(verified, 0),
                        COALESCE(NULLIF(updated_at, ''), COALESCE(created_at, ''))
                 FROM memory_items WHERE status = 'active' AND merged_into IS NULL",
            )?;
            let mapped = st.query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, f64>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, String>(4)?,
                ))
            })?;
            mapped.flatten().collect()
        };
        let mut updated = 0usize;
        for (id, imp, acc, ver, ts) in rows {
            let age = crate::context::age_days_from_sqlite_ts(&ts);
            let q = compute_memory_quality_score(imp, age, acc, ver > 0);
            conn.execute(
                "UPDATE memory_items SET quality_score = ?1 WHERE id = ?2",
                params![q, id],
            )?;
            updated += 1;
        }
        Ok(updated)
    })
}

/// Aynı `workspace` + `category` içindeki benzer (`Jaccard >= 0.82`) aktif hafıza kayıtlarını
/// veri silmeden (`status = 'merged'`, `merged_into = canonical_id`) tekilleştirir ve kalite puanlarını günceller.
pub fn consolidate_memories(db_path: &Path) -> Result<Value, String> {
    if !db_path.exists() {
        return Ok(json!({ "ok": true, "scanned": 0, "merged": 0, "clusters": 0, "quality_updated": 0 }));
    }
    #[derive(Clone)]
    struct RowItem {
        id: i64,
        workspace: String,
        category: String,
        content: String,
        keywords: String,
        importance: f64,
        access_count: i64,
        tokens: std::collections::HashSet<String>,
    }

    let (scanned, merged, clusters) = with_db_write(db_path, |conn| {
        if !table_exists(conn, "memory_items") {
            return Ok((0usize, 0usize, 0usize));
        }
        ensure_memory_quality_columns(conn);
        let items: Vec<RowItem> = {
            let mut st = conn.prepare(
                "SELECT id, COALESCE(workspace, ''), COALESCE(category, 'genel'), COALESCE(content, ''),
                        COALESCE(keywords, ''), COALESCE(importance, 0.5), COALESCE(access_count, 0)
                 FROM memory_items
                 WHERE status = 'active' AND merged_into IS NULL
                 ORDER BY id DESC LIMIT 1000",
            )?;
            let mapped = st.query_map([], |r| {
                let content: String = r.get(3)?;
                let tokens = memory_token_set(&content);
                Ok(RowItem {
                    id: r.get(0)?,
                    workspace: crate::context::normalize_workspace_key(&r.get::<_, String>(1)?),
                    category: normalize_tr_lower(r.get::<_, String>(2)?.trim()),
                    content,
                    keywords: r.get(4)?,
                    importance: r.get(5)?,
                    access_count: r.get(6)?,
                    tokens,
                })
            })?;
            mapped.flatten().collect()
        };
        let scanned = items.len();
        let mut by_group: std::collections::HashMap<(String, String), Vec<RowItem>> =
            std::collections::HashMap::new();
        for it in items {
            by_group
                .entry((it.workspace.clone(), it.category.clone()))
                .or_default()
                .push(it);
        }

        let mut total_merged = 0usize;
        let mut total_clusters = 0usize;
        for group in by_group.values() {
            if group.len() < 2 {
                continue;
            }
            let mut used = vec![false; group.len()];
            for i in 0..group.len() {
                if used[i] {
                    continue;
                }
                let mut cluster_idx = vec![i];
                for j in (i + 1)..group.len() {
                    if used[j] {
                        continue;
                    }
                    if jaccard_similarity(&group[i].tokens, &group[j].tokens) >= 0.82 {
                        cluster_idx.push(j);
                    }
                }
                if cluster_idx.len() < 2 {
                    continue;
                }
                for &idx in &cluster_idx {
                    used[idx] = true;
                }
                // Kanonik seçim: en kapsamlı içerik, ardından yüksek önem ve en yeni id
                let Some(&canon_i) = cluster_idx
                    .iter()
                    .max_by(|&&a, &&b| {
                        group[a]
                            .content
                            .len()
                            .cmp(&group[b].content.len())
                            .then_with(|| group[a].importance.total_cmp(&group[b].importance))
                            .then_with(|| group[a].id.cmp(&group[b].id))
                    })
                else {
                    continue;
                };
                let canon = &group[canon_i];
                let mut merged_kw = canon.keywords.clone();
                let mut max_imp = canon.importance;
                let mut sum_acc = canon.access_count;
                for &idx in &cluster_idx {
                    if idx == canon_i {
                        continue;
                    }
                    let dup = &group[idx];
                    merged_kw = merge_keyword_strings(&merged_kw, &dup.keywords);
                    if dup.importance.is_finite() && dup.importance > max_imp {
                        max_imp = dup.importance;
                    }
                    sum_acc = sum_acc.saturating_add(dup.access_count.max(0));
                    conn.execute(
                        "UPDATE memory_items SET status = 'archived', merged_into = ?1 WHERE id = ?2",
                        params![canon.id, dup.id],
                    )?;
                    total_merged += 1;
                }
                conn.execute(
                    "UPDATE memory_items SET keywords = ?1, importance = ?2, access_count = ?3 WHERE id = ?4",
                    params![merged_kw, max_imp, sum_acc, canon.id],
                )?;
                total_clusters += 1;
            }
        }
        Ok((scanned, total_merged, total_clusters))
    })?;

    let quality_updated = recompute_quality_scores(db_path).unwrap_or(0);
    Ok(json!({
        "ok": true,
        "scanned": scanned,
        "merged": merged,
        "clusters": clusters,
        "quality_updated": quality_updated
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{add_memory_scoped, open_sqlite_ro};

    #[test]
    fn p1_maintenance_single_bucket_prune_min_age_and_fail_closed_retention() {
        let dir = std::env::temp_dir().join(format!("jarvis_maint_p1_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        // 1. prune_old_memories: max_age_days=0 geçilse bile en az 1 gün korunmalı (bugünkü kayıt silinmemeli)
        let db = dir.join("mem.db");
        let id_today = add_memory_scoped(&db, "Bugünkü düşük önemli kayıt", "temp", "t", 0.1, "").unwrap();
        let pruned = prune_old_memories(&db, 0, 1.0);
        assert_eq!(pruned, 0, "max_age_days=0 bugünkü kaydı silmemeli");
        let cnt: i64 = open_sqlite_ro(&db)
            .unwrap()
            .query_row("SELECT COUNT(*) FROM memory_items WHERE id = ?1", params![id_today], |r| r.get(0))
            .unwrap();
        assert_eq!(cnt, 1);

        // 2. backup_memory_db: tek havuzda toplam MAX_BACKUPS (4) tutulmalı + ilgisiz klasör silinmemeli
        let bdir = dir.join("backups");
        fs::create_dir_all(&bdir).unwrap();
        for d in ["20200101", "20200102"] {
            fs::create_dir_all(bdir.join(format!("minus-memory-{d}"))).unwrap();
        }
        for ts in ["1000001", "1000002", "1000003"] {
            fs::write(bdir.join(format!("minus-memory-yedek-{ts}.db")), b"x").unwrap();
        }
        let unrelated = bdir.join("minus-memory-custom");
        fs::create_dir_all(&unrelated).unwrap();

        backup_memory_db(&db, &bdir).unwrap();
        let valid_kept = fs::read_dir(&bdir)
            .unwrap()
            .flatten()
            .filter(|e| is_valid_backup_entry(&e.path(), &e.file_name().to_string_lossy()))
            .count();
        assert_eq!(valid_kept, MAX_BACKUPS, "Tek havuzda tam MAX_BACKUPS (4) yedek tutulmalı");
        assert!(unrelated.is_dir(), "Sıkı desen dışı klasöre dokunulmamalı");

        // 3. retention_clean_sessions_excluding: yedekleme başarısızsa DELETE ASLA çalışmamalı
        let sdb = dir.join("session.db");
        with_db_write(&sdb, |conn| {
            conn.execute_batch(
                "CREATE TABLE sessions (id TEXT PRIMARY KEY, title TEXT, created_at TEXT);
                 CREATE TABLE session_items (id INTEGER PRIMARY KEY AUTOINCREMENT, session_id TEXT, item_type TEXT, summary_text TEXT, message_json TEXT);
                 INSERT INTO sessions (id, title, created_at) VALUES ('s_old', 'Eski', '2020-01-01 00:00:00');
                 INSERT INTO session_items (session_id, item_type, summary_text, message_json) VALUES ('s_old', 'summary', 'ozet', NULL);
                 INSERT INTO session_items (session_id, item_type, summary_text, message_json) VALUES ('s_old', 'message', NULL, '{\"role\":\"user\"}');",
            )
        })
        .unwrap();

        // backup_dir olarak normal bir dosya vererek yedek klasörü oluşturmayı/yazmayı boz
        let bad_bdir = dir.join("not_a_dir");
        fs::write(&bad_bdir, b"blocker").unwrap();
        let res = retention_clean_sessions(&sdb, &bad_bdir, 30, false);
        assert_eq!(res["ok"], json!(false), "Yedek başarısızken ok=false dönmeli: {res}");
        assert_eq!(res["deleted_items"], json!(0));
        let remaining: i64 = open_sqlite_ro(&sdb)
            .unwrap()
            .query_row("SELECT COUNT(*) FROM session_items WHERE session_id = 's_old'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(remaining, 2, "Yedek başarısızken session_items silinmemeli!");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn p13_maintenance_retention_guard_search_beyond_4000_and_clean_images_error() {
        let dir = std::env::temp_dir().join(format!("minus_p13_maint_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let sdb = dir.join("sessions.db");

        with_db_write(&sdb, |conn| {
            conn.execute_batch(
                "CREATE TABLE sessions (id TEXT PRIMARY KEY, title TEXT, created_at TEXT);
                 CREATE TABLE session_items (id INTEGER PRIMARY KEY AUTOINCREMENT, session_id TEXT, item_type TEXT, summary_text TEXT, message_json TEXT);
                 INSERT INTO sessions (id, title, created_at) VALUES ('s_old', 'Eski Oturum', '2020-01-01 00:00:00');
                 INSERT INTO sessions (id, title, created_at) VALUES ('s_new', 'Yeni Oturum', '2026-01-01 00:00:00');
                 INSERT INTO session_items (session_id, item_type, summary_text, message_json) VALUES ('s_old', 'summary', 'ozet metni', NULL);
                 INSERT INTO session_items (session_id, item_type, summary_text, message_json) VALUES ('s_old', 'message', NULL, '{\"content\":\"benzersiz_kriptografik_hedef_4050\"}');",
            )?;
            let tx = conn.transaction()?;
            for i in 0..4050 {
                tx.execute(
                    "INSERT INTO session_items (session_id, item_type, summary_text, message_json) VALUES ('s_new', 'message', NULL, ?1)",
                    params![format!("{{\"content\":\"dolgu mesaj {i}\"}}")],
                )?;
            }
            tx.commit()?;
            Ok(())
        })
        .unwrap();

        // P13-4: max_age_days <= 0 asla eski oturum döndürmemeli
        assert!(retention_find_old_sessions(&sdb, 0).is_empty(), "max_age_days=0 boş dönmeli");
        assert!(retention_find_old_sessions(&sdb, -10).is_empty(), "negatif max_age_days boş dönmeli");
        assert_eq!(retention_find_old_sessions(&sdb, 30).len(), 1, "pozitif gün eski oturumu bulmalı");

        // P13-4: 4050 yeni satır varken eski oturumdaki mesaj yine de bulunmalı
        let found = search_sessions_history(&sdb, "benzersiz_kriptografik_hedef_4050", 5);
        assert_eq!(found.len(), 1, "4000 üstü satırda eski oturum bulunmalı: {found:?}");
        assert_eq!(found[0]["session_id"], json!("s_old"));

        // P13-3: clean_old_images yazma hatasında (SALT-OKUNUR/kilitli/bozuk hedef) sessizce ok=true dönmemeli
        let bad_db = dir.join("readonly_or_dir");
        fs::create_dir_all(&bad_db).unwrap();
        let res_bad = clean_old_images(&bad_db, 0.0, None);
        // bad_db klasör olduğu için open_sqlite_ro hata verir -> ilk aşamada ok=false veya boş döner;
        // gerçek yazma hatası için geçerli DB'de session_items güncellemesini bozan trigger ekleyelim:
        let sdb_err = dir.join("sessions_write_err.db");
        with_db_write(&sdb_err, |conn| {
            conn.execute_batch(
                "CREATE TABLE sessions (id TEXT PRIMARY KEY, title TEXT, created_at TEXT);
                 CREATE TABLE session_items (id INTEGER PRIMARY KEY AUTOINCREMENT, session_id TEXT, item_type TEXT, summary_text TEXT, message_json TEXT);
                 INSERT INTO sessions (id, title, created_at) VALUES ('s1', 'Test', '2020-01-01 00:00:00');
                 INSERT INTO session_items (session_id, item_type, summary_text, message_json) VALUES ('s1', 'message', NULL, '{\"content\":[{\"type\":\"image_url\",\"image_url\":{\"url\":\"data:image/png;base64,AAAA\"}}]}');
                 CREATE TRIGGER block_update BEFORE UPDATE ON session_items BEGIN SELECT RAISE(ABORT, 'disk_write_blocked'); END;",
            )
        })
        .unwrap();
        let res_err = clean_old_images(&sdb_err, 0.0, None);
        assert_eq!(res_err["ok"], json!(false), "Yazma hatasında ok=false dönmeli: {res_err}");
        assert!(res_err["error"].as_str().unwrap_or("").contains("disk_write_blocked"), "err={res_err}");
        let _ = res_bad;

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn consolidation_and_quality_scoring() {
        let dir = std::env::temp_dir().join(format!(
            "minus_mem_consol_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let db = dir.join("mem.db");

        // 5 neredeyse aynı kayıt (aynı workspace + kategori) + 1 farklı kayıt
        crate::add_memory_scoped(&db, "Kullanıcı Türkçe cevapları kısa ve net ister", "tercih", "turkce", 0.7, "minus").unwrap();
        crate::add_memory_scoped(&db, "Kullanıcı Türkçe cevapları kısa ve net ister.", "tercih", "kisa", 0.8, "minus").unwrap();
        crate::add_memory_scoped(&db, "Kullanıcı kısa ve net Türkçe cevapları ister", "tercih", "net", 0.9, "minus").unwrap();
        crate::add_memory_scoped(&db, "Kullanıcı Türkçe cevapları kısa net ister", "tercih", "ozet", 0.75, "minus").unwrap();
        crate::add_memory_scoped(&db, "Kullanıcı Türkçe cevapları kısa ve net ister!", "tercih", "dil", 0.85, "minus").unwrap();
        crate::add_memory_scoped(&db, "Rust derlemesinde sıfır uyarı politikası zorunlu", "kural", "rust", 0.95, "minus").unwrap();

        let rep = consolidate_memories(&db).unwrap();
        assert_eq!(rep["ok"], json!(true));
        assert_eq!(rep["merged"], json!(4), "5 benzer kayıttan 4'ü birleştirilmeli: {rep}");
        assert_eq!(rep["clusters"], json!(1));

        let remaining = crate::list_memories_scoped(&db, "", "", "minus", 20);
        assert_eq!(remaining.len(), 2, "Yalnızca 1 kanonik + 1 farklı kayıt aktif kalmalı: {remaining:?}");
        assert!(remaining.iter().all(|m| m["quality_score"].as_f64().unwrap_or(0.0) >= 0.05));

        // Kalite skoru yüksek erişim ve güncellik ile artmalı
        let q_low = compute_memory_quality_score(0.5, 180.0, 0, false);
        let q_high = compute_memory_quality_score(0.9, 1.0, 15, true);
        assert!(q_high > q_low);

        let _ = fs::remove_dir_all(&dir);
    }
}


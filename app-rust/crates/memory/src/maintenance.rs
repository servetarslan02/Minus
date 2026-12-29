use crate::{normalize_tr_lower, open_sqlite_ro, table_exists, today_ymd, truncate_chars, with_db_write, MAX_BACKUPS};
use minus_core::now_ms;
use rusqlite::params;
use serde_json::{json, Value};
use std::{
    fs,
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};
pub fn backup_memory_db(db_path: &Path, backup_dir: &Path) -> Result<String, String> {
    if !db_path.exists() {
        return Err("Hafıza veritabanı bulunamadı".into());
    }
    fs::create_dir_all(backup_dir).map_err(|e| e.to_string())?;
    let etiket = today_ymd();
    let hedef_dir = backup_dir.join(format!("minus-memory-{etiket}"));
    fs::create_dir_all(&hedef_dir).map_err(|e| e.to_string())?;
    let dest = hedef_dir.join("minus-memory.db");
    let tmp_dest = hedef_dir.join(format!("minus-memory.{}.tmp", now_ms()));
    if tmp_dest.exists() {
        let _ = fs::remove_file(&tmp_dest);
    }

    // Yazma kapısı altında WAL checkpoint + atomik geçici dosyaya VACUUM INTO;
    // başarısız olursa mevcut günün sağlam yedeği silinmez.
    let snapshot_ok = with_db_write(db_path, |conn| {
        let _ = conn.execute_batch("PRAGMA wal_checkpoint(PASSIVE);");
        let dest_sql = tmp_dest.to_string_lossy().replace('\'', "''");
        conn.execute_batch(&format!("VACUUM INTO '{dest_sql}'"))?;
        Ok(())
    })
    .is_ok()
        && tmp_dest.exists();

    let prune_buckets = || {
        if let Ok(entries) = fs::read_dir(backup_dir) {
            let mut dated_dirs = Vec::new();
            let mut fallback_files = Vec::new();
            for e in entries.flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                if name.starts_with("minus-memory-yedek-") {
                    fallback_files.push(e);
                } else if name.starts_with("minus-memory-") {
                    dated_dirs.push(e);
                }
            }
            dated_dirs.sort_by_key(|a| std::cmp::Reverse(a.file_name()));
            for old in dated_dirs.into_iter().skip(MAX_BACKUPS) {
                let p = old.path();
                if p.is_dir() {
                    let _ = fs::remove_dir_all(p);
                } else {
                    let _ = fs::remove_file(p);
                }
            }
            fallback_files.sort_by_key(|a| std::cmp::Reverse(a.file_name()));
            for old in fallback_files.into_iter().skip(MAX_BACKUPS) {
                let _ = fs::remove_file(old.path());
            }
        }
    };

    if snapshot_ok {
        let bak_dest = hedef_dir.join("minus-memory.db.prev");
        let _ = fs::remove_file(&bak_dest);
        let moved_prev = if dest.exists() {
            fs::rename(&dest, &bak_dest).is_ok()
        } else {
            false
        };
        if fs::rename(&tmp_dest, &dest).is_ok() {
            let _ = fs::remove_file(&bak_dest);
            prune_buckets();
            return Ok(dest.to_string_lossy().to_string());
        }
        // Yeniden adlandırma başarısız olduysa önceki sağlam yedeği geri koy
        if moved_prev {
            let _ = fs::rename(&bak_dest, &dest);
        }
        let _ = fs::remove_file(&tmp_dest);
    } else {
        let _ = fs::remove_file(&tmp_dest);
    }

    // Fallback: WAL'ı ana dosyaya aktarıp kopyala
    let _ = with_db_write(db_path, |conn| {
        let _ = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
        Ok(())
    });
    let fallback = backup_dir.join(format!("minus-memory-yedek-{}.db", now_ms()));
    fs::copy(db_path, &fallback).map_err(|e| e.to_string())?;
    prune_buckets();
    Ok(fallback.to_string_lossy().to_string())
}

/// Eski ve düşük önem puanlı kayıtları temizler (Aşama 4.3 retention).
pub fn prune_old_memories(db_path: &Path, max_age_days: i64, max_importance: f64) -> usize {
    if !db_path.exists() {
        return 0;
    }
    let safe_days = max_age_days.max(0);
    let safe_imp = if max_importance.is_finite() {
        max_importance.clamp(0.0, 1.0)
    } else {
        0.4
    };
    let modifier = format!("-{safe_days} days");
    with_db_write(db_path, |conn| {
        if table_exists(conn, "memory_items") {
            let sql = "DELETE FROM memory_items WHERE (importance < ?1 OR status != 'active') AND created_at < datetime('now', ?2)";
            let n = conn.execute(sql, params![safe_imp, modifier])?;
            if n > 0 && table_exists(conn, "memory_items_fts") {
                let _ = conn.execute(
                    "DELETE FROM memory_items_fts WHERE rowid NOT IN (SELECT id FROM memory_items WHERE status = 'active')",
                    [],
                );
            }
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

    // 2) Mesaj ve özet içerikleri
    if let Ok(mut st) = conn.prepare(
        "SELECT session_id, item_type, COALESCE(summary_text, ''), COALESCE(message_json, '')
         FROM session_items ORDER BY id DESC LIMIT 4000",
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
                // Yetim (silinmiş oturuma ait) session_items satırlarını sonuçlara dahil etme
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
    if !session_db.exists() {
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

    let _ = fs::create_dir_all(backup_dir);
    let backup_path = backup_dir.join(format!("session.db-{}.db", today_ymd()));
    if !backup_path.exists() {
        let backup_ok = with_db_write(session_db, |conn| {
            let _ = conn.execute_batch("PRAGMA wal_checkpoint(PASSIVE);");
            let p = backup_path.to_string_lossy().replace('\'', "''");
            conn.execute_batch(&format!("VACUUM INTO '{p}'"))?;
            Ok(())
        })
        .is_ok()
            && backup_path.exists();
        if !backup_ok {
            let _ = fs::copy(session_db, &backup_path);
        }
    }

    let deleted_items = with_db_write(session_db, |conn| {
        let _ = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
        let tx = conn.transaction()?;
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
    })
    .unwrap_or(0);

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

    let (messages, images_removed, bytes_saved) = with_db_write(session_db, |wconn| {
        let mut msgs = 0usize;
        let mut imgs = 0usize;
        let mut saved_total = 0i64;
        {
            let tx = wconn.transaction()?;
            for (id, new_json, removed_here, saved) in updates {
                if tx
                    .execute(
                        "UPDATE session_items SET message_json = ?1 WHERE id = ?2",
                        params![new_json, id],
                    )
                    .is_ok()
                {
                    msgs += 1;
                    imgs += removed_here;
                    saved_total += saved;
                }
            }
            tx.commit()?;
        }
        if imgs > 0 {
            let _ = wconn.execute_batch("VACUUM;");
        }
        Ok((msgs, imgs, saved_total))
    })
    .unwrap_or((0, 0, 0));

    json!({
        "ok": true,
        "messages": messages,
        "images_removed": images_removed,
        "bytes_saved": bytes_saved.max(0)
    })
}


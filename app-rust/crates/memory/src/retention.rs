//! Eski sohbetlerin ve sohbetlerdeki eski görsellerin temizlenmesi.

use crate::{compactions::delete_compactions, next_seq, open_sqlite_ro, schema::column_names, snapshot::{modified_ms, snapshot_db}, table_exists, with_db_write};
use minus_core::now_ms;
use rusqlite::{params, Connection, Result as SqlResult, TransactionBehavior};
use serde_json::{json, Value};
use std::{collections::HashSet, fs, path::Path};

const DAY_MS: i64 = 86_400_000;
/// Yaşı ne olursa olsun kalan temizlik öncesi yedekleri.
const BACKUPS_KEPT: usize = 3;

/// Sohbetin son yanıtının zamanı (ms); yanıtta zaman yoksa sohbetin açılışı.
fn last_activity(has_usage: bool) -> String {
    let opened = "COALESCE(CAST(strftime('%s', s.created_at) AS INTEGER) * 1000, 0)";
    if !has_usage {
        return opened.into();
    }
    format!("MAX({opened}, COALESCE((SELECT MAX(CAST(json_extract(u.usage_json, '$.updated_at_ms') AS INTEGER)) FROM session_items u WHERE u.session_id = s.id AND json_valid(u.usage_json)), 0))")
}

fn has_column(conn: &Connection, table: &str, column: &str) -> SqlResult<bool> {
    Ok(column_names(conn, table)?.iter().any(|c| c == column))
}

fn find_old(conn: &Connection, max_age_days: i64) -> SqlResult<Vec<(String, String)>> {
    if !table_exists(conn, "sessions") || !table_exists(conn, "session_items") {
        return Ok(Vec::new());
    }
    let starred = if has_column(conn, "sessions", "starred")? { "AND COALESCE(s.starred, 0) = 0" } else { "" };
    // Yeni sürüm özeti ayrı tabloya yazar; eskisi mesajların arasına koyardı.
    let compacted = if table_exists(conn, "session_compactions") { "OR EXISTS (SELECT 1 FROM session_compactions c WHERE c.session_id = s.id)" } else { "" };
    let activity = last_activity(has_column(conn, "session_items", "usage_json")?);
    conn.prepare(&format!(
        "SELECT s.id, COALESCE(NULLIF(s.title, ''), s.id) FROM sessions s
         WHERE {activity} < ?1 {starred} AND EXISTS (SELECT 1 FROM session_items i WHERE i.session_id = s.id)
         AND (EXISTS (SELECT 1 FROM session_items i WHERE i.session_id = s.id AND i.item_type = 'summary' AND COALESCE(i.summary_text, '') <> '') {compacted})
         ORDER BY s.created_at"
    ))?
    .query_map([now_ms() - max_age_days * DAY_MS], |r| Ok((r.get(0)?, r.get(1)?)))?
    .collect()
}

#[cfg(test)]
/// Son yanıtı `max_age_days` günden eski, özeti çıkarılmış ve yıldızsız sohbetler.
pub fn retention_find_old_sessions(session_db: &Path, max_age_days: i64) -> Vec<(String, String)> {
    if max_age_days <= 0 || !session_db.exists() {
        return Vec::new();
    }
    open_sqlite_ro(session_db).and_then(|conn| find_old(&conn, max_age_days)).unwrap_or_default()
}

#[cfg(test)]
pub fn retention_clean_sessions(session_db: &Path, backup_dir: &Path, max_age_days: i64, dry_run: bool) -> Value {
    retention_clean_sessions_excluding(session_db, backup_dir, max_age_days, dry_run, &HashSet::new())
}

/// Eski sohbetlerin mesajlarını ve özetlerini siler, başlıkları kalır. Silmeden önce her seferinde yeni bir yedek alınır;
/// yedek alınamazsa hiçbir şey silinmez. `dry_run` yalnızca listeler.
pub fn retention_clean_sessions_excluding(session_db: &Path, backup_dir: &Path, max_age_days: i64, dry_run: bool, skip_ids: &HashSet<String>) -> Value {
    let report = |ok: bool, sessions: usize, extra: Value| {
        let mut out = json!({ "ok": ok, "dry_run": dry_run, "sessions": sessions, "deleted_items": 0, "stale_backups_removed": 0 });
        if let (Some(out), Value::Object(extra)) = (out.as_object_mut(), extra) {
            out.extend(extra);
        }
        out
    };
    if max_age_days <= 0 || !session_db.exists() {
        return report(true, 0, json!({ "targets": [] }));
    }
    let targets: Vec<(String, String)> = match open_sqlite_ro(session_db).and_then(|conn| find_old(&conn, max_age_days)) {
        Ok(found) => found.into_iter().filter(|(id, _)| !skip_ids.contains(id)).collect(),
        Err(e) => return report(false, 0, json!({ "error": format!("Sohbetler okunamadı: {e}") })),
    };
    if targets.is_empty() || dry_run {
        let preview: Vec<Value> = targets.iter().map(|(id, title)| json!({ "id": id, "title": title })).collect();
        return report(true, targets.len(), json!({ "targets": preview }));
    }
    let backup = backup_dir.join(format!("session.db-{}-{}.db", now_ms(), next_seq()));
    if let Err(e) = snapshot_db(session_db, &backup) {
        return report(false, targets.len(), json!({ "error": format!("Oturum yedeği alınamadı, silme iptal edildi: {e}") }));
    }
    let deleted = with_db_write(session_db, |conn| {
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        // Yedek alınırken yeniden yazılan sohbet artık eski değildir.
        let still_old: HashSet<String> = find_old(&tx, max_age_days)?.into_iter().map(|(id, _)| id).collect();
        let (mut items, mut cleaned) = (0, Vec::new());
        for (id, _) in targets.iter().filter(|(id, _)| still_old.contains(id)) {
            items += tx.execute("DELETE FROM session_items WHERE session_id = ?1", [id])?;
            delete_compactions(&tx, id)?;
            cleaned.push(id.clone());
        }
        tx.commit()?;
        // Yer kazanmak içindir; başaramazsa silme yine geçerlidir.
        let _ = conn.execute_batch("VACUUM; PRAGMA wal_checkpoint(TRUNCATE);");
        Ok((items, cleaned))
    });
    match deleted {
        Ok((items, cleaned)) => {
            let removed = drop_old_backups(backup_dir, max_age_days);
            report(true, cleaned.len(), json!({ "cleaned_ids": cleaned, "deleted_items": items, "backup": backup.to_string_lossy(), "stale_backups_removed": removed }))
        }
        Err(e) => report(false, targets.len(), json!({ "error": format!("Oturum öğeleri silinemedi: {e}"), "backup": backup.to_string_lossy() })),
    }
}

fn drop_old_backups(backup_dir: &Path, max_age_days: i64) -> usize {
    let files = fs::read_dir(backup_dir).into_iter().flatten().flatten().map(|e| e.path());
    let mut ours: Vec<_> = files.filter(|p| p.is_file() && p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("session.db-"))).map(|p| (modified_ms(&p), p)).collect();
    ours.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
    let oldest = now_ms() - max_age_days * DAY_MS;
    ours.into_iter().skip(BACKUPS_KEPT).filter(|(at, path)| *at < oldest && fs::remove_file(path).is_ok()).count()
}

/// Araçların çektiği görselleri taşıyan iletinin metni bununla başlar; kişinin eklediği fotoğraflardan böyle ayrılır.
pub const TOOL_IMAGE_NOTE: &str = "[Sistem: Araç çıktısındaki görsel";

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Images {
    All,
    FromTools,
}

/// Görselin yerine yer tutucu koyar, kaldırılan görsel sayısını döner.
fn strip_images(message: &mut Value, which: Images) -> usize {
    let key = if message["multi_content"].is_array() { "multi_content" } else { "content" };
    let from_tool = message["role"] == "tool"
        || message[key].as_array().into_iter().flatten().any(|part| part["text"].as_str().is_some_and(|t| t.starts_with(TOOL_IMAGE_NOTE)));
    if which == Images::FromTools && !from_tool {
        return 0;
    }
    let mut removed = 0;
    for part in message.get_mut(key).and_then(Value::as_array_mut).into_iter().flatten() {
        let document = &part["document"];
        let mime = document["mime_type"].as_str().or_else(|| document["mimeType"].as_str()).unwrap_or("");
        let is_image = part["type"] == "image_url" || (part["type"] == "document" && mime.starts_with("image/"));
        if is_image {
            *part = json!({ "type": "text", "text": "[ekran goruntusu silindi]" });
            removed += 1;
        }
    }
    removed
}

/// Sohbetlerdeki, `max_age_hours` saatten eski görselleri kaldırır. Mesajın kendi zamanı saklanmadığından, ondan sonraki ilk
/// yanıtın zamanı sayılır; henüz yanıtlanmamış mesaj yeni sayılır.
pub fn clean_old_images(session_db: &Path, max_age_hours: f64, session_id: Option<&str>, which: Images) -> Value {
    let fail = |e: String| json!({ "ok": false, "error": e, "messages": 0, "images_removed": 0, "bytes_saved": 0 });
    if !session_db.exists() {
        return fail("session_db bulunamadı".into());
    }
    let hours = if max_age_hours.is_finite() { max_age_hours.max(0.0) } else { return fail("geçersiz süre".into()) };
    let before = now_ms() - (hours * 3_600_000.0) as i64;
    let sid = session_id.filter(|s| !s.is_empty());
    let find = |conn: &Connection| -> SqlResult<Vec<i64>> {
        // Mesaj, sohbetinden eski olamaz: yeni sohbetlerin içeriği hiç okunmaz.
        let (old_chat, age) = if hours == 0.0 || !table_exists(conn, "sessions") {
            ("?2 IS NOT NULL", String::new())
        } else {
            let answered = "u.session_id = i.session_id AND json_valid(u.usage_json) AND json_extract(u.usage_json, '$.updated_at_ms') > 0";
            let age = if has_column(conn, "session_items", "usage_json")? {
                format!(
                    "AND CASE WHEN EXISTS (SELECT 1 FROM session_items u WHERE {answered})
                     THEN COALESCE((SELECT json_extract(u.usage_json, '$.updated_at_ms') FROM session_items u WHERE {answered} AND u.id >= i.id ORDER BY u.id LIMIT 1), ?2) < ?2
                     ELSE 1 END"
                )
            } else {
                String::new()
            };
            ("i.session_id IN (SELECT s.id FROM sessions s WHERE CAST(strftime('%s', s.created_at) AS INTEGER) * 1000 < ?2)", age)
        };
        conn.prepare(&format!(
            "SELECT i.id FROM session_items i WHERE {old_chat} AND (?1 IS NULL OR i.session_id = ?1) AND instr(i.message_json, '\"image') > 0 {age}"
        ))?
        .query_map(params![sid, before], |r| r.get(0))?
        .collect()
    };
    // Çoğu turda iş yoktur; yazma kilidi alınmadan anlaşılır.
    let ids = match open_sqlite_ro(session_db).and_then(|conn| find(&conn)) {
        Ok(ids) => ids,
        Err(e) => return fail(format!("session_db açılamadı: {e}")),
    };
    let done = if ids.is_empty() {
        Ok((0, 0, 0))
    } else {
        with_db_write(session_db, |conn| {
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let (mut messages, mut images, mut saved) = (0usize, 0usize, 0i64);
            for id in find(&tx)? {
                let raw: String = tx.query_row("SELECT message_json FROM session_items WHERE id = ?1", [id], |r| r.get(0))?;
                let Ok(mut message) = serde_json::from_str::<Value>(&raw) else { continue };
                let removed = strip_images(&mut message, which);
                if removed > 0 {
                    let fresh = message.to_string();
                    tx.execute("UPDATE session_items SET message_json = ?1 WHERE id = ?2", params![fresh, id])?;
                    messages += 1;
                    images += removed;
                    saved += raw.len() as i64 - fresh.len() as i64;
                }
            }
            tx.commit()?;
            if (saved >= 512 * 1024 || images >= 5)
                && let Err(e) = conn.execute_batch("VACUUM;")
            {
                eprintln!("[minus] görsel temizliğinden sonra sohbet veritabanı küçültülemedi: {e}");
            }
            Ok((messages, images, saved))
        })
    };
    match done {
        Ok((messages, images, saved)) => json!({ "ok": true, "messages": messages, "images_removed": images, "bytes_saved": saved.max(0) }),
        Err(e) => fail(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compactions::{latest_compaction, save_compaction};
    use std::path::PathBuf;

    fn chats(name: &str) -> (PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(format!("minus_eski_{name}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let db = dir.join("web-session.db");
        with_db_write(&db, |conn| {
            conn.execute_batch(
                "CREATE TABLE sessions (id TEXT PRIMARY KEY, created_at TEXT, title TEXT, starred INTEGER DEFAULT 0);
                 CREATE TABLE session_items (id INTEGER PRIMARY KEY AUTOINCREMENT, session_id TEXT, position INTEGER, item_type TEXT, message_json TEXT, summary_text TEXT, usage_json TEXT);",
            )
        })
        .unwrap();
        (dir, db)
    }

    /// Açılışı 100 gün önce, son yanıtı `days` gün önce olan, sıkıştırılmış sohbet.
    fn chat(db: &Path, id: &str, days: i64, starred: bool) {
        with_db_write(db, |conn| {
            conn.execute("INSERT INTO sessions VALUES (?1, strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-100 days'), ?1, ?2)", params![id, starred])?;
            conn.execute("INSERT INTO session_items (session_id, position, item_type, message_json, usage_json) VALUES (?1, 0, 'message', '{\"role\":\"user\",\"content\":\"soru\"}', '')", [id])?;
            conn.execute(
                "INSERT INTO session_items (session_id, position, item_type, message_json, usage_json) VALUES (?1, 1, 'message', '{\"role\":\"assistant\",\"content\":\"yanıt\"}', ?2)",
                params![id, json!({ "updated_at_ms": now_ms() - days * DAY_MS }).to_string()],
            )?;
            save_compaction(conn, id, 1, "özet bloğu")
        })
        .unwrap();
    }

    fn count(db: &Path, id: &str) -> i64 {
        open_sqlite_ro(db).unwrap().query_row("SELECT count(*) FROM session_items WHERE session_id = ?1", [id], |r| r.get(0)).unwrap()
    }

    #[test]
    fn old_chats_go_with_their_summaries_and_used_or_starred_ones_stay() {
        let (dir, db) = chats("ozet");
        for (id, days, starred) in [("eski", 60, false), ("kullanilan", 1, false), ("yildizli", 60, true)] {
            chat(&db, id, days, starred);
        }
        let done = retention_clean_sessions(&db, &dir.join("yedekler"), 30, false);
        assert_eq!(done["cleaned_ids"], json!(["eski"]), "{done}");
        assert_eq!((count(&db, "eski"), count(&db, "kullanilan"), count(&db, "yildizli")), (0, 2, 2));
        let conn = open_sqlite_ro(&db).unwrap();
        assert_eq!(latest_compaction(&conn, "eski").unwrap(), None, "silinen mesajların özeti de gider");
        assert!(latest_compaction(&conn, "kullanilan").unwrap().is_some());
        assert_eq!(retention_clean_sessions(&db, &dir.join("yedekler"), 30, true)["sessions"], 0, "temizlenen sohbet yeniden listelenmez");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn every_cleaning_takes_its_own_backup_and_never_deletes_the_last_ones() {
        let (dir, db) = chats("yedek");
        let backups = dir.join("yedekler");
        for id in ["bir", "iki"] {
            chat(&db, id, 60, false);
            let done = retention_clean_sessions(&db, &backups, 30, false);
            let copy = PathBuf::from(done["backup"].as_str().unwrap());
            assert_eq!(count(&copy, id), 2, "silinenler o günkü yedekte durmalı");
        }
        let year_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(365 * 86_400);
        for entry in fs::read_dir(&backups).unwrap().flatten() {
            fs::File::options().write(true).open(entry.path()).unwrap().set_modified(year_ago).unwrap();
        }
        chat(&db, "uc", 60, false);
        assert_eq!(retention_clean_sessions(&db, &backups, 30, false)["stale_backups_removed"], 0);
        assert_eq!(fs::read_dir(&backups).unwrap().count(), 3);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_new_picture_in_an_old_chat_is_not_removed() {
        let (dir, db) = chats("gorsel");
        chat(&db, "s", 60, false);
        with_db_write(&db, |conn| {
            let picture = r#"{"role":"user","content":[{"type":"image_url","image_url":{"url":"data:image/png;base64,AAAA"}}]}"#;
            conn.execute("UPDATE session_items SET message_json = ?1 WHERE position = 0", [picture])?;
            conn.execute("INSERT INTO session_items (session_id, position, item_type, message_json, usage_json) VALUES ('s', 2, 'message', ?1, '')", [picture])
        })
        .unwrap();
        assert_eq!(clean_old_images(&db, 24.0, None, Images::All)["images_removed"], 1, "yalnızca 60 gün önce yanıtlanmış olan");
        let left: String = open_sqlite_ro(&db).unwrap().query_row("SELECT message_json FROM session_items WHERE position = 2", [], |r| r.get(0)).unwrap();
        assert!(left.contains("base64"), "az önce gönderilen görsel silinmemeli");
        assert_eq!(clean_old_images(&db, 0.0, Some("s"), Images::FromTools)["images_removed"], 0, "kişinin fotoğrafı araç görseli değildir");
        assert_eq!(clean_old_images(&db, 0.0, Some("s"), Images::All)["images_removed"], 1, "sıfır saat hepsini kaldırır");
        with_db_write(&db, |conn| {
            let shot = json!({ "role": "user", "content": [{ "type": "text", "text": format!("{TOOL_IMAGE_NOTE} doğrudan eklendi (a.png).]") }, { "type": "image_url", "image_url": { "url": "data:image/png;base64,AAAA" } }] });
            conn.execute("INSERT INTO session_items (session_id, position, item_type, message_json, usage_json) VALUES ('s', 3, 'message', ?1, '')", [shot.to_string()])
        })
        .unwrap();
        assert_eq!(clean_old_images(&db, 0.0, Some("s"), Images::FromTools)["images_removed"], 1, "aracın çektiği görüntü kaldırılır");
        let _ = fs::remove_dir_all(dir);
    }
}

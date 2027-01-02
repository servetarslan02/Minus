use crate::search::{same_fact, word_set};
use crate::{schema, normalize_tr_lower, open_sqlite_ro, table_exists, truncate_chars, with_db_write};
use rusqlite::params;
use serde_json::{json, Value};
use std::{collections::HashSet, path::Path};

/// Önemi düşük ve uzun süredir ne değişmiş ne kullanılmış kayıtları arşive kaldırır; hiçbir kayıt silinmez.
/// `dry_run` ise yalnızca kaç kaydın kaldırılacağını sayar.
pub fn prune_old_memories(db_path: &Path, max_age_days: i64, max_importance: f64, dry_run: bool) -> Result<usize, String> {
    const STALE: &str = "status = 'active' AND COALESCE(verified, 0) = 0 AND importance <= ?1
         AND MAX(COALESCE(updated_at, ''), COALESCE(created_at, ''), COALESCE(last_accessed_at, '')) <= datetime('now', ?2)";
    if !db_path.exists() {
        return Ok(0);
    }
    let importance = if max_importance.is_finite() { max_importance.clamp(0.0, 1.0) } else { 0.4 };
    let age = format!("-{} days", max_age_days.max(1));
    if dry_run {
        let Some(conn) = schema::open_memory(db_path) else { return Ok(0) };
        return conn
            .query_row(&format!("SELECT COUNT(*) FROM memory_items WHERE {STALE}"), params![importance, age], |r| r.get::<_, i64>(0))
            .map(|n| n as usize)
            .map_err(|e| e.to_string());
    }
    with_db_write(db_path, |conn| {
        schema::prepare(conn)?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let archived = tx.execute(&format!("UPDATE memory_items SET status = 'archived' WHERE {STALE}"), params![importance, age])?;
        tx.execute("DELETE FROM memory_items_fts WHERE rowid NOT IN (SELECT id FROM memory_items WHERE status = 'active')", [])?;
        tx.commit()?;
        Ok(archived)
    })
}

/// Sıkıştırılan sohbetin özetini hafızanın olay listesine yazar.
pub fn record_memory_episode(db_path: &Path, session_id: &str, title: &str, summary: &str) -> Result<i64, String> {
    let (summary, _) = truncate_chars(summary.trim(), 1800);
    if summary.is_empty() {
        return Err("Epizot özeti boş olamaz".into());
    }
    let title = Some(title.trim()).filter(|t| !t.is_empty()).unwrap_or("Sohbet özeti");
    with_db_write(db_path, |conn| {
        schema::prepare(conn)?;
        conn.execute("INSERT INTO episodes (session_id, title, summary) VALUES (?1, ?2, ?3)", params![session_id.trim(), title, summary])?;
        Ok(conn.last_insert_rowid())
    })
}

/// Silinen ya da temizlenen sohbetlerin özetlerini hafızanın olay listesinden kaldırır.
pub fn forget_session_episodes(db_path: &Path, session_ids: &[String]) -> Result<usize, String> {
    if session_ids.is_empty() || !schema::open_memory(db_path).is_some_and(|conn| table_exists(&conn, "episodes")) {
        return Ok(0);
    }
    with_db_write(db_path, |conn| conn.execute("DELETE FROM episodes WHERE session_id <> '' AND session_id IN (SELECT value FROM json_each(?1))", [json!(session_ids).to_string()]))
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
    let session_meta = session_titles(&conn);

    let mut best_by_session: std::collections::HashMap<String, (f64, Value)> = std::collections::HashMap::new();

    score_titles(&session_meta, &q_norm, &tokens, &mut best_by_session);

    score_items(&conn, &session_meta, &q_norm, &tokens, &mut best_by_session);

    let mut scored: Vec<(f64, Value)> = best_by_session.into_values().collect();
    scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    scored
        .into_iter()
        .take(limit.clamp(1, 50))
        .map(|(_, v)| v)
        .collect()
}

/// Oturum kimliğine göre (başlık, oluşturulma zamanı).
type SessionTitles = std::collections::HashMap<String, (String, String)>;
/// Oturum başına en yüksek puanlı eşleşme.
type BestMatches = std::collections::HashMap<String, (f64, Value)>;

fn session_titles(conn: &rusqlite::Connection) -> SessionTitles {
    let mut session_meta: std::collections::HashMap<String, (String, String)> = std::collections::HashMap::new();
    if let Ok(mut st) = conn.prepare("SELECT id, COALESCE(title, ''), COALESCE(created_at, '') FROM sessions")
        && let Ok(rows) = st.query_map([], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))
        }) {
            for (id, title, created_at) in rows.flatten() {
                session_meta.insert(id, (title, created_at));
            }
        }
    session_meta
}

/// 1) Başlık eşleşmeleri.
fn score_titles(session_meta: &SessionTitles, q_norm: &str, tokens: &[String], best_by_session: &mut BestMatches) {
    for (sid, (title, created_at)) in session_meta {
        let t_norm = normalize_tr_lower(title);
        let mut score = 0.0f64;
        if t_norm.contains(q_norm) {
            score += 4.0;
        }
        for tok in tokens {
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
}

/// Mesajın düz metni: `content` dizgesi, parça listesi ya da `multi_content`.
fn message_text(v: &Value) -> Option<String> {
    let joined = |arr: &Vec<Value>| arr.iter().filter_map(|p| p.get("text").and_then(|t| t.as_str())).collect::<Vec<_>>().join(" ");
    match v.get("content") {
        Some(Value::String(s)) => Some(s.clone()),
        Some(Value::Array(arr)) => Some(joined(arr)),
        _ => v.get("multi_content").and_then(|a| a.as_array()).map(joined),
    }
}

fn item_text(item_type: &str, sum_text: String, msg_json: &str) -> String {
    if item_type == "summary" && !sum_text.trim().is_empty() {
        sum_text
    } else if !msg_json.trim().is_empty() {
        serde_json::from_str::<Value>(msg_json)
            .ok()
            .and_then(|v| {
                message_text(&v)
            })
            .unwrap_or_default()
    } else {
        String::new()
    }
}

/// İkinci adım, mesaj ve özet içerikleri. Silinmiş oturumların yetim satırları JOIN ile elenir; eski oturumlar da
/// bulunabilsin diye tavan yüksektir.
fn score_items(conn: &rusqlite::Connection, session_meta: &SessionTitles, q_norm: &str, tokens: &[String], best_by_session: &mut BestMatches) {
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
                let text = item_text(&item_type, sum_text, &msg_json);
                if text.trim().is_empty() {
                    continue;
                }
                let norm = normalize_tr_lower(&text);
                let mut score = 0.0f64;
                let mut matched_tokens = 0usize;
                if norm.contains(q_norm) {
                    score += 5.0;
                }
                for tok in tokens {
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
                        ln.contains(q_norm) || tokens.iter().any(|t| ln.contains(t.as_str()))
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

/// Aynı bilgiyi anlatan etkin kayıtları birleştirir: en kapsamlısı kalır, ötekiler ona bağlı olarak arşive kalkar.
pub fn consolidate_memories(db_path: &Path) -> Result<Value, String> {
    struct Item {
        id: i64,
        workspace: String,
        content: String,
        keywords: String,
        category: String,
        importance: f64,
        access_count: i64,
        words: HashSet<String>,
        vectors: Vec<(String, Vec<f32>)>,
    }
    if !db_path.exists() {
        return Ok(json!({ "ok": true, "scanned": 0, "merged": 0, "clusters": 0 }));
    }
    let same = |a: &Item, b: &Item| {
        if a.workspace != b.workspace {
            return false;
        }
        let shared = a.vectors.iter().filter_map(|(model, v)| {
            let (_, w) = b.vectors.iter().find(|(m, _)| m == model)?;
            (v.len() == w.len()).then(|| (model.as_str(), v.iter().zip(w).map(|(x, y)| f64::from(x * y)).sum::<f64>()))
        });
        same_fact(&a.words, &b.words, None) || shared.into_iter().any(|meaning| same_fact(&a.words, &b.words, Some(meaning)))
    };
    let (scanned, merged, clusters) = with_db_write(db_path, |conn| {
        schema::prepare(conn)?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let mut items: Vec<Item> = tx
            .prepare(
                "SELECT id, workspace, content, COALESCE(keywords, ''), COALESCE(category, 'genel'), COALESCE(importance, 0.5), access_count
                 FROM memory_items WHERE status = 'active' ORDER BY LENGTH(content) DESC, importance DESC, id DESC",
            )?
            .query_map([], |r| {
                let content: String = r.get(2)?;
                Ok(Item {
                    id: r.get(0)?,
                    workspace: crate::normalize_workspace_key(&r.get::<_, String>(1)?),
                    words: word_set(&content),
                    content,
                    keywords: r.get(3)?,
                    category: r.get(4)?,
                    importance: r.get(5)?,
                    access_count: r.get(6)?,
                    vectors: Vec::new(),
                })
            })?
            .collect::<Result<_, _>>()?;
        for item in &mut items {
            item.vectors = tx
                .prepare_cached("SELECT model, vector FROM memory_vectors WHERE memory_id = ?1")?
                .query_map([item.id], |r| {
                    let blob: Vec<u8> = r.get(1)?;
                    Ok((r.get(0)?, blob.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect()))
                })?
                .collect::<Result<_, _>>()?;
        }
        let scanned = items.len();
        let (mut merged, mut clusters) = (0usize, 0usize);
        // En uzun kayıt önce geldiğinden kalan hep en kapsamlısıdır.
        while !items.is_empty() {
            let mut kept = items.remove(0);
            let (duplicates, rest): (Vec<Item>, Vec<Item>) = items.into_iter().partition(|other| same(&kept, other));
            items = rest;
            if duplicates.is_empty() {
                continue;
            }
            for duplicate in &duplicates {
                kept.keywords = crate::merge_keywords_tr(&kept.keywords, &duplicate.keywords);
                kept.importance = kept.importance.max(duplicate.importance);
                kept.access_count += duplicate.access_count.max(0);
                tx.execute("UPDATE memory_items SET status = 'archived', merged_into = ?1 WHERE id = ?2", [kept.id, duplicate.id])?;
                schema::unindex_text(&tx, duplicate.id)?;
                merged += 1;
            }
            tx.execute(
                "UPDATE memory_items SET keywords = ?1, importance = ?2, access_count = ?3 WHERE id = ?4",
                params![kept.keywords, kept.importance, kept.access_count, kept.id],
            )?;
            schema::index_text(&tx, kept.id, &kept.content, &kept.keywords, &kept.category)?;
            clusters += 1;
        }
        tx.commit()?;
        Ok((scanned, merged, clusters))
    })?;
    Ok(json!({ "ok": true, "scanned": scanned, "merged": merged, "clusters": clusters }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{add_memory_scoped, backup_memory_db, clean_old_images, retention_clean_sessions, retention_find_old_sessions, MAX_BACKUPS};
    use std::fs;

    #[test]
    fn p1_maintenance_single_bucket_prune_min_age_and_fail_closed_retention() {
        let dir = std::env::temp_dir().join(format!("minus_maint_p1_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        // 1. prune_old_memories: max_age_days=0 geçilse bile en az 1 gün korunmalı (bugünkü kayıt silinmemeli)
        let db = dir.join("mem.db");
        let id_today = add_memory_scoped(&db, "Bugünkü düşük önemli kayıt", "temp", "t", 0.1, "").unwrap();
        let pruned = prune_old_memories(&db, 0, 1.0, false).unwrap();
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
            .filter(|e| e.path() != unrelated)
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
        let res_bad = clean_old_images(&bad_db, 0.0, None, crate::Images::All);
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
        let res_err = clean_old_images(&sdb_err, 0.0, None, crate::Images::All);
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

        let remaining = crate::list_memories_scoped(&db, "", "minus", "active", 20);
        assert_eq!(remaining.len(), 2, "Yalnızca 1 kanonik + 1 farklı kayıt aktif kalmalı: {remaining:?}");
        assert!(remaining.iter().all(|m| m["quality_score"].as_f64().unwrap_or(0.0) >= 0.05));

        // Kalite skoru yüksek erişim ve güncellik ile artmalı
        let q_low = compute_memory_quality_score(0.5, 180.0, 0, false);
        let q_high = compute_memory_quality_score(0.9, 1.0, 15, true);
        assert!(q_high > q_low);

        let _ = fs::remove_dir_all(&dir);
    }
}


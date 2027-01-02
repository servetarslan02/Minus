//! Hafıza kayıtlarını ekler, listeler, siler, arşivler.

use super::*;

/// Aynı milisaniyede üretilen dosya adlarını ayırır.
pub(crate) fn next_seq() -> u64 {
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

pub fn table_exists(conn: &Connection, table: &str) -> bool {
    conn.query_row(
        "SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1 LIMIT 1",
        params![table],
        |_| Ok(true),
    )
    .unwrap_or(false)
}

/// Bağlama eklenen kayıtların kullanım sayacını ve son kullanım zamanını günceller.
pub fn touch_memory_access(db_path: &Path, ids: &[i64]) {
    if ids.is_empty() || !db_path.exists() {
        return;
    }
    let result = with_db_write(db_path, |conn| {
        schema::prepare(conn)?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        for id in ids {
            tx.execute("UPDATE memory_items SET access_count = access_count + 1, last_accessed_at = datetime('now') WHERE id = ?1", [id])?;
        }
        tx.commit()
    });
    if let Err(e) = result {
        eprintln!("[minus-memory] kullanım sayacı yazılamadı: {e}");
    }
}

/// Kayıtları önem sırasıyla listeler; çalışma alanının kendi kayıtları önce gelir. Metinle arama `search_memories` ile yapılır.
pub fn list_memories_scoped(db_path: &Path, category: &str, workspace: &str, status: &str, limit: usize) -> Vec<Value> {
    if limit == 0 {
        return Vec::new();
    }
    let Some(conn) = schema::open_memory(db_path) else { return Vec::new() };
    let workspace = normalize_workspace_key(workspace);
    let category = normalize_tr_lower(category.trim());
    let run = || -> rusqlite::Result<Vec<Value>> {
        let mut own = Vec::new();
        let mut general = Vec::new();
        let mut statement = conn.prepare(&format!(
            "SELECT {} FROM memory_items WHERE status = ?1 ORDER BY importance DESC, id DESC",
            search::ITEM_COLUMNS
        ))?;
        let mut rows = statement.query([status])?;
        while let Some(row) = rows.next()? {
            let item = search::item_json(row)?;
            if (!category.is_empty() && normalize_tr_lower(item["category"].as_str().unwrap_or("").trim()) != category)
                || !search::visible_in(&item, &workspace)
            {
                continue;
            }
            if !workspace.is_empty() && !item["workspace"].as_str().unwrap_or("").trim().is_empty() {
                own.push(item);
            } else if general.len() < limit {
                general.push(item);
            }
            if own.len() >= limit || (workspace.is_empty() && general.len() >= limit) {
                break;
            }
        }
        own.extend(general);
        own.truncate(limit);
        Ok(own)
    };
    run().unwrap_or_else(|e| {
        eprintln!("[minus-memory] liste okunamadı: {e}");
        Vec::new()
    })
}

pub(super) struct NewItem<'a> {
    pub(super) content: &'a str,
    pub(super) category: &'a str,
    pub(super) keywords: &'a str,
    pub(super) importance: f64,
    pub(super) workspace: &'a str,
}

/// Aynı metin aynı alanda zaten varsa onu günceller, yoksa yeni kayıt açar.
pub(super) fn insert_or_refresh(tx: &Connection, item: &NewItem<'_>) -> rusqlite::Result<i64> {
    let normalized = normalize_tr_lower(item.content);
    let workspace = normalize_workspace_key(item.workspace);
    let same: Vec<(i64, String, String, String)> = tx
        .prepare("SELECT id, COALESCE(keywords, ''), workspace, COALESCE(category, 'genel') FROM memory_items WHERE status = 'active' AND normalized_content = ?1 ORDER BY id DESC")?
        .query_map([&normalized], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
        .collect::<Result<_, _>>()?;
    if let Some((id, keywords, _, category)) = same.into_iter().find(|(_, _, own, _)| normalize_workspace_key(own) == workspace) {
        let merged = merge_keywords_tr(&keywords, item.keywords);
        tx.execute(
            "UPDATE memory_items SET importance = MAX(importance, ?1), keywords = ?2, updated_at = datetime('now') WHERE id = ?3",
            params![item.importance, merged, id],
        )?;
        schema::index_text(tx, id, item.content, &merged, &category)?;
        return Ok(id);
    }
    tx.execute(
        "INSERT INTO memory_items (memory_type, category, content, normalized_content, keywords, importance, confidence, status, workspace, valid_from, created_at, updated_at)
         VALUES ('semantic', ?1, ?2, ?3, ?4, ?5, 0.8, 'active', ?6, datetime('now'), datetime('now'), datetime('now'))",
        params![item.category, item.content, normalized, item.keywords, item.importance, item.workspace],
    )?;
    let id = tx.last_insert_rowid();
    schema::index_text(tx, id, item.content, item.keywords, item.category)?;
    Ok(id)
}

pub fn add_memory_scoped(db_path: &Path, content: &str, category: &str, keywords: &str, importance: f64, workspace: &str) -> Result<i64, String> {
    let item = NewItem {
        content: content.trim(),
        category: Some(category.trim()).filter(|c| !c.is_empty()).unwrap_or("genel"),
        keywords: keywords.trim(),
        importance: if importance.is_finite() { importance.clamp(0.0, 1.0) } else { 0.7 },
        workspace: workspace.trim(),
    };
    if item.content.is_empty() {
        return Err("Hafıza içeriği boş olamaz".into());
    }
    with_db_write(db_path, |conn| {
        schema::prepare(conn)?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let id = insert_or_refresh(&tx, &item)?;
        tx.commit()?;
        Ok(id)
    })
}

/// Kaydı kalıcı siler; yalnızca kullanıcının açık isteğiyle çağrılır. Kendiliğinden temizlik `set_memory_archived` kullanır.
/// Kaydı ve onun yerini aldığı eski sürümleri kalıcı olarak siler; silinen metinleri döndürür.
/// Bilgi eski Büyük Özet sürümlerinde de kalmasın diye özet geçmişi boşaltılır.
pub fn delete_memory(db_path: &Path, id: i64) -> Result<Vec<String>, String> {
    if !db_path.exists() {
        return Ok(Vec::new());
    }
    with_db_write(db_path, |conn| {
        schema::prepare(conn)?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let family: Vec<(i64, String)> = tx
            .prepare(
                "WITH RECURSIVE family(id) AS (SELECT ?1 UNION SELECT m.id FROM memory_items m JOIN family f ON m.merged_into = f.id)
                 SELECT m.id, m.content FROM memory_items m JOIN family f ON m.id = f.id",
            )?
            .query_map([id], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<_, _>>()?;
        for (member, _) in &family {
            tx.execute("DELETE FROM memory_items WHERE id = ?1", [member])?;
            tx.execute("DELETE FROM memory_vectors WHERE memory_id = ?1", [member])?;
            schema::unindex_text(&tx, *member)?;
        }
        if !family.is_empty() && table_exists(&tx, "global_summary_history") {
            tx.execute("DELETE FROM global_summary_history", [])?;
        }
        tx.commit()?;
        let deleted = family.into_iter().map(|(_, content)| content).collect();
        Ok(deleted)
    })
}

/// Kaydı arşive kaldırır ya da arşivden geri alır; içerik hiçbir durumda silinmez.
pub fn set_memory_archived(db_path: &Path, id: i64, archived: bool) -> Result<bool, String> {
    if !db_path.exists() {
        return Ok(false);
    }
    with_db_write(db_path, |conn| {
        schema::prepare(conn)?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let changed = if archived {
            let changed = tx.execute("UPDATE memory_items SET status = 'archived', updated_at = datetime('now') WHERE id = ?1 AND status = 'active'", [id])?;
            schema::unindex_text(&tx, id)?;
            changed
        } else {
            let changed = tx.execute(
                "UPDATE memory_items SET status = 'active', merged_into = NULL, updated_at = datetime('now') WHERE id = ?1 AND status != 'active'",
                [id],
            )?;
            if changed > 0 {
                let (content, keywords, category): (String, String, String) = tx.query_row(
                    "SELECT content, COALESCE(keywords, ''), COALESCE(category, 'genel') FROM memory_items WHERE id = ?1",
                    [id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )?;
                schema::index_text(&tx, id, &content, &keywords, &category)?;
            }
            changed
        };
        tx.commit()?;
        Ok(changed > 0)
    })
}

/// Bilgi değiştiğinde yeni kaydı ekler, eskisini geçmiş olarak saklar (`superseded`, yenisine bağlı).
pub fn supersede_memory(db_path: &Path, old_id: i64, new_content: &str, category: Option<&str>, importance: Option<f64>) -> Result<i64, String> {
    let content = new_content.trim();
    if content.is_empty() {
        return Err("Yeni hafıza içeriği boş olamaz".into());
    }
    let missing = || format!("Güncellenecek hafıza kaydı bulunamadı (id={old_id})");
    if !db_path.exists() {
        return Err(missing());
    }
    let new_id = with_db_write(db_path, |conn| {
        schema::prepare(conn)?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let old = tx
            .query_row(
                "SELECT COALESCE(category, 'genel'), COALESCE(importance, 0.7), COALESCE(keywords, ''), workspace FROM memory_items WHERE id = ?1 AND status = 'active'",
                [old_id],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, f64>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?)),
            )
            .optional()?;
        let Some((old_category, old_importance, keywords, workspace)) = old else { return Ok(None) };
        tx.execute("UPDATE memory_items SET status = 'superseded', updated_at = datetime('now') WHERE id = ?1", [old_id])?;
        schema::unindex_text(&tx, old_id)?;
        let importance = importance.filter(|v| v.is_finite()).unwrap_or(old_importance).clamp(0.0, 1.0);
        let category = category.map(str::trim).filter(|c| !c.is_empty()).unwrap_or(&old_category);
        let id = insert_or_refresh(&tx, &NewItem { content, category, keywords: &keywords, importance, workspace: &workspace })?;
        tx.execute("UPDATE memory_items SET merged_into = ?1 WHERE id = ?2", [id, old_id])?;
        tx.commit()?;
        Ok(Some(id))
    })?;
    new_id.ok_or_else(missing)
}

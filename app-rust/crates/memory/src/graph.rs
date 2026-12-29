use crate::{normalize_tr_lower, open_sqlite_ro, table_exists, with_db_write};
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use std::path::Path;
pub(crate) fn ensure_memory_edges_schema(conn: &Connection) -> Result<(), rusqlite::Error> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS memory_edges (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            subject TEXT NOT NULL,
            predicate TEXT NOT NULL,
            object TEXT NOT NULL,
            norm_subject TEXT NOT NULL,
            norm_predicate TEXT NOT NULL,
            norm_object TEXT NOT NULL,
            confidence REAL NOT NULL DEFAULT 0.85,
            status TEXT NOT NULL DEFAULT 'active',
            valid_from TEXT NOT NULL,
            valid_until TEXT
        );
        CREATE INDEX IF NOT EXISTS idx_memory_edges_sp ON memory_edges(norm_subject, norm_predicate, status);",
    )
}

/// Zep/Graphiti tarzı çift-zamanlı (bi-temporal) bilgi grafı ekleme:
/// - Aynı `(özne, ilişki, nesne)` aktifse tekilleştirir `(id, 0)`.
/// - Aynı `(özne, ilişki)` için farklı bir `nesne` varsa eski kenarı silmeden
///   `status='superseded', valid_until=datetime('now')` olarak işaretler ve yeni kenarı ekler.
pub fn upsert_memory_edge(
    db_path: &Path,
    subject: &str,
    predicate: &str,
    object: &str,
    confidence: f64,
) -> Result<(i64, usize), String> {
    let s = subject.trim();
    let p = predicate.trim();
    let o = object.trim();
    if s.is_empty() || p.is_empty() || o.is_empty() {
        return Err("subject, predicate ve object boş olamaz".into());
    }
    let ns = normalize_tr_lower(s);
    let np = normalize_tr_lower(p);
    let no = normalize_tr_lower(o);
    let conf = if confidence.is_finite() { confidence.clamp(0.0, 1.0) } else { 0.85 };
    with_db_write(db_path, |conn| {
        ensure_memory_edges_schema(conn)?;
        let tx = conn.transaction()?;
        if let Ok(existing_id) = tx.query_row(
            "SELECT id FROM memory_edges
             WHERE norm_subject = ?1 AND norm_predicate = ?2 AND norm_object = ?3 AND status = 'active'
             LIMIT 1",
            params![ns, np, no],
            |r| r.get::<_, i64>(0),
        ) {
            tx.execute(
                "UPDATE memory_edges SET confidence = MAX(confidence, ?1) WHERE id = ?2",
                params![conf, existing_id],
            )?;
            tx.commit()?;
            return Ok((existing_id, 0));
        }
        let superseded = tx.execute(
            "UPDATE memory_edges
             SET status = 'superseded', valid_until = datetime('now')
             WHERE norm_subject = ?1 AND norm_predicate = ?2 AND norm_object != ?3 AND status = 'active'",
            params![ns, np, no],
        )?;
        tx.execute(
            "INSERT INTO memory_edges (subject, predicate, object, norm_subject, norm_predicate, norm_object, confidence, status, valid_from, valid_until)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'active', datetime('now'), NULL)",
            params![s, p, o, ns, np, no, conf],
        )?;
        let new_id = tx.last_insert_rowid();
        tx.commit()?;
        Ok((new_id, superseded))
    })
}

/// Çift-zamanlı bilgi grafından bir kenarı kimliğine göre siler.
pub fn delete_memory_edge(db_path: &Path, id: i64) -> Result<usize, String> {
    if !db_path.exists() {
        return Ok(0);
    }
    with_db_write(db_path, |conn| {
        if table_exists(conn, "memory_edges") {
            conn.execute("DELETE FROM memory_edges WHERE id = ?1", params![id])
        } else {
            Ok(0)
        }
    })
}

pub(crate) fn ensure_memory_embedding_column(conn: &Connection) {
    if !table_exists(conn, "memory_items") {
        return;
    }
    let has_col = conn
        .prepare("PRAGMA table_info(memory_items)")
        .ok()
        .and_then(|mut stmt| {
            stmt.query_map([], |r| r.get::<_, String>(1))
                .ok()
                .map(|rows| rows.flatten().any(|n| n == "embedding"))
        })
        .unwrap_or(false);
    if !has_col {
        let _ = conn.execute_batch("ALTER TABLE memory_items ADD COLUMN embedding BLOB;");
    }
}

pub(crate) fn encode_f32_le_bytes(vec: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(vec.len() * 4);
    for f in vec {
        out.extend_from_slice(&f.to_le_bytes());
    }
    out
}

pub(crate) fn decode_f32_le_bytes(blob: &[u8]) -> Vec<f32> {
    blob.chunks_exact(4)
        .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect()
}

pub(crate) fn cosine_sim_f32(a: &[f32], b: &[f32]) -> f64 {
    if a.is_empty() || a.len() != b.len() {
        return 0.0;
    }
    let mut dot = 0.0f64;
    let mut na = 0.0f64;
    let mut nb = 0.0f64;
    for (x, y) in a.iter().zip(b.iter()) {
        if !x.is_finite() || !y.is_finite() {
            return 0.0;
        }
        let xf = *x as f64;
        let yf = *y as f64;
        dot += xf * yf;
        na += xf * xf;
        nb += yf * yf;
    }
    if na <= 0.0 || nb <= 0.0 || !na.is_finite() || !nb.is_finite() {
        0.0
    } else {
        let res = dot / (na.sqrt() * nb.sqrt());
        if res.is_finite() { res } else { 0.0 }
    }
}

/// `memory_items` kaydının bulut/yerel embedding vektörünü geriye dönük uyumlu olarak saklar.
pub fn set_memory_embedding(db_path: &Path, id: i64, vec: &[f32]) -> Result<(), String> {
    if vec.is_empty() || !vec.iter().all(|v| v.is_finite()) {
        return Ok(());
    }
    let blob = encode_f32_le_bytes(vec);
    with_db_write(db_path, |conn| {
        if table_exists(conn, "memory_items") {
            ensure_memory_embedding_column(conn);
            conn.execute(
                "UPDATE memory_items SET embedding = ?1 WHERE id = ?2",
                params![blob, id],
            )?;
        }
        Ok(())
    })
}

/// Çift-zamanlı bilgi grafında aktif (veya `include_history = true` ile tüm geçmiş) ilişkileri arar.
/// Aktif aramada (`!include_history && !tokens.is_empty()`), 1-hop doğrudan eşleşmelere ek olarak
/// eşleşen öznelerin/nesnelerin komşu aktif kenarlarını da (2-hop, maks 5 kenar) döndürür.
pub fn query_memory_edges(
    db_path: &Path,
    query: &str,
    include_history: bool,
    limit: usize,
) -> Vec<Value> {
    if !db_path.exists() || limit == 0 {
        return Vec::new();
    }
    let Ok(conn) = open_sqlite_ro(db_path) else {
        return Vec::new();
    };
    if !table_exists(&conn, "memory_edges") {
        return Vec::new();
    }
    const STOPWORDS: &[&str] = &[
        "bir", "ve", "veya", "bu", "bunu", "buna", "bunun", "şu", "su", "şunu", "sunu",
        "onu", "ona", "onun", "için", "icin", "ile", "olan", "oldu", "olur", "olsun",
        "var", "yok", "nasıl", "nasil", "nedir", "neden", "niye", "neyi", "nereye",
        "nerede", "kim", "kimi", "kaç", "kac", "daha", "çok", "cok", "gibi", "kadar",
        "ama", "fakat", "lakin", "her", "hiç", "hic", "evet", "hayır", "hayir", "tamam",
        "sen", "ben", "biz", "siz", "senin", "benim", "bizim", "sizin", "dedim", "dedin",
        "diyorum", "yine", "tekrar", "şimdi", "simdi", "önce", "once", "sonra", "değil",
        "degil", "biliyorsun", "dimi", "anlamadım", "anlamadim", "aradın", "aradin",
        "kafan", "gitti", "puan", "puanla", "verirsin", "hakkında", "hakkinda", "ilgili",
        "bak", "yap", "ver", "gel", "git", "the", "and", "for", "with", "that", "this",
        "from", "are", "was", "were", "you", "your", "what", "how", "why", "who", "can", "not",
    ];
    let query_trimmed = query.trim();
    let tokens: Vec<String> = normalize_tr_lower(query_trimmed)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 3 && !STOPWORDS.contains(w))
        .map(ToString::to_string)
        .collect();
    if !query_trimmed.is_empty() && tokens.is_empty() {
        return Vec::new();
    }
    let sql = if include_history {
        "SELECT id, subject, predicate, object, norm_subject, norm_predicate, norm_object, confidence, status, valid_from, valid_until
         FROM memory_edges ORDER BY id DESC LIMIT 300"
    } else {
        "SELECT id, subject, predicate, object, norm_subject, norm_predicate, norm_object, confidence, status, valid_from, valid_until
         FROM memory_edges WHERE status = 'active' ORDER BY id DESC LIMIT 300"
    };
    let Ok(mut stmt) = conn.prepare(sql) else {
        return Vec::new();
    };
    let Ok(rows) = stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
            r.get::<_, String>(5)?,
            r.get::<_, String>(6)?,
            r.get::<_, f64>(7)?,
            r.get::<_, String>(8)?,
            r.get::<_, String>(9)?,
            r.get::<_, Option<String>>(10)?,
        ))
    }) else {
        return Vec::new();
    };
    let mut all_edges: Vec<(i64, String, String, String, String, String, String, f64, String, String, Option<String>)> = Vec::new();
    let mut scored: Vec<(f64, i64, String, String, Value)> = Vec::new();
    for row in rows.flatten() {
        let (id, s, p, o, ns, np, no, conf, status, vf, vu) = row;
        all_edges.push((id, s.clone(), p.clone(), o.clone(), ns.clone(), np.clone(), no.clone(), conf, status.clone(), vf.clone(), vu.clone()));
        let mut score = 0.0f64;
        if tokens.is_empty() {
            score = 1.0 + conf;
        } else {
            for t in &tokens {
                if ns == *t || np == *t || no == *t {
                    score += 3.0;
                } else if t.chars().count() >= 4 && (ns.contains(t) || np.contains(t) || no.contains(t)) {
                    score += 1.5;
                }
            }
            if score > 0.0 {
                score += conf;
            }
        }
        if score > 0.0 {
            scored.push((
                score,
                id,
                ns,
                no,
                json!({
                    "id": id,
                    "subject": s,
                    "predicate": p,
                    "object": o,
                    "confidence": conf,
                    "status": status,
                    "valid_from": vf,
                    "valid_until": vu,
                    "hop": 1
                }),
            ));
        }
    }
    scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    let mut seen_ids: std::collections::HashSet<i64> = std::collections::HashSet::new();
    let mut frontier: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut results: Vec<Value> = Vec::new();
    for (_, id, ns, no, val) in scored.into_iter().take(limit.max(1)) {
        seen_ids.insert(id);
        frontier.insert(ns);
        frontier.insert(no);
        results.push(val);
    }
    // 2-hop komşu yürüyüşü (sadece aktif graf aramasında, anlamlı sorguda ve limit bütçesi içinde)
    if !include_history && !tokens.is_empty() && !frontier.is_empty() {
        let mut hops_added = 0usize;
        let max_hops = limit.saturating_sub(results.len()).min(5);
        for (id, s, p, o, ns, _np, no, conf, status, vf, vu) in all_edges {
            if hops_added >= max_hops {
                break;
            }
            if seen_ids.contains(&id) || status != "active" {
                continue;
            }
            if frontier.contains(&ns) || frontier.contains(&no) {
                seen_ids.insert(id);
                hops_added += 1;
                results.push(json!({
                    "id": id,
                    "subject": s,
                    "predicate": p,
                    "object": o,
                    "confidence": conf,
                    "status": status,
                    "valid_from": vf,
                    "valid_until": vu,
                    "hop": 2
                }));
            }
        }
    }
    results
}

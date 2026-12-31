use crate::{normalize_tr_lower, open_sqlite_ro, table_exists, with_db_write};
use rusqlite::{params, types::Value as SqlValue, Connection};
use serde_json::{json, Value};
use std::{collections::HashSet, path::Path};

pub const MAX_EDGE_SUBJECT_CHARS: usize = 200;
pub const MAX_EDGE_PREDICATE_CHARS: usize = 120;
pub const MAX_EDGE_OBJECT_CHARS: usize = 400;

fn memory_edges_columns(conn: &Connection) -> Result<HashSet<String>, rusqlite::Error> {
    let mut stmt = conn.prepare("PRAGMA table_info(memory_edges)")?;
    let rows = stmt.query_map([], |r| r.get::<_, String>(1))?;
    let mut cols = HashSet::new();
    for r in rows {
        cols.insert(r?);
    }
    Ok(cols)
}

fn is_duplicate_column_err(err: &rusqlite::Error) -> bool {
    err.to_string().to_ascii_lowercase().contains("duplicate column name")
}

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
            valid_until TEXT,
            workspace TEXT NOT NULL DEFAULT '',
            recorded_at TEXT NOT NULL DEFAULT ''
        );",
    )?;
    let cols = memory_edges_columns(conn)?;
    if !cols.contains("workspace")
        && let Err(e) = conn.execute_batch(
            "ALTER TABLE memory_edges ADD COLUMN workspace TEXT NOT NULL DEFAULT '';",
        ) && !is_duplicate_column_err(&e)
        {
            return Err(e);
        }
    if !cols.contains("recorded_at")
        && let Err(e) = conn.execute_batch(
            "ALTER TABLE memory_edges ADD COLUMN recorded_at TEXT NOT NULL DEFAULT '';",
        ) && !is_duplicate_column_err(&e)
        {
            return Err(e);
        }
    conn.execute_batch(
        "CREATE INDEX IF NOT EXISTS idx_memory_edges_sp ON memory_edges(norm_subject, norm_predicate, status);
         CREATE INDEX IF NOT EXISTS idx_memory_edges_so ON memory_edges(norm_object, status);
         CREATE INDEX IF NOT EXISTS idx_memory_edges_pred ON memory_edges(norm_predicate, status);
         CREATE INDEX IF NOT EXISTS idx_memory_edges_ws_status ON memory_edges(workspace, status);
         CREATE INDEX IF NOT EXISTS idx_memory_edges_status_id ON memory_edges(status, id DESC);
         CREATE INDEX IF NOT EXISTS idx_memory_edges_status_conf_id ON memory_edges(status, confidence DESC, id DESC);",
    )?;
    Ok(())
}

fn sanitize_edge_field(raw: &str, max_chars: usize) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let chars: Vec<char> = collapsed.chars().collect();
    if chars.len() <= max_chars {
        collapsed
    } else {
        chars.into_iter().take(max_chars).collect::<String>().trim_end().to_string()
    }
}

fn escape_like_literal(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' | '%' | '_' => {
                out.push('\\');
                out.push(ch);
            }
            _ => out.push(ch),
        }
    }
    out
}

/// Zep/Graphiti tarzı çift-zamanlı (bi-temporal) bilgi grafı ekleme (global / varsayılan workspace).
pub fn upsert_memory_edge(
    db_path: &Path,
    subject: &str,
    predicate: &str,
    object: &str,
    confidence: f64,
) -> Result<(i64, usize), String> {
    upsert_memory_edge_scoped(db_path, subject, predicate, object, confidence, "")
}

/// Proje/workspace kapsamlı çift-zamanlı (bi-temporal) bilgi grafı ekleme:
/// - Kontrol karakterlerini temizler ve `subject ≤ 200`, `predicate ≤ 120`, `object ≤ 400` krk tavanı uygular.
/// - Aynı `(özne, ilişki, nesne, workspace)` aktifse tekilleştirir `(id, 0)`.
/// - Aynı `(özne, ilişki, workspace)` için farklı bir `nesne` varsa eski kenarı silmeden
///   `status='superseded', valid_until=ISO-8601 UTC ms` olarak tarihçeler ve yeni kenarı ekler.
pub fn upsert_memory_edge_scoped(
    db_path: &Path,
    subject: &str,
    predicate: &str,
    object: &str,
    confidence: f64,
    workspace: &str,
) -> Result<(i64, usize), String> {
    let s = sanitize_edge_field(subject, MAX_EDGE_SUBJECT_CHARS);
    let p = sanitize_edge_field(predicate, MAX_EDGE_PREDICATE_CHARS);
    let o = sanitize_edge_field(object, MAX_EDGE_OBJECT_CHARS);
    if s.is_empty() || p.is_empty() || o.is_empty() {
        return Err("subject, predicate ve object boş olamaz".into());
    }
    let ns = normalize_tr_lower(&s);
    let np = normalize_tr_lower(&p);
    let no = normalize_tr_lower(&o);
    let ws = normalize_tr_lower(workspace.trim());
    let conf = if confidence.is_finite() {
        confidence.clamp(0.0, 1.0)
    } else {
        0.85
    };
    with_db_write(db_path, |conn| {
        ensure_memory_edges_schema(conn)?;
        let tx = conn.transaction()?;
        if let Ok(existing_id) = tx.query_row(
            "SELECT id FROM memory_edges
             WHERE norm_subject = ?1 AND norm_predicate = ?2 AND norm_object = ?3 AND workspace = ?4 AND status = 'active'
             LIMIT 1",
            params![ns, np, no, ws],
            |r| r.get::<_, i64>(0),
        ) {
            tx.execute(
                "UPDATE memory_edges SET confidence = MAX(confidence, ?1), recorded_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now') WHERE id = ?2",
                params![conf, existing_id],
            )?;
            tx.commit()?;
            return Ok((existing_id, 0));
        }
        let superseded = tx.execute(
            "UPDATE memory_edges
             SET status = 'superseded', valid_until = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
             WHERE norm_subject = ?1 AND norm_predicate = ?2 AND norm_object != ?3 AND workspace = ?4 AND status = 'active'",
            params![ns, np, no, ws],
        )?;
        tx.execute(
            "INSERT INTO memory_edges (subject, predicate, object, norm_subject, norm_predicate, norm_object, confidence, status, valid_from, valid_until, workspace, recorded_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'active', strftime('%Y-%m-%dT%H:%M:%fZ', 'now'), NULL, ?8, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))",
            params![s, p, o, ns, np, no, conf, ws],
        )?;
        let new_id = tx.last_insert_rowid();
        tx.commit()?;
        Ok((new_id, superseded))
    })
}

/// Çift-zamanlı bilgi grafından bir kenarı kimliğine göre siler.
pub fn delete_memory_edge(db_path: &Path, id: i64) -> Result<usize, String> {
    if id <= 0 || !db_path.exists() {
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

/// Bilgi grafındaki `(aktif_kenar, superseded_kenar)` toplam sayılarını tek sorguda döndürür.
pub fn memory_edge_stats(db_path: &Path) -> (i64, i64) {
    if !db_path.exists() {
        return (0, 0);
    }
    let conn = match open_sqlite_ro(db_path) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("[minus-memory-graph] memory_edge_stats veritabanı açma hatası: {e}");
            return (0, 0);
        }
    };
    if !table_exists(&conn, "memory_edges") {
        return (0, 0);
    }
    match conn.query_row(
        "SELECT COALESCE(SUM(CASE WHEN status = 'active' THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN status != 'active' THEN 1 ELSE 0 END), 0)
         FROM memory_edges",
        [],
        |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)),
    ) {
        Ok(pair) => pair,
        Err(e) => {
            eprintln!("[minus-memory-graph] memory_edge_stats sorgu hatası: {e}");
            (0, 0)
        }
    }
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
    blob.as_chunks::<4>()
        .0
        .iter()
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
    if !db_path.exists() || vec.is_empty() || !vec.iter().all(|v| v.is_finite()) {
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

type EdgeRow = (
    i64,
    String,
    String,
    String,
    String,
    String,
    String,
    f64,
    String,
    String,
    Option<String>,
    String,
    String,
);

fn row_to_edge_json(row: &EdgeRow, hop: u8) -> Value {
    let (id, s, p, o, _ns, _np, _no, conf, status, vf, vu, ws, rec) = row;
    json!({
        "id": id,
        "subject": s,
        "predicate": p,
        "object": o,
        "confidence": conf,
        "status": status,
        "valid_from": vf,
        "valid_until": vu,
        "workspace": ws,
        "recorded_at": if rec.is_empty() { vf } else { rec },
        "hop": hop
    })
}

/// Çift-zamanlı bilgi grafında aktif (veya `include_history = true` ile tüm geçmiş) ilişkileri arar.
/// Tüm tablo üzerinde SQL filtreli 1-hop arama + hedefli SQL 2-hop komşu yürüyüşü yapar.
pub fn query_memory_edges(
    db_path: &Path,
    query: &str,
    include_history: bool,
    limit: usize,
) -> Vec<Value> {
    query_memory_edges_scoped(db_path, query, include_history, limit, "")
}

/// Workspace kapsamlı çift-zamanlı bilgi grafı sorgusu:
/// - `workspace` doluysa yalnızca o workspace'e ait kenarlar ile global (`workspace = ''`) kenarları döndürür.
/// - `LIMIT 300` sınırı olmadan tüm tabloda parametrik SQL araması yapar.
/// - 2 karakterlik teknik terimleri (`ai`, `ui`, `db`, `go`, `js`, `ts`, `f1`) tam eşleşmede destekler.
/// - 2-hop komşu kenarlarını `confidence DESC, id DESC` sırasıyla çeker ve `limit >= 3` iken 2-hop açlığını önler.
pub fn query_memory_edges_scoped(
    db_path: &Path,
    query: &str,
    include_history: bool,
    limit: usize,
    workspace: &str,
) -> Vec<Value> {
    if !db_path.exists() || limit == 0 {
        return Vec::new();
    }
    let conn = match open_sqlite_ro(db_path) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("[minus-memory-graph] sqlite okuma hatası: {e}");
            return Vec::new();
        }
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
        "bak", "yap", "ver", "gel", "git", "de", "da", "mi", "mu", "ne", "ya", "ki",
        "the", "and", "for", "with", "that", "this", "from", "are", "was", "were", "you",
        "your", "what", "how", "why", "who", "can", "not", "is", "in", "on", "to", "of",
        "at", "by", "or", "an", "as", "it", "be", "do", "no", "if",
    ];
    let query_trimmed = query.trim();
    let mut tokens: Vec<String> = Vec::new();
    let mut seen_tok: HashSet<String> = HashSet::new();
    for w in normalize_tr_lower(query_trimmed).split(|c: char| !c.is_alphanumeric()) {
        let len = w.chars().count();
        if len >= 2 && !STOPWORDS.contains(&w) && seen_tok.insert(w.to_string()) {
            tokens.push(w.to_string());
            if tokens.len() >= 12 {
                break;
            }
        }
    }
    if !query_trimmed.is_empty() && tokens.is_empty() {
        return Vec::new();
    }

    let Ok(cols) = memory_edges_columns(&conn) else {
        return Vec::new();
    };
    let has_ws = cols.contains("workspace");
    let has_rec = cols.contains("recorded_at");
    let ws_sel = if has_ws { "COALESCE(workspace, '')" } else { "''" };
    let rec_sel = if has_rec { "COALESCE(recorded_at, '')" } else { "''" };
    let ws_norm = normalize_tr_lower(workspace.trim());

    let mut where_clauses: Vec<String> = Vec::new();
    let mut bind_vals: Vec<SqlValue> = Vec::new();
    if !include_history {
        where_clauses.push("status = 'active'".to_string());
    }
    if has_ws && !ws_norm.is_empty() {
        where_clauses.push("(workspace = '' OR workspace = ?)".to_string());
        bind_vals.push(SqlValue::Text(ws_norm.clone()));
    }
    if !tokens.is_empty() {
        let mut tok_conds: Vec<String> = Vec::new();
        for t in &tokens {
            if t.chars().count() >= 4 {
                let pat = format!("%{}%", escape_like_literal(t));
                tok_conds.push(
                    "(norm_subject LIKE ? ESCAPE '\\' OR norm_predicate LIKE ? ESCAPE '\\' OR norm_object LIKE ? ESCAPE '\\')"
                        .to_string(),
                );
                bind_vals.push(SqlValue::Text(pat.clone()));
                bind_vals.push(SqlValue::Text(pat.clone()));
                bind_vals.push(SqlValue::Text(pat));
            } else {
                tok_conds.push("(norm_subject = ? OR norm_predicate = ? OR norm_object = ?)".to_string());
                bind_vals.push(SqlValue::Text(t.clone()));
                bind_vals.push(SqlValue::Text(t.clone()));
                bind_vals.push(SqlValue::Text(t.clone()));
            }
        }
        where_clauses.push(format!("({})", tok_conds.join(" OR ")));
    }

    let where_sql = if where_clauses.is_empty() {
        String::new()
    } else {
        format!("WHERE {}", where_clauses.join(" AND "))
    };
    let fetch_cap = if tokens.is_empty() {
        limit.clamp(1, 500) as i64
    } else {
        600i64
    };
    bind_vals.push(SqlValue::Integer(fetch_cap));
    let sql = format!(
        "SELECT id, subject, predicate, object, norm_subject, norm_predicate, norm_object, confidence, status, valid_from, valid_until, {ws_sel}, {rec_sel}
         FROM memory_edges {where_sql} ORDER BY confidence DESC, id DESC LIMIT ?"
    );

    let mut stmt = match conn.prepare(&sql) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("[minus-memory-graph] sorgu hazırlama hatası: {e}");
            return Vec::new();
        }
    };
    let rows_res = stmt.query_map(rusqlite::params_from_iter(bind_vals.iter()), |r| {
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
            r.get::<_, String>(11)?,
            r.get::<_, String>(12)?,
        ))
    });
    let Ok(rows) = rows_res else {
        return Vec::new();
    };

    let mut scored: Vec<(f64, i64, EdgeRow)> = Vec::new();
    for row in rows.flatten() {
        let mut score = 0.0f64;
        if tokens.is_empty() {
            score = 1.0 + row.7;
        } else {
            for t in &tokens {
                if row.4 == *t || row.5 == *t || row.6 == *t {
                    score += 3.0;
                } else if t.chars().count() >= 4
                    && (row.4.contains(t) || row.5.contains(t) || row.6.contains(t))
                {
                    score += 1.5;
                }
            }
            if score > 0.0 {
                score += row.7;
                if !ws_norm.is_empty() && row.11 == ws_norm {
                    score += 0.5;
                }
            }
        }
        if score > 0.0 {
            let id = row.0;
            scored.push((score, id, row));
        }
    }
    scored.sort_by(|a, b| {
        b.0.partial_cmp(&a.0)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| b.1.cmp(&a.1))
    });

    // 2-hop komşuları için hedefli SQL sorgusu:
    // limit >= 3 iken 1-hop tüm bütçeyi tüketmesin; önce geçici frontier oluşturup 2-hop adaylarını bul.
    let want_two_hop = !include_history && !tokens.is_empty() && limit >= 2;
    let one_hop_initial_cap = limit.max(1);
    let mut hop1_rows: Vec<EdgeRow> = scored
        .into_iter()
        .take(one_hop_initial_cap)
        .map(|(_, _, r)| r)
        .collect();

    let mut hop2_rows: Vec<EdgeRow> = Vec::new();
    if want_two_hop && !hop1_rows.is_empty() {
        let mut seen_ids: HashSet<i64> = hop1_rows.iter().map(|r| r.0).collect();
        let mut frontier: Vec<String> = Vec::new();
        let mut seen_nodes: HashSet<String> = HashSet::new();
        for r in &hop1_rows {
            if seen_nodes.insert(r.4.clone()) {
                frontier.push(r.4.clone());
            }
            if seen_nodes.insert(r.6.clone()) {
                frontier.push(r.6.clone());
            }
            if frontier.len() >= 16 {
                break;
            }
        }
        if !frontier.is_empty() {
            let placeholders = vec!["?"; frontier.len()].join(", ");
            let mut h2_binds: Vec<SqlValue> = Vec::new();
            let mut h2_where = vec!["status = 'active'".to_string()];
            if has_ws && !ws_norm.is_empty() {
                h2_where.push("(workspace = '' OR workspace = ?)".to_string());
                h2_binds.push(SqlValue::Text(ws_norm.clone()));
            }
            h2_where.push(format!(
                "(norm_subject IN ({placeholders}) OR norm_object IN ({placeholders}))"
            ));
            for f in &frontier {
                h2_binds.push(SqlValue::Text(f.clone()));
            }
            for f in &frontier {
                h2_binds.push(SqlValue::Text(f.clone()));
            }
            let h2_sql = format!(
                "SELECT id, subject, predicate, object, norm_subject, norm_predicate, norm_object, confidence, status, valid_from, valid_until, {ws_sel}, {rec_sel}
                 FROM memory_edges WHERE {} ORDER BY confidence DESC, id DESC LIMIT 64",
                h2_where.join(" AND ")
            );
            if let Ok(mut h2_stmt) = conn.prepare(&h2_sql)
                && let Ok(h2_iter) =
                    h2_stmt.query_map(rusqlite::params_from_iter(h2_binds.iter()), |r| {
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
                            r.get::<_, String>(11)?,
                            r.get::<_, String>(12)?,
                        ))
                    })
            {
                for row in h2_iter.flatten() {
                    if seen_ids.insert(row.0) {
                        hop2_rows.push(row);
                        if hop2_rows.len() >= 5 {
                            break;
                        }
                    }
                }
            }
        }
    }

    // Dengeli 1-hop / 2-hop bütçe paylaşımı:
    // limit >= 3 ve gerçek 2-hop komşusu varsa, 1-hop'u en fazla (limit - reserved_h2) ile sınırla.
    if !hop2_rows.is_empty() && limit >= 3 && hop1_rows.len() >= limit {
        let reserved_h2 = if limit >= 5 { 2 } else { 1 }.min(hop2_rows.len());
        hop1_rows.truncate(limit.saturating_sub(reserved_h2));
    }

    let mut results: Vec<Value> = Vec::with_capacity(limit);
    for r in hop1_rows {
        results.push(row_to_edge_json(&r, 1));
    }
    let max_h2 = limit.saturating_sub(results.len()).min(5);
    for r in hop2_rows.into_iter().take(max_h2) {
        results.push(row_to_edge_json(&r, 2));
    }
    results
}

#[cfg(test)]
mod p13_graph_tests {
    use super::*;

    #[test]
    fn p13_graph_indexes_high_confidence_survival_recorded_at_and_single_query_stats() {
        let dir = std::env::temp_dir().join(format!("minus_p13_graph_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("graph.db");

        // 1. İlk yüksek güvenilirlikli kenarı ekle
        let (old_hi_id, sup) = upsert_memory_edge_scoped(&db, "Rust", "hedef", "Performans", 0.99, "projA").unwrap();
        assert_eq!(sup, 0);

        // 2. İndekslerin varlığını doğrula
        let conn = open_sqlite_ro(&db).unwrap();
        let idx_names: HashSet<String> = conn
            .prepare("SELECT name FROM sqlite_master WHERE type='index' AND tbl_name='memory_edges'")
            .unwrap()
            .query_map([], |r| r.get::<_, String>(0))
            .unwrap()
            .flatten()
            .collect();
        assert!(idx_names.contains("idx_memory_edges_ws_status"), "workspace index eksik: {idx_names:?}");
        assert!(idx_names.contains("idx_memory_edges_pred"), "predicate index eksik: {idx_names:?}");
        assert!(idx_names.contains("idx_memory_edges_status_conf_id"), "conf_id index eksik: {idx_names:?}");
        let rec_before: String = conn
            .query_row("SELECT recorded_at FROM memory_edges WHERE id = ?1", params![old_hi_id], |r| r.get(0))
            .unwrap();
        drop(conn);

        // 3. Aktif kenar tekilleştirmede recorded_at güncellenmeli
        std::thread::sleep(std::time::Duration::from_millis(15));
        let (dedup_id, sup2) = upsert_memory_edge_scoped(&db, "Rust", "hedef", "Performans", 0.99, "projA").unwrap();
        assert_eq!(dedup_id, old_hi_id);
        assert_eq!(sup2, 0);
        let rec_after: String = open_sqlite_ro(&db)
            .unwrap()
            .query_row("SELECT recorded_at FROM memory_edges WHERE id = ?1", params![old_hi_id], |r| r.get(0))
            .unwrap();
        assert_ne!(rec_before, rec_after, "Aktif dedup UPDATE recorded_at değerini yenilemeli");

        // 4. 620 adet düşük güvenilirlikli yeni kenar ekle (eski LIMIT 600 ORDER BY id DESC ile eski 0.99 kenar düşüyordu)
        with_db_write(&db, |c| {
            let tx = c.transaction()?;
            for i in 0..620 {
                let obj = format!("dusuk_hedef_{i}");
                tx.execute(
                    "INSERT INTO memory_edges (subject, predicate, object, norm_subject, norm_predicate, norm_object, confidence, status, valid_from, valid_until, workspace, recorded_at)
                     VALUES ('Rust', 'hedef', ?1, 'rust', 'hedef', ?1, 0.2, 'active', '2026-01-01T00:00:00.000Z', NULL, 'proja', '2026-01-01T00:00:00.000Z')",
                    params![obj],
                )?;
            }
            tx.commit()?;
            Ok(())
        })
        .unwrap();

        let hits = query_memory_edges_scoped(&db, "Rust hedef", false, 5, "projA");
        assert!(
            hits.iter().any(|h| h["id"] == json!(old_hi_id)),
            "Yüksek güvenilirlikli eski kenar 600 satır sınırı yüzünden düşmemeli: {hits:?}"
        );

        // 5. Superseded kenar + tek sorgulu memory_edge_stats doğrulaması
        let (_, sup3) = upsert_memory_edge_scoped(&db, "Motor", "durum", "aktif", 0.9, "projA").unwrap();
        assert_eq!(sup3, 0);
        let (_, sup4) = upsert_memory_edge_scoped(&db, "Motor", "durum", "bakim", 0.95, "projA").unwrap();
        assert_eq!(sup4, 1);
        let (active_cnt, sup_cnt) = memory_edge_stats(&db);
        assert_eq!(active_cnt, 622);
        assert_eq!(sup_cnt, 1);

        let _ = std::fs::remove_dir_all(&dir);
    }
}

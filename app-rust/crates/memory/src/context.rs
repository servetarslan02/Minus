use crate::{
    cosine_sim_f32, decode_f32_le_bytes, list_memories,
    normalize_tr_lower, open_sqlite_ro, query_memory_edges, table_exists, truncate_chars,
    GLOBAL_SUMMARY_MAX_CHARS, SESSION_START_MEMORY_LIMIT, SESSION_START_MEMORY_MAX_CHARS,
};
use serde_json::{json, Value};
use std::path::Path;
pub fn build_session_start_context(db_path: &Path) -> String {
    if !db_path.exists() {
        return String::new();
    }
    let mut lines: Vec<String> = Vec::new();
    if let Ok(conn) = open_sqlite_ro(db_path) {
        if table_exists(&conn, "global_summary") {
            if let Ok(summary) = conn.query_row(
                "SELECT content FROM global_summary WHERE id = 1",
                [],
                |r| r.get::<_, String>(0),
            ) {
                let trimmed = summary.trim();
                if !trimmed.is_empty() {
                    let (mut cut, was_cut) = truncate_chars(trimmed, GLOBAL_SUMMARY_MAX_CHARS);
                    cut = cut.trim_end().to_string();
                    if was_cut {
                        cut.push_str(" …");
                    }
                    lines.push(format!("[JARVIS BÜYÜK ÖZET — TÜM SOHBETLER]\n{cut}"));
                }
            }
        }
    }

    let mut active = list_memories(db_path, "", "", 40);
    if !active.is_empty() {
        active.sort_by(|a, b| {
            let ia = a.get("importance").and_then(|v| v.as_f64()).unwrap_or(0.5);
            let ib = b.get("importance").and_then(|v| v.as_f64()).unwrap_or(0.5);
            let ida = a.get("id").and_then(|v| v.as_i64()).unwrap_or(0);
            let idb = b.get("id").and_then(|v| v.as_i64()).unwrap_or(0);
            ib.partial_cmp(&ia)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| idb.cmp(&ida))
        });
        lines.push("[JARVIS MEMORY — AKTİF ÇEKİRDEK HAFIZA]".to_string());
        for m in active.into_iter().take(SESSION_START_MEMORY_LIMIT) {
            let mtype = m
                .get("memory_type")
                .and_then(|v| v.as_str())
                .unwrap_or("semantic");
            let cat = m.get("category").and_then(|v| v.as_str()).unwrap_or("genel");
            let content = m.get("content").and_then(|v| v.as_str()).unwrap_or("");
            let (short, _) = truncate_chars(content, SESSION_START_MEMORY_MAX_CHARS);
            lines.push(format!("- [{mtype}/{cat}] {short}"));
        }
    }

    lines.join("\n")
}

/// SQLite `YYYY-MM-DD HH:MM:SS` veya `YYYY-MM-DD` tarihinden yaklaşık gün yaşını hesaplar (UTF-8 panik güvenli).
fn age_days_from_sqlite_ts(ts: &str) -> f64 {
    let trimmed = ts.trim();
    let Some(prefix) = trimmed.get(0..10) else {
        return 0.0;
    };
    if !prefix.is_ascii() {
        return 0.0;
    }
    let bytes = prefix.as_bytes();
    if bytes[4] != b'-' || bytes[7] != b'-' {
        return 0.0;
    }
    let Ok(y) = prefix[0..4].parse::<i64>() else { return 0.0 };
    let Ok(m) = prefix[5..7].parse::<i64>() else { return 0.0 };
    let Ok(d) = prefix[8..10].parse::<i64>() else { return 0.0 };
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return 0.0;
    }
    // Howard Hinnant civil-from-days ters formülü (yaklaşık gün sayısı)
    let days_from_civil = |year: i64, month: i64, day: i64| -> i64 {
        let y_adj = year - if month <= 2 { 1 } else { 0 };
        let era = if y_adj >= 0 { y_adj } else { y_adj - 399 } / 400;
        let yoe = y_adj - era * 400;
        let m_adj = month + if month > 2 { -3 } else { 9 };
        let doy = (153 * m_adj + 2) / 5 + day - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era * 146_097 + doe - 719_468
    };
    let item_days = days_from_civil(y, m, d);
    let now_days = (std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|dur| dur.as_secs() as i64)
        .unwrap_or(0))
        / 86_400;
    (now_days - item_days).max(0) as f64
}

/// FTS5/BM25 + anahtar kelime eşleşmesi + önem + güncellik çürümesi (recency decay) +
/// erişim sıklığı artışına (access boost) göre otomatik bağlam üretir ve dönen kayıtların
/// `access_count` / `last_accessed_at` alanlarını günceller.
pub fn build_auto_context(db_path: &Path, query: &str, limit: usize) -> Vec<Value> {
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
    let tokens: Vec<String> = normalize_tr_lower(query)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 3 && !STOPWORDS.contains(w))
        .map(|w| w.to_string())
        .collect();
    if tokens.is_empty() {
        return Vec::new();
    }

    // FTS5/BM25 puanlarını (varsa) önceden çek: daha küçük (daha negatif) bm25 = daha yüksek alaka.
    let mut fts_scores: std::collections::HashMap<i64, f64> = std::collections::HashMap::new();
    if let Ok(conn) = open_sqlite_ro(db_path) {
        if table_exists(&conn, "memory_items_fts") {
            let fts_expr = tokens
                .iter()
                .take(8)
                .map(|t| format!("\"{}\"*", t.replace('"', "")))
                .collect::<Vec<_>>()
                .join(" OR ");
            if !fts_expr.is_empty() {
                if let Ok(mut st) = conn.prepare(
                    "SELECT rowid, bm25(memory_items_fts) FROM memory_items_fts WHERE memory_items_fts MATCH ?1 ORDER BY bm25(memory_items_fts) LIMIT 120",
                ) {
                    if let Ok(rows) = st.query_map(rusqlite::params![fts_expr], |r| {
                        Ok((r.get::<_, i64>(0)?, r.get::<_, f64>(1).unwrap_or(0.0)))
                    }) {
                        for (rid, raw_bm25) in rows.flatten() {
                            // SQLite bm25 değerleri genellikle negatif; mutlak değeri büyüdükçe alaka artar.
                            let norm_bm25 = (raw_bm25.abs().min(12.0) / 4.0).clamp(0.25, 3.0);
                            fts_scores.insert(rid, norm_bm25);
                        }
                    }
                }
            }
        }
    }

    let mut all = list_memories(db_path, "", "", 300);
    // 300 kayıt tavanının dışında kalmış ama FTS5/BM25 isabeti almış aktif kayıtları da adaylara ekle
    if !fts_scores.is_empty() {
        let seen_ids: std::collections::HashSet<i64> = all
            .iter()
            .filter_map(|v| v.get("id").and_then(|x| x.as_i64()))
            .collect();
        let missing_ids: Vec<i64> = fts_scores
            .keys()
            .copied()
            .filter(|id| !seen_ids.contains(id))
            .collect();
        if !missing_ids.is_empty() {
            if let Ok(conn) = open_sqlite_ro(db_path) {
                if table_exists(&conn, "memory_items") {
                    let cols: Vec<String> = conn
                        .prepare("PRAGMA table_info(memory_items)")
                        .ok()
                        .and_then(|mut s| s.query_map([], |r| r.get::<_, String>(1)).ok().map(|rs| rs.flatten().collect()))
                        .unwrap_or_default();
                    let has_acc = cols.iter().any(|c| c == "access_count");
                    let has_last = cols.iter().any(|c| c == "last_accessed_at");
                    let acc_expr = if has_acc { "COALESCE(access_count, 0)" } else { "0" };
                    let last_expr = if has_last { "COALESCE(last_accessed_at, '')" } else { "''" };
                    let sql = format!(
                        "SELECT id, content, COALESCE(category,'genel'), COALESCE(keywords,''), COALESCE(importance,0.5), COALESCE(created_at,''), COALESCE(updated_at,''), COALESCE(memory_type,'semantic'), {acc_expr}, {last_expr} FROM memory_items WHERE id = ?1 AND status = 'active'"
                    );
                    if let Ok(mut st) = conn.prepare(&sql) {
                        for mid in missing_ids {
                            if let Ok(val) = st.query_row(rusqlite::params![mid], |r| {
                                Ok(json!({
                                    "id": r.get::<_, i64>(0)?,
                                    "content": r.get::<_, String>(1).unwrap_or_default(),
                                    "category": r.get::<_, String>(2).unwrap_or_else(|_| "genel".into()),
                                    "keywords": r.get::<_, String>(3).unwrap_or_default(),
                                    "importance": r.get::<_, f64>(4).unwrap_or(0.5),
                                    "created_at": r.get::<_, String>(5).unwrap_or_default(),
                                    "updated_at": r.get::<_, String>(6).unwrap_or_default(),
                                    "memory_type": r.get::<_, String>(7).unwrap_or_else(|_| "semantic".into()),
                                    "access_count": r.get::<_, i64>(8).unwrap_or(0),
                                    "last_accessed_at": r.get::<_, String>(9).unwrap_or_default(),
                                }))
                            }) {
                                all.push(val);
                            }
                        }
                    }
                }
            }
        }
    }
    let mut scored: Vec<(f64, Value)> = Vec::new();
    for item in all {
        let id = item.get("id").and_then(|v| v.as_i64()).unwrap_or(0);
        let content = normalize_tr_lower(
            item.get("content")
                .and_then(|v| v.as_str())
                .unwrap_or(""),
        );
        let keywords = normalize_tr_lower(
            item.get("keywords")
                .and_then(|v| v.as_str())
                .unwrap_or(""),
        );
        let words: Vec<&str> = content
            .split(|c: char| !c.is_alphanumeric())
            .chain(keywords.split(|c: char| !c.is_alphanumeric()))
            .filter(|w| !w.is_empty())
            .collect();
        let importance = item
            .get("importance")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.5);
        let access_count = item
            .get("access_count")
            .and_then(|v| v.as_i64())
            .unwrap_or(0)
            .max(0) as f64;
        let ts = item
            .get("updated_at")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .or_else(|| item.get("created_at").and_then(|v| v.as_str()))
            .unwrap_or("");
        let age_days = age_days_from_sqlite_ts(ts);
        let recency_boost = 1.0 / (1.0 + age_days / 30.0);
        let access_boost = (access_count + 1.0).ln() * 0.45;

        let mut match_score = 0.0f64;
        for t in &tokens {
            if words.iter().any(|w| *w == t.as_str()) {
                match_score += 3.0;
            } else if t.chars().count() >= 4 && (content.contains(t) || keywords.contains(t)) {
                match_score += 1.5;
            }
        }
        let bm25_bonus = fts_scores.get(&id).copied().unwrap_or(0.0);
        // En az 1 tam kelime eşleşmesi (3.0) veya 2+ kök eşleşmesi veya güçlü FTS5/BM25 + kök eşleşmesi şartı
        if match_score >= 3.0 || (bm25_bonus >= 1.0 && match_score >= 1.5) {
            let score = match_score + bm25_bonus + importance + recency_boost + access_boost;
            scored.push((score, item));
        }
    }
    scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    let out: Vec<Value> = scored.into_iter().take(limit).map(|(_, v)| v).collect();
    let hit_ids: Vec<i64> = out
        .iter()
        .filter_map(|v| v.get("id").and_then(|x| x.as_i64()))
        .collect();
    if !hit_ids.is_empty() {
        crate::touch_memory_access(db_path, &hit_ids);
    }
    out
}

/// `hooks_bridge.py` (`cmd_prompt`) birebir Rust karşılığı.
/// Boş, `/` ile başlayan veya 12 karakterden kısa promptlarda bağlam üretmez; en fazla 3 kayıt + aktif bilgi grafı döner.
pub fn build_prompt_context(db_path: &Path, prompt: &str) -> String {
    build_prompt_context_hybrid(db_path, prompt, None)
}

/// Hibrit hafıza bağlamı: kelime+stopword+önem skorlamasına opsiyonel vektör kosinüs benzerliğini ve
/// 2-hop çift-zamanlı bilgi grafı ilişkilerini birleştirir (`query_embedding = None` ise 0 ms yerel).
pub fn build_prompt_context_hybrid(
    db_path: &Path,
    prompt: &str,
    query_embedding: Option<&[f32]>,
) -> String {
    let p = prompt.trim();
    if p.is_empty() || p.starts_with('/') || p.chars().count() < 12 {
        return String::new();
    }
    let mut items = build_auto_context(db_path, p, 3);
    if let (Some(q_vec), Ok(conn)) = (query_embedding, open_sqlite_ro(db_path)) {
        if table_exists(&conn, "memory_items") && !q_vec.is_empty() {
            let has_emb = conn
                .prepare("PRAGMA table_info(memory_items)")
                .ok()
                .and_then(|mut st| {
                    st.query_map([], |r| r.get::<_, String>(1))
                        .ok()
                        .map(|rows| rows.flatten().any(|n| n == "embedding"))
                })
                .unwrap_or(false);
            if has_emb {
                let mut vec_hits: Vec<(f64, Value)> = Vec::new();
                if let Ok(mut st) = conn.prepare(
                    "SELECT id, content, category, keywords, importance, memory_type, embedding
                     FROM memory_items WHERE status = 'active' AND embedding IS NOT NULL
                     ORDER BY importance DESC, id DESC LIMIT 200",
                ) {
                    if let Ok(rows) = st.query_map([], |r| {
                        Ok((
                            r.get::<_, i64>(0)?,
                            r.get::<_, String>(1).unwrap_or_default(),
                            r.get::<_, String>(2).unwrap_or_else(|_| "genel".into()),
                            r.get::<_, String>(3).unwrap_or_default(),
                            r.get::<_, f64>(4).unwrap_or(0.5),
                            r.get::<_, String>(5).unwrap_or_else(|_| "semantic".into()),
                            r.get::<_, Vec<u8>>(6).unwrap_or_default(),
                        ))
                    }) {
                        for (id, content, cat, kw, imp, mtype, blob) in rows.flatten() {
                            let emb = decode_f32_le_bytes(&blob);
                            let sim = cosine_sim_f32(q_vec, &emb);
                            if sim >= 0.62 {
                                vec_hits.push((
                                    sim * 4.0 + imp,
                                    json!({
                                        "id": id,
                                        "content": content,
                                        "category": cat,
                                        "keywords": kw,
                                        "importance": imp,
                                        "memory_type": mtype,
                                        "_sim": sim
                                    }),
                                ));
                            }
                        }
                    }
                }
                vec_hits.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
                let mut seen_ids: std::collections::HashSet<i64> = items
                    .iter()
                    .filter_map(|v| v.get("id").and_then(|x| x.as_i64()))
                    .collect();
                let mut vec_touched: Vec<i64> = Vec::new();
                for (_, vh) in vec_hits {
                    let sim = vh.get("_sim").and_then(|x| x.as_f64()).unwrap_or(0.0);
                    let Some(vid) = vh.get("id").and_then(|x| x.as_i64()) else {
                        continue;
                    };
                    if !seen_ids.insert(vid) {
                        continue;
                    }
                    if items.len() < 3 {
                        vec_touched.push(vid);
                        items.push(vh);
                    } else if sim >= 0.72 {
                        // Sözlüksel arama 3 zayıf sonuç döndürdüyse bile yüksek kosinüs benzerlikli
                        // en güçlü anlamsal kayda 1 yuva ayır (bulut embedding boşa gitmesin).
                        items.pop();
                        vec_touched.push(vid);
                        items.push(vh);
                        break;
                    } else {
                        break;
                    }
                }
                if !vec_touched.is_empty() {
                    crate::touch_memory_access(db_path, &vec_touched);
                }
            }
        }
    }
    let edges = query_memory_edges(db_path, p, false, 3);
    if items.is_empty() && edges.is_empty() {
        return String::new();
    }
    let mut lines: Vec<String> = Vec::new();
    if !items.is_empty() {
        lines.push("[JARVIS MEMORY — İLGİLİ BAĞLAM]".to_string());
        for m in items {
            let mtype = m
                .get("memory_type")
                .and_then(|v| v.as_str())
                .unwrap_or("semantic");
            let cat = m.get("category").and_then(|v| v.as_str()).unwrap_or("genel");
            let content = m.get("content").and_then(|v| v.as_str()).unwrap_or("");
            let (mut cut, was_cut) = truncate_chars(content.trim(), 600);
            if was_cut {
                cut.push_str(" …");
            }
            lines.push(format!("- [{mtype}/{cat}] {cut}"));
        }
    }
    if !edges.is_empty() {
        lines.push("[JARVIS BİLGİ GRAFI — AKTİF İLİŞKİLER]".to_string());
        for e in edges {
            let s = e.get("subject").and_then(|v| v.as_str()).unwrap_or("");
            let pred = e.get("predicate").and_then(|v| v.as_str()).unwrap_or("");
            let o = e.get("object").and_then(|v| v.as_str()).unwrap_or("");
            lines.push(format!("- {s} --[{pred}]--> {o}"));
        }
    }
    lines.join("\n")
}

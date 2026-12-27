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

/// Anahtar kelime eşleşmesi (stopword filtreli + tam kelime öncelikli) + önem puanına göre otomatik bağlam üretir.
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
    let all = list_memories(db_path, "", "", 300);
    let mut scored: Vec<(f64, Value)> = Vec::new();
    for item in all {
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
        let mut match_score = 0.0f64;
        for t in &tokens {
            if words.iter().any(|w| *w == t.as_str()) {
                match_score += 3.0;
            } else if t.chars().count() >= 4 && (content.contains(t) || keywords.contains(t)) {
                match_score += 1.5;
            }
        }
        // En az 1 tam kelime eşleşmesi (3.0) veya 2+ güçlü kök/alt-dize eşleşmesi şartı
        if match_score >= 3.0 {
            let score = match_score + importance;
            scored.push((score, item));
        }
    }
    scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    scored.into_iter().take(limit).map(|(_, v)| v).collect()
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
                     FROM memory_items WHERE status = 'active' AND embedding IS NOT NULL LIMIT 200",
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
                                        "memory_type": mtype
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
                for (_, vh) in vec_hits {
                    if items.len() >= 3 {
                        break;
                    }
                    if let Some(vid) = vh.get("id").and_then(|x| x.as_i64()) {
                        if seen_ids.insert(vid) {
                            items.push(vh);
                        }
                    }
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
            lines.push(format!("- [{mtype}/{cat}] {content}"));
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

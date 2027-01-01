//! Hafızanın tek araması: anlam (vektör) ve kelime (FTS5/BM25) puanı birleşir; önem, tazelik ve kullanım
//! sıklığı eşitlikleri çözer. Vektör yoksa aynı arama yalnızca kelimeyle çalışır.

use crate::context::{age_days_from_sqlite_ts, normalize_workspace_key};
use crate::maintenance::compute_memory_quality_score;
use crate::{normalize_tr_lower, schema, with_db_write};
use rusqlite::{params, Connection, Row};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
};

/// Sorgunun vektörü ve onu üreten model; yalnızca aynı modelin vektörleriyle karşılaştırılır.
#[derive(Clone, Debug)]
pub struct QueryVector {
    pub model: String,
    pub values: Vec<f32>,
}

/// Ne kadar emin olunsun: `Strict` istenmeden eklenen bağlam, `Loose` modelin ya da kullanıcının kendi araması için.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Relevance {
    Strict,
    Loose,
}

pub struct MemoryQuery<'a> {
    pub text: &'a str,
    pub vector: Option<&'a QueryVector>,
    pub category: &'a str,
    pub workspace: &'a str,
    pub limit: usize,
    pub relevance: Relevance,
}

/// Benzerlik eşikleri modele göre değişir; ilgili ve ilgisiz soruların ölçülen benzerliklerinin arasından seçildi.
pub fn similarity_floor(model: &str, relevance: Relevance) -> f64 {
    let (strict, loose) = match model.rsplit('/').next().unwrap_or(model) {
        "gemini-embedding-2" => (0.685, 0.64),
        "gemini-embedding-001" => (0.635, 0.60),
        "qwen3-embedding-0.6b" => (0.495, 0.42),
        "bge-m3" => (0.52, 0.42),
        _ => (0.62, 0.50),
    };
    if relevance == Relevance::Strict { strict } else { loose }
}

pub(crate) const STOPWORDS: &[&str] = &[
    "bir", "ve", "veya", "bu", "bunu", "buna", "bunun", "şu", "şunu", "onu", "ona", "onun", "için", "icin", "ile", "olan", "oldu",
    "olur", "olsun", "var", "yok", "nasıl", "nasil", "nedir", "neden", "niye", "neyi", "nereye", "nerede", "kim", "kimi", "kaç", "kac",
    "hangi", "hangisi", "daha", "çok", "cok", "gibi", "kadar", "ama", "fakat", "her", "hiç", "hic", "evet", "hayır", "hayir", "tamam",
    "sen", "ben", "biz", "siz", "senin", "benim", "bizim", "sizin", "bana", "sana", "dedim", "dedin", "diyorum", "yine", "tekrar",
    "şimdi", "simdi", "önce", "once", "sonra", "değil", "degil", "misin", "musun", "hakkında", "hakkinda", "ilgili", "bak", "yap", "yaz",
    "ver", "gel", "git", "the", "and", "for", "with", "that", "this", "from", "are", "was", "were", "you", "your", "what", "which", "how",
    "why", "who", "when", "where", "did", "does", "has", "have", "had", "can", "would", "about", "been", "their", "its", "not", "her", "his", "she",
];

/// Küçük harfe indirir ve Türkçe aksanları atar.
pub(crate) fn fold(text: &str) -> String {
    normalize_tr_lower(text)
        .chars()
        .map(|c| match c {
            'ş' => 's',
            'ğ' => 'g',
            'ü' | 'û' => 'u',
            'ö' => 'o',
            'ç' => 'c',
            'â' => 'a',
            'î' => 'i',
            c => c,
        })
        .collect()
}

/// FTS5'in `unicode61` ayrıştırıcısı gibi, aksanları atarak kelimelere böler.
pub(crate) fn words(text: &str) -> Vec<String> {
    fold(text)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

/// Sorgunun ayırt edici kelimelerinin kökleri: Türkçe ekler sonda olduğundan ilk harfler yeterlidir.
pub(crate) fn query_stems(text: &str) -> Vec<String> {
    let stop: HashSet<String> = STOPWORDS.iter().flat_map(|w| words(w)).collect();
    let mut stems: Vec<String> = Vec::new();
    for word in words(text) {
        let length = word.chars().count();
        if (length < 3 && !word.chars().all(|c| c.is_ascii_digit())) || stop.contains(&word) {
            continue;
        }
        let digits = word.chars().any(|c| c.is_ascii_digit());
        let stem: String = if length >= 5 && !digits { word.chars().take((length - 1).min(5)).collect() } else { word };
        if !stems.contains(&stem) {
            stems.push(stem);
        }
    }
    stems.truncate(24);
    stems
}

/// Her kaydın, sorgunun kaç ayrı kelimesini taşıdığı.
fn matched_stems(conn: &Connection, stems: &[String]) -> rusqlite::Result<HashMap<i64, usize>> {
    let mut statement = conn.prepare_cached("SELECT rowid FROM memory_items_fts WHERE memory_items_fts MATCH ?1")?;
    let mut found = HashMap::new();
    for stem in stems {
        let mut rows = statement.query([format!("\"{stem}\"*")])?;
        while let Some(row) = rows.next()? {
            *found.entry(row.get(0)?).or_default() += 1;
        }
    }
    Ok(found)
}

fn bm25_scores(conn: &Connection, stems: &[String]) -> rusqlite::Result<HashMap<i64, f64>> {
    if stems.is_empty() {
        return Ok(HashMap::new());
    }
    let expression = stems.iter().map(|s| format!("\"{s}\"*")).collect::<Vec<_>>().join(" OR ");
    conn.prepare_cached(
        "SELECT rowid, -bm25(memory_items_fts, 1.0, 1.0, 0.3) FROM memory_items_fts WHERE memory_items_fts MATCH ?1 ORDER BY 2 DESC LIMIT 400",
    )?
    .query_map([expression], |r| Ok((r.get(0)?, r.get(1)?)))?
    .collect()
}

pub(crate) fn unit(values: &[f32]) -> Option<Vec<f32>> {
    let norm = values.iter().map(|v| f64::from(*v).powi(2)).sum::<f64>().sqrt();
    (norm.is_finite() && norm > 0.0).then(|| values.iter().map(|v| (f64::from(*v) / norm) as f32).collect())
}

/// İkisi de birim uzunlukta olduğundan iç çarpım kosinüs benzerliğidir; `blob` küçük uçlu f32 dizisidir.
fn dot_blob(query: &[f32], blob: &[u8]) -> Option<f64> {
    let (chunks, rest) = blob.as_chunks::<4>();
    if !rest.is_empty() || chunks.len() != query.len() {
        return None;
    }
    let (query_lanes, query_tail) = query.as_chunks::<8>();
    let (blob_lanes, blob_tail) = chunks.as_chunks::<8>();
    let mut lanes = [0f32; 8];
    for (q, b) in query_lanes.iter().zip(blob_lanes) {
        for ((lane, q), b) in lanes.iter_mut().zip(q).zip(b) {
            *lane += q * f32::from_le_bytes(*b);
        }
    }
    let tail: f32 = query_tail.iter().zip(blob_tail).map(|(q, b)| q * f32::from_le_bytes(*b)).sum();
    Some(f64::from(lanes.iter().sum::<f32>() + tail))
}

fn similarities(conn: &Connection, vector: Option<&QueryVector>) -> rusqlite::Result<HashMap<i64, f64>> {
    let Some((model, query)) = vector.and_then(|v| Some((&v.model, unit(&v.values)?))) else {
        return Ok(HashMap::new());
    };
    let mut found = HashMap::new();
    let mut statement = conn.prepare_cached(
        "SELECT memory_id, vector FROM memory_vectors WHERE model = ?1",
    )?;
    let mut rows = statement.query([model])?;
    while let Some(row) = rows.next()? {
        if let Some(score) = dot_blob(&query, row.get_ref(1)?.as_blob()?) {
            found.insert(row.get(0)?, score);
        }
    }
    Ok(found)
}

pub(crate) const ITEM_COLUMNS: &str = "id, content, COALESCE(category, 'genel'), COALESCE(keywords, ''), COALESCE(importance, 0.5), \
     COALESCE(created_at, ''), COALESCE(NULLIF(updated_at, ''), created_at, ''), COALESCE(memory_type, 'semantic'), status, workspace, \
     access_count, COALESCE(last_accessed_at, ''), COALESCE(verified, 0), merged_into, \
     EXISTS(SELECT 1 FROM memory_vectors v WHERE v.memory_id = memory_items.id)";

pub(crate) fn item_json(r: &Row<'_>) -> rusqlite::Result<Value> {
    let importance: f64 = r.get(4)?;
    let importance = if importance.is_finite() { importance.clamp(0.0, 1.0) } else { 0.5 };
    let updated_at: String = r.get(6)?;
    let access_count: i64 = r.get(10)?;
    let quality = compute_memory_quality_score(importance, age_days_from_sqlite_ts(&updated_at), access_count, r.get::<_, i64>(12)? > 0);
    Ok(json!({
        "id": r.get::<_, i64>(0)?,
        "content": r.get::<_, String>(1)?,
        "category": r.get::<_, String>(2)?,
        "keywords": r.get::<_, String>(3)?,
        "importance": importance,
        "quality_score": (quality * 100.0).round() / 100.0,
        "created_at": r.get::<_, String>(5)?,
        "updated_at": updated_at,
        "memory_type": r.get::<_, String>(7)?,
        "status": r.get::<_, String>(8)?,
        "workspace": r.get::<_, String>(9)?,
        "access_count": access_count,
        "last_accessed_at": r.get::<_, String>(11)?,
        "merged_into": r.get::<_, Option<i64>>(13)?,
        "has_embedding": r.get::<_, bool>(14)?,
    }))
}

/// Kayıt başka bir çalışma alanına aitse görünmez; genel kayıtlar her yerde görünür.
pub(crate) fn visible_in(item: &Value, workspace_key: &str) -> bool {
    let own = normalize_workspace_key(item["workspace"].as_str().unwrap_or(""));
    workspace_key.is_empty() || own.is_empty() || own == workspace_key
}

pub fn search_memories(db_path: &Path, query: &MemoryQuery<'_>) -> Vec<Value> {
    if query.limit == 0 || query.text.trim().is_empty() {
        return Vec::new();
    }
    let Some(conn) = schema::open_memory(db_path) else { return Vec::new() };
    // Vektörler her aramada baştan sona okunur; belleğe eşlemek bunu üç kat hızlandırır.
    if let Err(e) = conn.execute_batch("PRAGMA mmap_size = 268435456;") {
        eprintln!("[minus-memory] bellek eşlemesi açılamadı: {e}");
    }
    search(&conn, query).unwrap_or_else(|e| {
        eprintln!("[minus-memory] arama başarısız: {e}");
        Vec::new()
    })
}

/// Kelime puanının anlam puanına katkısı. LoCoMo'nun 1.531 sorusunda ölçülerek seçildi (`examples/locomo.rs`).
const KEYWORD_WEIGHT: f64 = 0.03;

fn search(conn: &Connection, query: &MemoryQuery<'_>) -> rusqlite::Result<Vec<Value>> {
    let stems = query_stems(query.text);
    let bm25 = bm25_scores(conn, &stems)?;
    let matched = matched_stems(conn, &stems)?;
    let similar = similarities(conn, query.vector)?;
    let floor = query.vector.map_or(1.0, |v| similarity_floor(&v.model, query.relevance));
    let phrase = normalize_tr_lower(query.text.trim());
    let category = normalize_tr_lower(query.category.trim());
    let workspace = normalize_workspace_key(query.workspace);
    let strict = query.relevance == Relevance::Strict;

    // Önce yalnızca puanlanır; kaydın tamamı en iyi adaylar için okunur.
    let mut scored: Vec<(f64, i64)> = Vec::new();
    let mut statement = conn.prepare_cached("SELECT id, normalized_content, COALESCE(keywords, '') FROM memory_items WHERE status = 'active'")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let id: i64 = row.get(0)?;
        let similarity = similar.get(&id).copied();
        let matched = matched.get(&id).copied().unwrap_or(0);
        // Yarım kelimeyle arama: "olaris", "Polaris" kaydını da bulur.
        let phrase_found = !strict && phrase.chars().count() >= 3 && {
            let keywords = row.get_ref(2)?.as_str()?;
            row.get_ref(1)?.as_str()?.contains(&phrase) || (!keywords.is_empty() && normalize_tr_lower(keywords).contains(&phrase))
        };
        let coverage = if stems.is_empty() { 0.0 } else { matched as f64 / stems.len() as f64 };
        let by_words = if strict {
            coverage >= 0.99 && (matched >= 2 || similar.is_empty()) || (similar.is_empty() && matched >= 2 && coverage >= 0.5)
        } else {
            phrase_found || (similar.is_empty() && matched > 0) || coverage >= 0.5
        };
        if !by_words && similarity.is_none_or(|s| s < floor) {
            continue;
        }
        // Vektörü henüz üretilmemiş ama kelimesi tutan kayıt, eşikteymiş gibi sayılır.
        let meaning = similarity.unwrap_or(if query.vector.is_some() { floor } else { 0.0 });
        let keyword = bm25.get(&id).copied().unwrap_or(0.0);
        scored.push((meaning + KEYWORD_WEIGHT * keyword + if phrase_found { 0.04 } else { 0.0 }, id));
    }
    scored.sort_by(|a, b| b.0.total_cmp(&a.0));

    // Kalite ve çalışma alanı payı en çok bu kadardır; daha gerideki aday sıralamaya giremez.
    const MAX_TIE_BREAK: f64 = 0.045;
    let mut read = conn.prepare_cached(&format!("SELECT {ITEM_COLUMNS} FROM memory_items WHERE id = ?1"))?;
    let mut candidates: Vec<(f64, Value)> = Vec::new();
    for (score, id) in scored {
        if candidates.len() >= query.limit * 2 && score + MAX_TIE_BREAK < candidates[query.limit * 2 - 1].0 {
            break;
        }
        let item = read.query_row([id], item_json)?;
        if (!category.is_empty() && normalize_tr_lower(item["category"].as_str().unwrap_or("").trim()) != category) || !visible_in(&item, &workspace) {
            continue;
        }
        let own_workspace = !workspace.is_empty() && normalize_workspace_key(item["workspace"].as_str().unwrap_or("")) == workspace;
        let tie_break = 0.015 * item["quality_score"].as_f64().unwrap_or(0.0) + if own_workspace { 0.03 } else { 0.0 };
        candidates.push((score + tie_break, item));
    }
    candidates.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut chosen: Vec<Value> = Vec::new();
    let mut chosen_words: Vec<HashSet<String>> = Vec::new();
    for (score, mut item) in candidates {
        if strict {
            let own = word_set(item["content"].as_str().unwrap_or(""));
            if chosen_words.iter().any(|other| overlap(other, &own) > 0.85) {
                continue;
            }
            chosen_words.push(own);
        }
        item["score"] = json!((score * 1000.0).round() / 1000.0);
        chosen.push(item);
        if chosen.len() == query.limit {
            break;
        }
    }
    Ok(chosen)
}

pub(crate) fn overlap(a: &HashSet<String>, b: &HashSet<String>) -> f64 {
    let shared = a.intersection(b).count();
    let total = a.len() + b.len() - shared;
    if total == 0 { 0.0 } else { shared as f64 / total as f64 }
}

pub(crate) fn word_set(text: &str) -> HashSet<String> {
    words(text).into_iter().collect()
}

/// Kelimeleri ne kadar örtüşürse iki kayıt tekrar sayılır.
const DUPLICATE_WORDS: f64 = 0.82;

/// Anlamı ne kadar yakınsa iki kayıt tekrar sayılır; gerçek kayıtlardaki tekrarlar ölçülerek seçildi.
fn duplicate_floor(model: &str) -> f64 {
    match model.rsplit('/').next().unwrap_or(model) {
        "gemini-embedding-2" => 0.93,
        "qwen3-embedding-0.6b" => 0.86,
        _ => 0.95,
    }
}

/// Sayı, sürüm, yol ve olumsuzluk taşıyan kelimeler; bunlar farklıysa iki kayıt aynı bilgi değildir.
fn decisive_words(words: &HashSet<String>) -> HashSet<&str> {
    const NEGATIVE: [&str; 9] = ["degil", "yok", "asla", "hic", "kapali", "not", "never", "no", "without"];
    let negative_verb = |w: &str| w.chars().count() > 4 && ["mez", "maz", "miyor", "muyor", "me", "ma", "mesin", "masin", "meyin", "mayin"].iter().any(|e| w.ends_with(e));
    words
        .iter()
        .map(String::as_str)
        .filter(|w| w.chars().any(|c| c.is_ascii_digit()) || NEGATIVE.contains(w) || negative_verb(&w.replace('ı', "i")))
        .collect()
}

/// İki metin aynı bilgiyi mi anlatıyor? `meaning`: ortak modelin adı ve benzerliği.
pub(crate) fn same_fact(a: &HashSet<String>, b: &HashSet<String>, meaning: Option<(&str, f64)>) -> bool {
    decisive_words(a) == decisive_words(b)
        && (overlap(a, b) >= DUPLICATE_WORDS || meaning.is_some_and(|(model, similarity)| similarity >= duplicate_floor(model)))
}

/// Yeni metin zaten kayıtlı bir bilgiyi tekrarlıyorsa o kaydın kimliği ve metni.
pub fn duplicate_of(db_path: &Path, content: &str, vector: Option<&QueryVector>) -> Option<(i64, String)> {
    let conn = schema::open_memory(db_path)?;
    let own = word_set(content);
    let run = || -> rusqlite::Result<Option<(i64, String)>> {
        let near: HashMap<i64, f64> = similarities(&conn, vector)?.into_iter().collect();
        let model = vector.map_or("", |v| v.model.as_str());
        let mut statement = conn.prepare("SELECT id, content FROM memory_items WHERE status = 'active' ORDER BY id DESC")?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            let (id, text): (i64, String) = (row.get(0)?, row.get(1)?);
            if same_fact(&own, &word_set(&text), near.get(&id).map(|s| (model, *s))) {
                return Ok(Some((id, text)));
            }
        }
        Ok(None)
    };
    run().unwrap_or_else(|e| {
        eprintln!("[minus-memory] tekrar denetimi yapılamadı: {e}");
        None
    })
}

/// Verilen andan sonra eklenen ya da değişen etkin kayıt sayısı.
pub fn memories_changed_since(db_path: &Path, since: &str) -> MemoryChanges {
    let count = |conn: &Connection, condition: &str| {
        let sql = format!("SELECT COUNT(*) FROM memory_items WHERE {condition} AND updated_at > ?1");
        conn.query_row(&sql, [since], |r| r.get::<_, i64>(0)).unwrap_or(0) as usize
    };
    schema::open_memory(db_path)
        .map(|conn| MemoryChanges { active: count(&conn, "status = 'active'"), retired: count(&conn, "status != 'active'") })
        .unwrap_or_default()
}

/// Belli bir andan sonra değişen kayıt sayıları.
#[derive(Default, Debug, PartialEq, Eq)]
pub struct MemoryChanges {
    pub active: usize,
    /// Yerine yenisi geçen ya da arşive kaldırılan kayıtlar; bunlara dayanan özet artık yanlış olabilir.
    pub retired: usize,
}

pub fn set_memory_vector(db_path: &Path, id: i64, vector: &QueryVector) -> Result<(), String> {
    let values = unit(&vector.values).ok_or("Geçersiz vektör")?;
    let blob: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
    with_db_write(db_path, |conn| {
        schema::prepare(conn)?;
        conn.execute(
            "INSERT OR REPLACE INTO memory_vectors (memory_id, model, vector) SELECT id, ?2, ?3 FROM memory_items WHERE id = ?1",
            params![id, vector.model, blob],
        )?;
        Ok(())
    })
}

/// Bu modelle vektörü olmayan etkin kayıtlar; arka plan işi bunları tamamlar.
pub fn memories_without_vector(db_path: &Path, model: &str, limit: usize) -> Vec<(i64, String)> {
    let Some(conn) = schema::open_memory(db_path) else { return Vec::new() };
    let run = || -> rusqlite::Result<Vec<(i64, String)>> {
        conn.prepare(
            "SELECT id, content FROM memory_items m WHERE status = 'active'
             AND NOT EXISTS (SELECT 1 FROM memory_vectors v WHERE v.memory_id = m.id AND v.model = ?1) ORDER BY id DESC LIMIT ?2",
        )?
        .query_map(params![model, limit as i64], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect()
    };
    run().unwrap_or_default()
}

/// Etkin her kaydın bu modelle üretilmiş vektörü var mı.
pub fn vectors_complete(db_path: &Path, model: &str) -> bool {
    memories_without_vector(db_path, model, 1).is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::*;
    use crate::{add_memory_scoped, consolidate_memories, prune_old_memories, record_memory_episode, set_memory_archived};

    fn temp_db(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("minus_search_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("memory.db")
    }

    fn ids(items: &[Value]) -> Vec<i64> {
        items.iter().filter_map(|m| m["id"].as_i64()).collect()
    }

    fn loose(db: &Path, text: &str) -> Vec<i64> {
        ids(&search_memories(db, &MemoryQuery { text, vector: None, category: "", workspace: "", limit: 5, relevance: Relevance::Loose }))
    }

    #[test]
    fn natural_questions_find_inflected_turkish_words() {
        let db = temp_db("ek");
        let disk = add_memory(&db, "Kullanıcının diskleri C ve D, toplam 2 TB", "sistem", "", 0.8).unwrap();
        let game = add_memory(&db, "Yılan oyunu projesi D:\\Oyunlar klasöründe", "proje", "snake", 0.8).unwrap();
        assert_eq!(loose(&db, "disklerimin boyutu nedir"), [disk]);
        assert_eq!(loose(&db, "OYUNUMUN projesi nerede"), [game]);
        assert_eq!(loose(&db, "nake"), [game], "yarım kelime de bulunur");
        assert!(loose(&db, "hava durumu").is_empty());
    }

    #[test]
    fn vectors_of_another_model_are_never_compared() {
        let db = temp_db("model");
        let id = add_memory(&db, "Kahveyi sütsüz içiyor", "tercih", "", 0.8).unwrap();
        set_memory_vector(&db, id, &vector(&[1.0, 0.0])).unwrap();
        let other = QueryVector { model: "baska".into(), values: vec![1.0, 0.0] };
        fn query(vector: &QueryVector) -> MemoryQuery<'_> {
            MemoryQuery { text: "sabah içeceği tercihi", vector: Some(vector), category: "", workspace: "", limit: 5, relevance: Relevance::Strict }
        }
        let own = vector(&[1.0, 0.0]);
        assert_eq!(ids(&search_memories(&db, &query(&own))), [id]);
        assert!(search_memories(&db, &query(&other)).is_empty());
        assert_eq!(memories_without_vector(&db, "baska", 10).len(), 1);
        assert!(memories_without_vector(&db, "test", 10).is_empty());
    }

    #[test]
    fn similarity_matches_plain_cosine_for_any_length() {
        for n in [1, 7, 8, 9, 768, 1027] {
            let a: Vec<f32> = (0..n).map(|i| ((i * 37 % 11) as f32) - 4.5).collect();
            let b: Vec<f32> = (0..n).map(|i| ((i * 17 % 13) as f32) - 5.5).collect();
            let blob: Vec<u8> = unit(&b).unwrap().iter().flat_map(|v| v.to_le_bytes()).collect();
            let dot = |x: &[f32], y: &[f32]| x.iter().zip(y).map(|(p, q)| f64::from(p * q)).sum::<f64>();
            let expected = dot(&a, &b) / (dot(&a, &a) * dot(&b, &b)).sqrt();
            assert!((dot_blob(&unit(&a).unwrap(), &blob).unwrap() - expected).abs() < 1e-5, "{n}");
        }
        assert!(dot_blob(&[1.0, 0.0], &[0; 4]).is_none());
        assert!(unit(&[0.0, 0.0]).is_none());
    }

    #[test]
    fn cleanup_archives_and_everything_can_be_restored() {
        let db = temp_db("arsiv");
        let old = add_memory(&db, "Geçici deneme notu", "temp", "", 0.2).unwrap();
        let used = add_memory(&db, "Eski ama hâlâ kullanılan not", "temp", "", 0.2).unwrap();
        with_db_write(&db, |c| {
            c.execute_batch("UPDATE memory_items SET created_at = '2020-01-01 00:00:00', updated_at = '2020-01-01 00:00:00'")
        })
        .unwrap();
        crate::touch_memory_access(&db, &[used]);
        assert_eq!(prune_old_memories(&db, 30, 0.4, true), Ok(1));
        assert_eq!(prune_old_memories(&db, 30, 0.4, false), Ok(1), "önizleme ile gerçek sonuç aynı");
        assert!(loose(&db, "geçici deneme").is_empty());
        assert_eq!(ids(&crate::list_memories_scoped(&db, "", "", "archived", 10)), [old]);
        assert_eq!(set_memory_archived(&db, old, false), Ok(true));
        assert_eq!(loose(&db, "geçici deneme"), [old]);
    }

    #[test]
    fn forgetting_removes_the_older_versions_too() {
        let db = temp_db("unut");
        let other = add_memory(&db, "Toplantı odası üçüncü katta", "genel", "", 0.8).unwrap();
        let first = add_memory(&db, "Toplantı salı günü", "genel", "", 0.8).unwrap();
        let second = crate::supersede_memory(&db, first, "Toplantı perşembe günü", None, None).unwrap();
        assert_eq!(crate::memories_changed_since(&db, "").retired, 1);
        let removed = crate::delete_memory(&db, second).unwrap();
        assert_eq!(removed.len(), 2);
        assert_eq!(crate::list_memories_scoped(&db, "", "", "superseded", 10).len(), 0);
        assert_eq!(loose(&db, "toplantı"), [other]);
    }

    #[test]
    fn duplicates_merge_but_different_numbers_stay_apart() {
        let db = temp_db("tekrar");
        let short = add_memory(&db, "Ana motor Strata", "sistem", "motor", 0.9).unwrap();
        let long = add_memory(&db, "Kullanıcı yerel modeli Strata motoruyla çalıştırır", "karar", "strata", 0.7).unwrap();
        let a = add_memory(&db, "Sunucu 8765 portunda", "sistem", "", 0.8).unwrap();
        let b = add_memory(&db, "Sunucu 8766 portunda", "sistem", "", 0.8).unwrap();
        for (id, v) in [(short, [1.0, 0.05]), (long, [1.0, 0.0]), (a, [0.0, 1.0]), (b, [0.01, 1.0])] {
            set_memory_vector(&db, id, &vector(&v)).unwrap();
        }
        assert_eq!(consolidate_memories(&db).unwrap()["merged"], 1);
        let kept = ids(&crate::list_memories_scoped(&db, "", "", "active", 10));
        assert!(kept.contains(&long) && kept.contains(&a) && kept.contains(&b) && !kept.contains(&short), "{kept:?}");
        let archived = crate::list_memories_scoped(&db, "", "", "archived", 10);
        assert_eq!(archived[0]["merged_into"].as_i64(), Some(long));
    }

    #[test]
    fn old_database_moves_to_the_new_schema_without_losing_records() {
        let db = temp_db("goc");
        with_db_write(&db, |c| {
            c.execute_batch(
                "CREATE TABLE sessions (session_id TEXT PRIMARY KEY);
                 CREATE TABLE messages (id INTEGER PRIMARY KEY, session_id TEXT REFERENCES sessions(session_id));
                 CREATE TABLE procedures (id INTEGER PRIMARY KEY); INSERT INTO procedures VALUES (1);
                 CREATE TABLE episodes (id INTEGER PRIMARY KEY AUTOINCREMENT, session_id TEXT NOT NULL, title TEXT NOT NULL, summary TEXT NOT NULL,
                    outcomes_json TEXT DEFAULT '[]', event_date TEXT NOT NULL, created_at TEXT NOT NULL,
                    FOREIGN KEY (session_id) REFERENCES sessions(session_id) ON DELETE CASCADE);
                 CREATE TABLE memory_items (id INTEGER PRIMARY KEY AUTOINCREMENT, memory_type TEXT NOT NULL, category TEXT NOT NULL, content TEXT NOT NULL,
                    normalized_content TEXT NOT NULL, keywords TEXT, importance REAL NOT NULL, confidence REAL NOT NULL, status TEXT NOT NULL,
                    valid_from TEXT, created_at TEXT, updated_at TEXT, embedding BLOB);
                 INSERT INTO memory_items (memory_type, category, content, normalized_content, keywords, importance, confidence, status, created_at, embedding)
                    VALUES ('semantic', 'tercih', 'Yanıtlar TÜRKÇE olsun', 'eski', NULL, 0.9, 0.8, 'active', '2026-07-01 10:00:00', x'0000803f'),
                           ('semantic', 'tercih', 'Eski kayıt', '', '', 0.9, 0.8, 'superseded', '2026-07-01 10:00:00', NULL);
                 CREATE TABLE memories (id INTEGER PRIMARY KEY, content TEXT, category TEXT, keywords TEXT, importance REAL, created_at TEXT);
                 INSERT INTO memories VALUES (1, 'Çok eski tablodaki bilgi', 'genel', '', 0.6, '2026-01-01 00:00:00');
                 PRAGMA user_version = 2;",
            )
        })
        .unwrap();
        assert_eq!(loose(&db, "yanıtların türkçe olması").len(), 1, "okuma, göçü kendisi başlatır");
        assert_eq!(loose(&db, "eski tablodaki").len(), 1);
        assert_eq!(crate::list_memories_scoped(&db, "", "", "superseded", 5).len(), 1);
        assert!(record_memory_episode(&db, "sohbet-1", "Başlık", "Özet").is_ok(), "olay yazmak eski tabloya bağlı kalmamalı");
        let conn = crate::open_sqlite_ro(&db).unwrap();
        assert!(!crate::table_exists(&conn, "messages") && !crate::table_exists(&conn, "sessions"));
        assert!(crate::table_exists(&conn, "procedures"), "dolu tablo silinmez");
        add_memory_scoped(&db, "Yeni kayıt", "genel", "", 0.5, "").unwrap();
    }
}

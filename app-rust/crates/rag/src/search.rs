//! Karma arama: sözcük (FTS5/BM25) ve anlam (vektör) sıraları birleştirilir (Reciprocal Rank Fusion).

use crate::{
    embeddings::{embed_from, embed_sources, EmbedRole},
    load_embed_config,
    store::{RagHit, RagStore},
    text,
};
use futures_util::future::join_all;
use minus_memory::{similarity_floor, QueryVector, Relevance};
use rusqlite::{params, Connection, OptionalExtension};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, Mutex, PoisonError},
};

/// Her sıradan birleştirmeye giren aday sayısı.
const CANDIDATES: usize = 80;
/// RRF sabiti (Cormack ve ark., 2009).
const K: f64 = 60.0;
/// En yakın parçadan bu kadar uzak olanlar anlam sırasına girmez.
const SIMILARITY_BAND: f32 = 0.2;
/// Hafızanın eşikleri tek cümlelik kayıtlar için ölçüldü; uzun parçanın benzerliği aynı konuda daha düşük çıkar.
const LONG_TEXT_ALLOWANCE: f32 = 0.08;

/// Bir modelin bütün vektörleri, sekiz bitlik. Her aramada diskten okumak yerine bellekte tutulur.
struct Matrix {
    revision: i64,
    dim: usize,
    ids: Vec<i64>,
    values: Vec<i8>,
    lengths: Vec<f32>,
}

/// Vektörü en büyük bileşeni 127 olacak biçimde sekiz bite indirir; yön korunur, sıralamaya etkisi binde birkaçtır.
fn quantize(vector: impl Iterator<Item = f32> + Clone) -> Option<Vec<i8>> {
    let peak = vector.clone().try_fold(0f32, |peak, v| v.is_finite().then(|| peak.max(v.abs())))?;
    (peak > 0.0).then(|| vector.map(|v| (v / peak * 127.0).round() as i8).collect())
}

/// On altışarlı toplama, derleyicinin bunu vektör komutlarıyla yapmasını sağlar.
fn dot(a: &[i8], b: &[i8]) -> i32 {
    let (a16, a_rest) = a.as_chunks::<16>();
    let (b16, b_rest) = b.as_chunks::<16>();
    let wide: i32 = a16.iter().zip(b16).map(|(x, y)| x.iter().zip(y).map(|(x, y)| i32::from(*x) * i32::from(*y)).sum::<i32>()).sum();
    wide + a_rest.iter().zip(b_rest).map(|(x, y)| i32::from(*x) * i32::from(*y)).sum::<i32>()
}

fn length(row: &[i8]) -> f32 {
    (dot(row, row) as f32).sqrt()
}

impl Matrix {
    fn load(conn: &Connection, model: &str, revision: i64, old: Option<&Self>) -> rusqlite::Result<Self> {
        // Modelin boyutu sonradan değiştiyse geçerli olan en son yazılandır.
        let dim = conn
            .query_row("SELECT length(embedding) / 4 FROM chunks WHERE model = ?1 ORDER BY id DESC LIMIT 1", [model], |r| r.get::<_, i64>(0))
            .optional()?
            .unwrap_or(0) as usize;
        let mut fresh = Self { revision, dim, ids: Vec::new(), values: Vec::new(), lengths: Vec::new() };
        if dim == 0 {
            return Ok(fresh);
        }
        let small = |r: &rusqlite::Row, column| -> rusqlite::Result<Option<Vec<i8>>> {
            let (floats, rest) = r.get_ref(column)?.as_blob()?.as_chunks::<4>();
            Ok(if rest.is_empty() && floats.len() == dim { quantize(floats.iter().map(|b| f32::from_le_bytes(*b))) } else { None })
        };
        let Some(old) = old.filter(|m| m.dim == dim) else {
            // İlk yüklemede tabloyu baştan sona okumak, parçaları tek tek aramaktan hızlıdır.
            let mut read = conn.prepare("SELECT id, embedding FROM chunks NOT INDEXED WHERE model = ?1 ORDER BY id")?;
            let mut rows = read.query([model])?;
            while let Some(row) = rows.next()? {
                if let Some(vector) = small(row, 1)? {
                    fresh.push(row.get(0)?, &vector);
                }
            }
            return Ok(fresh);
        };
        let kept: HashMap<i64, &[i8]> = old.ids.iter().copied().zip(old.values.chunks_exact(dim)).collect();
        let ids: Vec<i64> = conn.prepare_cached("SELECT id FROM chunks WHERE model = ?1 ORDER BY id")?.query_map([model], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        let mut read = conn.prepare_cached("SELECT embedding FROM chunks WHERE id = ?1")?;
        for id in ids {
            match kept.get(&id) {
                Some(row) => fresh.push(id, row),
                None => {
                    if let Some(vector) = read.query_row([id], |r| small(r, 0))? {
                        fresh.push(id, &vector);
                    }
                }
            }
        }
        Ok(fresh)
    }

    fn push(&mut self, id: i64, row: &[i8]) {
        self.ids.push(id);
        self.values.extend_from_slice(row);
        self.lengths.push(length(row));
    }

    /// Sorguya en yakın parçalar, yakından uzağa.
    fn nearest(&self, query: &[f32], least: f32) -> Vec<i64> {
        let Some(query) = quantize(query.iter().copied()).filter(|q| q.len() == self.dim && self.dim > 0) else { return Vec::new() };
        let own = length(&query);
        let rows = self.values.chunks_exact(self.dim).zip(&self.lengths).zip(&self.ids);
        let mut scored: Vec<(f32, i64)> = rows.map(|((row, length), id)| (dot(&query, row) as f32 / (own * length), *id)).collect();
        let closer = |a: &(f32, i64), b: &(f32, i64)| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1));
        if scored.len() > CANDIDATES {
            scored.select_nth_unstable_by(CANDIDATES, closer);
            scored.truncate(CANDIDATES);
        }
        scored.sort_by(closer);
        let floor = scored.first().map_or(0.0, |(best, _)| best - SIMILARITY_BAND).max(least);
        scored.into_iter().take_while(|(s, _)| *s >= floor).map(|(_, id)| id).collect()
    }
}

/// Veritabanı dosyası ve model.
type MatrixKey = (PathBuf, String);

fn matrix(conn: &Connection, db: &Path, model: &str) -> rusqlite::Result<Arc<Matrix>> {
    static LOADED: LazyLock<Mutex<HashMap<MatrixKey, Arc<Matrix>>>> = LazyLock::new(Mutex::default);
    let revision: i64 = conn.query_row("SELECT n FROM revision", [], |r| r.get(0))?;
    let key = (db.to_path_buf(), model.to_string());
    // Kilit yükleme boyunca tutulur; aynı anda gelen iki arama aynı vektörleri iki kez okumaz.
    let mut loaded = LOADED.lock().unwrap_or_else(PoisonError::into_inner);
    let old = loaded.get(&key).cloned();
    if let Some(current) = old.as_ref().filter(|m| m.revision == revision) {
        return Ok(current.clone());
    }
    let fresh = Arc::new(Matrix::load(conn, model, revision, old.as_deref())?);
    // Artık kullanılmayan modelin ve silinen verinin vektörleri bellekte kalmasın.
    loaded.retain(|(path, name), m| path != db || name == model || m.revision == revision);
    loaded.insert(key, fresh.clone());
    Ok(fresh)
}

impl RagStore {
    /// Sorunun vektörleri: belgelerin vektörü hangi modellerdense soru da onlara sorulur.
    pub async fn query_vectors(&self, query: &str) -> Vec<QueryVector> {
        if query.trim().is_empty() || !self.db_path.exists() {
            return Vec::new();
        }
        self.embed_missing_in_background();
        let store = self.clone();
        let stored: HashSet<String> = tokio::task::spawn_blocking(move || {
            store.read(|conn| conn.prepare("SELECT DISTINCT model FROM chunks WHERE model <> ''")?.query_map([], |r| r.get(0))?.collect())
        })
        .await
        .ok()
        .and_then(Result::ok)
        .unwrap_or_default();
        if stored.is_empty() {
            return Vec::new();
        }
        let cfg = load_embed_config(self.data_dir());
        let input = [query.to_string()];
        let sources: Vec<_> = embed_sources(&cfg).into_iter().filter(|s| stored.contains(&s.model(&cfg))).collect();
        // Sorunun vektörü ağdan gelirken belgelerinki belleğe alınır.
        let (store, models) = (self.clone(), sources.iter().map(|s| s.model(&cfg)).collect::<Vec<_>>());
        tokio::task::spawn_blocking(move || store.read(|conn| models.iter().try_for_each(|model| matrix(conn, &store.db_path, model).map(drop))));
        let asked = sources.into_iter().map(|s| embed_from(s, &cfg, EmbedRole::Query, &input));
        let answers = join_all(asked).await;
        answers.into_iter().filter_map(Result::ok).filter_map(|mut e| Some(QueryVector { model: e.model, values: e.vectors.pop()? })).collect()
    }

    /// `query_vectors` ve `search`, eşzamanlı kod için tek çağrıda. `vectors` verilmezse sorunun vektörü burada üretilir.
    pub fn search_hybrid(&self, query: &str, vectors: Option<&[QueryVector]>, limit: usize) -> Vec<RagHit> {
        let asked;
        let vectors = match vectors {
            Some(vectors) => vectors,
            None => {
                asked = crate::embeddings::block_on(|| self.query_vectors(query)).unwrap_or_default();
                &asked
            }
        };
        self.search(query, vectors, limit, Relevance::Loose).unwrap_or_else(|e| {
            eprintln!("[minus-rag] arama başarısız: {e}");
            Vec::new()
        })
    }

    /// Soruyla ilgili parçalar, en ilgilisi başta. `Strict`, istenmeden bağlama eklenecek parçalar içindir ve
    /// sorunun ayırt edici sözcüklerinin çoğunu taşımayanı döndürmez.
    pub fn search(&self, query: &str, vectors: &[QueryVector], limit: usize, relevance: Relevance) -> Result<Vec<RagHit>, String> {
        if limit == 0 || query.trim().is_empty() || !self.db_path.exists() {
            return Ok(Vec::new());
        }
        let words = text::query_words(query);
        self.read(|conn| {
            let by_words = ranked_by_words(conn, &words)?;
            let mut lists: Vec<Vec<i64>> = Vec::new();
            for vector in vectors {
                lists.push(matrix(conn, &self.db_path, &vector.model)?.nearest(&vector.values, similarity_floor(&vector.model, Relevance::Loose) as f32 - LONG_TEXT_ALLOWANCE));
            }
            // Parçanın vektörü tek modeldendir; modellerin sıraları birbirinin yerini tutar, toplanmaz.
            let best = if lists.iter().all(Vec::is_empty) { 1.0 } else { 2.0 } / (K + 1.0);
            let mut scores: HashMap<i64, f64> = HashMap::new();
            for list in std::iter::once(&by_words).chain(&lists) {
                for (rank, id) in list.iter().enumerate() {
                    *scores.entry(*id).or_default() += 1.0 / (K + 1.0 + rank as f64) / best;
                }
            }
            if relevance == Relevance::Strict {
                let near: HashSet<i64> = lists.iter().flat_map(|l| l.iter().take(3)).copied().collect();
                let coverage = coverage(conn, &words, &by_words)?;
                scores.retain(|id, _| coverage.get(id).is_some_and(|share| *share >= if near.contains(id) { 0.35 } else { 0.5 }));
            }
            let mut ranked: Vec<(f64, i64)> = scores.into_iter().map(|(id, score)| (score, id)).collect();
            ranked.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
            pick(conn, &ranked, limit)
        })
    }
}

/// Kullanıcının sözcüğü FTS5 sorgu diline karışmasın diye tırnaklanır; `words` yalnızca harf ve rakam üretir.
fn ranked_by_words(conn: &Connection, words: &[String]) -> rusqlite::Result<Vec<i64>> {
    if words.is_empty() {
        return Ok(Vec::new());
    }
    conn.prepare_cached("SELECT rowid FROM chunk_words WHERE chunk_words MATCH ?1 ORDER BY bm25(chunk_words, 1.0, 0.5, 2.0), rowid LIMIT ?2")?
        .query_map(params![words.iter().map(|w| either_form(w)).collect::<Vec<_>>().join(" OR "), CANDIDATES as i64], |r| r.get(0))?
        .collect()
}

fn either_form(word: &str) -> String {
    format!("(\"{word}\" OR \"{}\")", text::stem(word))
}

/// Adayların, sorunun sözcüklerinden ne kadarını taşıdığı (0–1). Az belgede geçen sözcük daha çok, hiç geçmeyen en çok sayılır:
/// belgelerde karşılığı olmayan bir soru, ortak birkaç sözcük yüzünden ilgili sayılmaz.
fn coverage(conn: &Connection, words: &[String], candidates: &[i64]) -> rusqlite::Result<HashMap<i64, f64>> {
    let total: f64 = conn.query_row("SELECT count(*) FROM chunks", [], |r| r.get(0))?;
    let wanted: HashSet<i64> = candidates.iter().copied().collect();
    let mut found: HashMap<i64, (f64, usize)> = HashMap::new();
    let mut all = 0.0;
    let mut forms = HashSet::new();
    for word in words.iter().filter(|w| forms.insert(text::stem(w).to_string())) {
        let rows: Vec<i64> = conn.prepare_cached("SELECT rowid FROM chunk_words WHERE chunk_words MATCH ?1")?.query_map([either_form(word)], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        let weight = (1.0 + (total - rows.len() as f64 + 0.5) / (rows.len() as f64 + 0.5)).ln();
        all += weight;
        for id in rows.into_iter().filter(|id| wanted.contains(id)) {
            let (sum, count) = found.entry(id).or_default();
            *sum += weight;
            *count += 1;
        }
    }
    // Tek ortak sözcük, soru zaten tek sözcükse yeterlidir.
    let least = forms.len().min(2);
    Ok(found.into_iter().filter(|(_, (_, count))| *count >= least).map(|(id, (sum, _))| (id, sum / all)).collect())
}

/// En iyi parçaları okur: silinmiş dosyayı ve neredeyse aynı parçayı atlar, tek belgenin listeyi doldurmasını önler.
fn pick(conn: &Connection, ranked: &[(f64, i64)], limit: usize) -> rusqlite::Result<Vec<RagHit>> {
    let mut read = conn.prepare_cached("SELECT d.path, c.chunk_index, c.heading, c.content, d.source_kind FROM chunks c JOIN documents d ON d.id = c.doc_id WHERE c.id = ?1")?;
    let mut chosen: Vec<(RagHit, HashSet<String>)> = Vec::new();
    let mut set_aside: Vec<RagHit> = Vec::new();
    let mut per_document: HashMap<String, usize> = HashMap::new();
    let mut on_disk: HashMap<String, bool> = HashMap::new();
    let most = (limit / 2).max(2);
    for (score, id) in ranked {
        if chosen.len() == limit {
            break;
        }
        let hit = read.query_row([id], |r| {
            Ok(RagHit { doc_path: r.get(0)?, chunk_index: r.get(1)?, heading: r.get(2)?, content: r.get(3)?, score: (score * 1000.0).round() / 1000.0, source_kind: r.get(4)? })
        })?;
        if hit.source_kind == "file" && Path::new(&hit.doc_path).is_absolute() && !*on_disk.entry(hit.doc_path.clone()).or_insert_with(|| Path::new(&hit.doc_path).exists()) {
            continue;
        }
        let words: HashSet<String> = text::words(&hit.content).into_iter().collect();
        if chosen.iter().any(|(_, other)| same_text(other, &words)) {
            continue;
        }
        let count = per_document.entry(hit.doc_path.clone()).or_default();
        *count += 1;
        if *count > most { set_aside.push(hit) } else { chosen.push((hit, words)) }
    }
    let mut out: Vec<RagHit> = chosen.into_iter().map(|(hit, _)| hit).collect();
    out.extend(set_aside.into_iter().take(limit - out.len()));
    out.sort_by(|a, b| b.score.total_cmp(&a.score));
    Ok(out)
}

fn same_text(a: &HashSet<String>, b: &HashSet<String>) -> bool {
    let shared = a.intersection(b).count();
    let total = a.len() + b.len() - shared;
    total > 0 && shared as f64 / total as f64 > 0.85
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eight_bit_vectors_rank_like_the_originals() {
        let mut seed = 1u64;
        let mut next = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((seed >> 33) as f32 / (1u64 << 31) as f32) * 2.0 - 1.0
        };
        let query: Vec<f32> = (0..768).map(|_| next()).collect();
        let rows: Vec<Vec<f32>> = (0..400).map(|i| query.iter().map(|q| q * (i as f32 / 400.0) + next()).collect()).collect();
        let cosine = |a: &[f32], b: &[f32]| {
            let dot = |x: &[f32], y: &[f32]| x.iter().zip(y).map(|(p, q)| f64::from(p * q)).sum::<f64>();
            dot(a, b) / (dot(a, a) * dot(b, b)).sqrt()
        };
        let mut exact: Vec<usize> = (0..rows.len()).collect();
        exact.sort_by(|a, b| cosine(&query, &rows[*b]).total_cmp(&cosine(&query, &rows[*a])));
        let quantized: Vec<Vec<i8>> = rows.iter().map(|r| quantize(r.iter().copied()).unwrap()).collect();
        let matrix = Matrix { revision: 1, dim: 768, ids: (0..400).collect(), lengths: quantized.iter().map(|r| length(r)).collect(), values: quantized.concat() };
        let found = matrix.nearest(&query, 0.0);
        let top: HashSet<i64> = exact[..10].iter().map(|i| *i as i64).collect();
        assert!(found[..10].iter().filter(|id| top.contains(id)).count() >= 9);
        let small = quantize(query.iter().copied()).unwrap();
        let near = f64::from(dot(&small, &quantized[399]) as f32 / (length(&small) * length(&quantized[399])));
        assert!((near - cosine(&query, &rows[399])).abs() < 0.01, "{near}");
        assert!(quantize([f32::NAN, 1.0].into_iter()).is_none() && quantize([0.0, 0.0].into_iter()).is_none());
        assert!(matrix.nearest(&[1.0, 2.0], 0.0).is_empty(), "başka boyuttaki soru karşılaştırılmaz");
    }
}

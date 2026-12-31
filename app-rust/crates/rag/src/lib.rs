//! Hibrit Vektör + FTS5 BM25 (RRF füzyonu) RAG motoru (`minus-rag`):
//! - `rag.db` şeması (`documents`, `chunks`, `chunks_fts`, `sync_roots`)
//! - Kod/Markdown/metin duyarlı chunking (fonksiyon/başlık sınırlarına saygılı)
//! - `/v1/embeddings` istemcisi + çevrimdışı deterministik özellik vektörü yedeği
//! - Reciprocal Rank Fusion (RRF): vektör kosinüs + SQLite FTS5 BM25 hibrit sıralama
//! - Artımlı klasör senkronizasyonu (`folder_sync`) ve sohbet arşivi indeksleme (`conversation_archive`)

pub mod embed_server;
pub mod extractors;
pub mod ocr;
pub use embed_server::{
    cloudflare_embed_url, discover_cloudflare_accounts, CloudflareAccount, discover_gemini_keys, embed_base_url,
    find_local_embedding_gguf, is_valid_cf_account_id, load_embed_config, save_embed_config,
    start_embedding_server, EmbedConfig, DEFAULT_CLOUDFLARE_EMBED_MODEL, DEFAULT_EMBED_PORT,
    DEFAULT_GEMINI_EMBED_MODEL, GEMINI_EMBED_URL,
};
pub use extractors::{
    extract_docx_text, extract_pdf_text_basic, index_conversation_archive,
    index_conversation_archive_async,
};
pub use ocr::extract_image_ocr_windows;

use minus_core::now_ms;
use minus_memory::{open_sqlite_ro, with_db_write};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RagHit {
    pub doc_path: String,
    pub chunk_index: i64,
    pub content: String,
    pub score: f64,
    pub source_kind: String,
}
#[derive(Clone, Debug)]
pub struct RagStore {
    db_path: PathBuf,
}
impl RagStore {
    pub fn new(data_dir: &Path) -> Self {
        let db_path = data_dir.join("veri").join("rag.db");
        if !db_path.exists() {
            let _ = Self::ensure_schema(&db_path);
        } else {
            Self::ensure_schema_once(&db_path);
        }
        Self { db_path }
    }
    pub fn db_path(&self) -> &Path {
        &self.db_path
    }
    fn ensure_schema_once(path: &Path) {
        use std::sync::{Mutex, OnceLock};
        static INIT_DBS: OnceLock<Mutex<HashMap<PathBuf, (u64, u128)>>> = OnceLock::new();
        let map = INIT_DBS.get_or_init(|| Mutex::new(HashMap::new()));
        let key = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let sig = fs::metadata(&key).ok().and_then(|m| {
            let len = m.len();
            if len == 0 {
                return None;
            }
            let mtime = m
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            Some((len, mtime))
        });
        if let Some(cur_sig) = sig
            && map.lock().unwrap_or_else(|e| e.into_inner()).get(&key) == Some(&cur_sig)
        {
            return;
        }
        if Self::ensure_schema(path).is_ok()
            && let Ok(m) = fs::metadata(&key)
        {
            let mtime = m
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            map.lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(key, (m.len(), mtime));
        }
    }
    fn ensure_schema_on(conn: &rusqlite::Connection) -> Result<(), rusqlite::Error> {
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS documents (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                path TEXT NOT NULL UNIQUE,
                source_kind TEXT NOT NULL DEFAULT 'file',
                content_hash TEXT NOT NULL,
                mtime_ms INTEGER NOT NULL DEFAULT 0,
                updated_at_ms INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS chunks (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                doc_id INTEGER NOT NULL REFERENCES documents(id) ON DELETE CASCADE,
                chunk_index INTEGER NOT NULL,
                content TEXT NOT NULL,
                embedding BLOB NOT NULL
            );
            CREATE VIRTUAL TABLE IF NOT EXISTS chunks_fts USING fts5(
                content,
                content='chunks',
                content_rowid='id'
            );
            CREATE TABLE IF NOT EXISTS sync_roots (
                path TEXT PRIMARY KEY,
                enabled INTEGER NOT NULL DEFAULT 1,
                last_sync_ms INTEGER NOT NULL DEFAULT 0
            );
            CREATE TABLE IF NOT EXISTS doc_embed_sig (
                doc_path TEXT PRIMARY KEY,
                content_hash TEXT NOT NULL,
                embed_sig TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_chunks_doc ON chunks(doc_id);",
        )
    }
    fn ensure_schema(path: &Path) -> Result<(), String> {
        with_db_write(path, |conn| Self::ensure_schema_on(conn))
    }
    /// Belgenin içerik hash'i değişmeden `rag.db`'de kayıtlı olup olmadığını kontrol eder.
    /// (Bulut embedding API kotasını değişmeyen dosyalarda harcamamak için.)
    pub fn has_unchanged_document(&self, doc_path: &str, text: &str) -> bool {
        if !self.db_path.exists() {
            return false;
        }
        let Ok(conn) = open_sqlite_ro(&self.db_path) else {
            return false;
        };
        let hash = sha256_hex(text.as_bytes());
        conn.query_row(
            "SELECT 1 FROM documents d
             WHERE d.path = ?1 AND d.content_hash = ?2
               AND EXISTS (SELECT 1 FROM chunks c WHERE c.doc_id = d.id)
             LIMIT 1",
            params![doc_path, hash],
            |_| Ok(true),
        )
        .unwrap_or(false)
    }
    /// Ağ çağrısı yapmadan milisaniye altında FTS5 BM25 eşleşmeleri döndürür (otomatik bağlam enjeksiyonu için).
    pub fn search_fast_fts(&self, query: &str, limit: usize) -> Vec<RagHit> {
        if !self.db_path.exists() || query.trim().is_empty() || limit == 0 {
            return Vec::new();
        }
        let fts_query = sanitize_fts_query(query);
        if fts_query.is_empty() {
            return Vec::new();
        }
        let Ok(conn) = open_sqlite_ro(&self.db_path) else {
            return Vec::new();
        };
        let fetch_limit = (limit.saturating_mul(3)).max(limit) as i64;
        let Ok(mut stmt) = conn.prepare(
            "SELECT d.path, c.chunk_index, c.content, -bm25(chunks_fts) AS score, d.source_kind
             FROM chunks_fts
             JOIN chunks c ON c.id = chunks_fts.rowid
             JOIN documents d ON d.id = c.doc_id
             WHERE chunks_fts MATCH ?1
             ORDER BY bm25(chunks_fts)
             LIMIT ?2",
        ) else {
            return Vec::new();
        };
        let Ok(rows) = stmt.query_map(params![fts_query, fetch_limit], |r| {
            Ok(RagHit {
                doc_path: r.get(0)?,
                chunk_index: r.get(1)?,
                content: r.get(2)?,
                score: r.get(3)?,
                source_kind: r.get(4)?,
            })
        }) else {
            return Vec::new();
        };
        rows.flatten()
            .filter(|h| {
                if h.source_kind == "file" {
                    let p = Path::new(&h.doc_path);
                    if p.is_absolute() && !cached_file_exists(&h.doc_path) {
                        return false;
                    }
                }
                true
            })
            .take(limit)
            .collect()
    }

    /// Diskten silinmiş veya taşınmış mutlak dosya yollarına ait ölü RAG belgelerini ve sync_roots kayıtlarını temizler.
    pub fn prune_missing_files(&self) -> usize {
        if !self.db_path.exists() {
            return 0;
        }
        with_db_write(&self.db_path, |conn| {
            let mut dead_docs: Vec<(i64, String)> = Vec::new();
            if let Ok(mut st) = conn.prepare("SELECT id, path FROM documents WHERE source_kind = 'file'")
                && let Ok(rows) = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))) {
                    for (id, path) in rows.flatten() {
                        let p = Path::new(&path);
                        if p.is_absolute() && !p.exists() {
                            dead_docs.push((id, path));
                        }
                    }
                }
            let tx = conn.transaction()?;
            for (id, path) in &dead_docs {
                tx.execute(
                    "INSERT INTO chunks_fts(chunks_fts, rowid, content) SELECT 'delete', id, content FROM chunks WHERE doc_id = ?1",
                    params![id],
                )?;
                tx.execute("DELETE FROM chunks WHERE doc_id = ?1", params![id])?;
                tx.execute("DELETE FROM documents WHERE id = ?1", params![id])?;
                tx.execute("DELETE FROM doc_embed_sig WHERE doc_path = ?1", params![path])?;
            }
            let mut dead_roots: Vec<String> = Vec::new();
            if let Ok(mut st) = tx.prepare("SELECT path FROM sync_roots")
                && let Ok(rows) = st.query_map([], |r| r.get::<_, String>(0)) {
                    for rp in rows.flatten() {
                        let p = Path::new(&rp);
                        if p.is_absolute() && !p.exists() {
                            dead_roots.push(rp);
                        }
                    }
                }
            for rp in dead_roots {
                tx.execute("DELETE FROM sync_roots WHERE path = ?1", params![rp])?;
            }
            tx.commit()?;
            invalidate_file_exists_cache();
            Ok(dead_docs.len())
        })
        .unwrap_or(0)
    }
    /// Belge değişmemişse ve aynı `embed_sig` ile indekslenmişse kayıtlı vektör bayt uzunluğunu döndürür.
    pub fn unchanged_doc_matches_sig(&self, doc_path: &str, text: &str, embed_sig: &str) -> bool {
        if !self.db_path.exists() {
            return false;
        }
        let Ok(conn) = open_sqlite_ro(&self.db_path) else {
            return false;
        };
        let hash = sha256_hex(text.as_bytes());
        conn.query_row(
            "SELECT 1
             FROM documents d
             JOIN doc_embed_sig s ON s.doc_path = d.path
             WHERE d.path = ?1 AND d.content_hash = ?2
               AND s.content_hash = ?2 AND s.embed_sig = ?3
               AND EXISTS (SELECT 1 FROM chunks c WHERE c.doc_id = d.id)
             LIMIT 1",
            params![doc_path, hash, embed_sig],
            |_| Ok(true),
        )
        .unwrap_or(false)
    }
    pub(crate) fn embed_sig_for_config(cfg: &EmbedConfig) -> String {
        match cfg.provider.as_str() {
            "disabled" => "disabled".to_string(),
            "local" => "local".to_string(),
            "gemini" => format!("gemini:{}", cfg.model.trim()),
            "cloudflare" => format!("cloudflare:{}", cfg.cf_model.trim()),
            "cloud" => format!(
                "cloud:{}:{}",
                cfg.api_url.trim().trim_end_matches('/'),
                cfg.model.trim()
            ),
            _ => format!("auto:{}:{}", cfg.model.trim(), cfg.cf_model.trim()),
        }
    }
    /// Belgeyi chunk'lara böler, vektörlerini üretir ve `rag.db` içine artımlı kaydeder.
    pub fn ingest_text(
        &self,
        doc_path: &str,
        source_kind: &str,
        text: &str,
        mtime_ms: i64,
        embeddings: Option<&[Vec<f32>]>,
    ) -> Result<usize, String> {
        self.ingest_text_with_sig(doc_path, source_kind, text, mtime_ms, embeddings, None)
    }

    /// Belgeyi, chunk'larını, FTS5 indeksini ve isteğe bağlı `doc_embed_sig` imzasını
    /// tek atomik SQLite transaction içinde kaydeder (ekstra şema yazma kilidi almaz).
    pub(crate) fn ingest_text_with_sig(
        &self,
        doc_path: &str,
        source_kind: &str,
        text: &str,
        mtime_ms: i64,
        embeddings: Option<&[Vec<f32>]>,
        embed_sig: Option<&str>,
    ) -> Result<usize, String> {
        let hash = sha256_hex(text.as_bytes());
        let chunks = chunk_text_smart(text, 900, 120);
        if chunks.is_empty() {
            return Ok(0);
        }
        let vecs: Vec<Vec<f32>> = match embeddings {
            Some(v) if v.len() == chunks.len() => v.to_vec(),
            Some(v) => {
                return Err(format!(
                    "Embedding sayısı chunk sayısıyla uyuşmuyor: beklenen {}, gelen {}",
                    chunks.len(),
                    v.len()
                ));
            }
            None => chunks.iter().map(|c| local_hash_embed(c, 128)).collect(),
        };
        with_db_write(&self.db_path, |conn| {
            Self::ensure_schema_on(conn)?;
            // Aynı SHA-256 hash, aynı chunk sayısı ve tüm chunk'larda tutarlı vektör boyutu zaten yüklüyse atla
            let expected_blob_len = vecs.first().map(|v| v.len() * 4).unwrap_or(0) as i64;
            let expected_chunks = chunks.len() as i64;
            if let Ok((existing_hash, chunk_cnt, min_blob_len, max_blob_len)) = conn.query_row(
                "SELECT d.content_hash,
                        COALESCE((SELECT COUNT(*) FROM chunks c WHERE c.doc_id = d.id), 0),
                        COALESCE((SELECT MIN(LENGTH(c.embedding)) FROM chunks c WHERE c.doc_id = d.id), 0),
                        COALESCE((SELECT MAX(LENGTH(c.embedding)) FROM chunks c WHERE c.doc_id = d.id), 0)
                 FROM documents d WHERE d.path = ?1",
                params![doc_path],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, i64>(1)?,
                        r.get::<_, i64>(2)?,
                        r.get::<_, i64>(3)?,
                    ))
                },
            )
                && existing_hash == hash
                && chunk_cnt == expected_chunks
                && min_blob_len == expected_blob_len
                && max_blob_len == expected_blob_len
            {
                    if let Some(sig) = embed_sig {
                        conn.execute(
                            "INSERT INTO doc_embed_sig (doc_path, content_hash, embed_sig)
                             VALUES (?1, ?2, ?3)
                             ON CONFLICT(doc_path) DO UPDATE SET
                               content_hash = excluded.content_hash,
                               embed_sig = excluded.embed_sig",
                            params![doc_path, hash, sig],
                        )?;
                    }
                    return Ok(0);
                }
            let tx = conn.transaction()?;
            tx.execute(
                "INSERT INTO documents (path, source_kind, content_hash, mtime_ms, updated_at_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(path) DO UPDATE SET
                   source_kind = excluded.source_kind,
                   content_hash = excluded.content_hash,
                   mtime_ms = excluded.mtime_ms,
                   updated_at_ms = excluded.updated_at_ms",
                params![doc_path, source_kind, hash, mtime_ms, now_ms()],
            )?;
            let doc_id: i64 = tx.query_row(
                "SELECT id FROM documents WHERE path = ?1",
                params![doc_path],
                |r| r.get(0),
            )?;

            // Eski FTS (external-content FTS5 silme komutu) + chunk kayıtlarını temizle
            tx.execute(
                "INSERT INTO chunks_fts(chunks_fts, rowid, content) SELECT 'delete', id, content FROM chunks WHERE doc_id = ?1",
                params![doc_id],
            )?;
            tx.execute("DELETE FROM chunks WHERE doc_id = ?1", params![doc_id])?;

            for (idx, (chunk, emb)) in chunks.iter().zip(vecs.iter()).enumerate() {
                let blob = encode_f32_le(emb);
                tx.execute(
                    "INSERT INTO chunks (doc_id, chunk_index, content, embedding) VALUES (?1, ?2, ?3, ?4)",
                    params![doc_id, idx as i64, chunk, blob],
                )?;
                let rowid = tx.last_insert_rowid();
                tx.execute(
                    "INSERT INTO chunks_fts (rowid, content) VALUES (?1, ?2)",
                    params![rowid, chunk],
                )?;
            }
            if let Some(sig) = embed_sig {
                tx.execute(
                    "INSERT INTO doc_embed_sig (doc_path, content_hash, embed_sig)
                     VALUES (?1, ?2, ?3)
                     ON CONFLICT(doc_path) DO UPDATE SET
                       content_hash = excluded.content_hash,
                       embed_sig = excluded.embed_sig",
                    params![doc_path, hash, sig],
                )?;
            }
            tx.commit()?;
            Ok(chunks.len())
        })
    }

    /// Hibrit arama: Vektör kosinüs benzerliği + SQLite FTS5 BM25 -> Reciprocal Rank Fusion (RRF).
    pub fn search_hybrid(
        &self,
        query: &str,
        query_embedding: Option<&[f32]>,
        limit: usize,
    ) -> Vec<RagHit> {
        if limit == 0 || !self.db_path.exists() || query.trim().is_empty() {
            return Vec::new();
        }
        let Ok(conn) = open_sqlite_ro(&self.db_path) else {
            return Vec::new();
        };

        let q_vec = query_embedding
            .map(|v| v.to_vec())
            .unwrap_or_else(|| local_hash_embed(query, 128));

        // 1) FTS5 BM25 sıralaması
        let mut fts_ranks: HashMap<i64, usize> = HashMap::new();
        let fts_query = sanitize_fts_query(query);
        if !fts_query.is_empty()
            && let Ok(mut stmt) = conn.prepare(
                "SELECT rowid FROM chunks_fts WHERE chunks_fts MATCH ?1 ORDER BY bm25(chunks_fts) LIMIT 40",
            )
                && let Ok(rows) = stmt.query_map(params![fts_query], |r| r.get::<_, i64>(0)) {
                    for (rank, id) in rows.flatten().enumerate() {
                        fts_ranks.insert(id, rank + 1);
                    }
                }

        // 2) Vektör kosinüs sıralaması (NaN/Inf korumalı, total_cmp deterministik sıralama)
        let q_valid = !q_vec.is_empty() && q_vec.iter().all(|x| x.is_finite());
        let q_norm = if q_valid {
            let n = q_vec.iter().map(|x| (*x as f64) * (*x as f64)).sum::<f64>().sqrt();
            if n.is_finite() { n } else { 0.0 }
        } else {
            0.0
        };
        let mut vec_scores: Vec<(i64, f64)> = Vec::new();
        let mut dim_mismatches: usize = 0;
        if let Ok(mut stmt) = conn.prepare("SELECT id, embedding FROM chunks")
            && let Ok(rows) = stmt.query_map([], |r| {
                let id: i64 = r.get(0)?;
                let blob_ref = r.get_ref(1)?;
                let (sim, mismatched) = match blob_ref.as_bytes_or_null() {
                    Ok(Some(bytes)) if q_norm > 0.0 && bytes.len() == q_vec.len() * 4 => {
                        let mut dot = 0.0f64;
                        let mut nb = 0.0f64;
                        let mut valid_chunk = true;
                        let (chunks4, _) = bytes.as_chunks::<4>();
                        for (qa, chunk4) in q_vec.iter().zip(chunks4) {
                            let b = f32::from_le_bytes(*chunk4) as f64;
                            if !b.is_finite() {
                                valid_chunk = false;
                                break;
                            }
                            dot += (*qa as f64) * b;
                            nb += b * b;
                        }
                        let s = if valid_chunk && nb > 0.0 && nb.is_finite() {
                            let v = dot / (q_norm * nb.sqrt());
                            if v.is_finite() { v } else { 0.0 }
                        } else {
                            0.0
                        };
                        (s, false)
                    }
                    Ok(Some(bytes)) if q_norm > 0.0 && !bytes.is_empty() => (0.0, true),
                    _ => (0.0, false),
                };
                Ok((id, sim, mismatched))
            }) {
                for (id, sim, mismatched) in rows.flatten() {
                    if mismatched {
                        dim_mismatches += 1;
                    }
                    vec_scores.push((id, sim));
                }
            }
        if dim_mismatches > 0 {
            eprintln!(
                "[minus-rag] Uyarı: {dim_mismatches} blok gömme boyutu sorgu vektörüyle ({} dim) uyuşmadı; bu bloklar yalnız FTS ile değerlendirildi.",
                q_vec.len()
            );
        }
        vec_scores.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

        // 3) RRF füzyonu (k = 60): hem top-60 vektör adayları hem de TÜM FTS5 eşleşmeleri dahil edilir
        const RRF_K: f64 = 60.0;
        let mut seen: HashSet<i64> = HashSet::new();
        let mut candidates: Vec<(i64, f64)> = Vec::new();
        for (v_rank, (id, sim)) in vec_scores.iter().enumerate() {
            let in_top_vec = v_rank < 60 && *sim > 0.0;
            let fts_rank = fts_ranks.get(id).copied();
            if !in_top_vec && fts_rank.is_none() {
                continue;
            }
            if !seen.insert(*id) {
                continue;
            }
            let vec_rrf = if in_top_vec {
                1.0 / (RRF_K + (v_rank + 1) as f64)
            } else {
                0.0
            };
            let fts_rrf = fts_rank
                .map(|r| 1.0 / (RRF_K + r as f64))
                .unwrap_or(0.0);
            let score = vec_rrf + fts_rrf + (sim.max(0.0) * 0.05);
            candidates.push((*id, score));
        }
        candidates.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

        // 4) Silinmiş mutlak dosyaları eledikten sonra MMR çeşitlilik havuzunu topla
        let pool_cap = limit.saturating_mul(4).clamp(16, 48);
        let mut pool: Vec<RagHit> = Vec::with_capacity(pool_cap.min(candidates.len()));
        if let Ok(mut stmt) = conn.prepare(
            "SELECT d.path, c.chunk_index, c.content, d.source_kind
             FROM chunks c JOIN documents d ON d.id = c.doc_id
             WHERE c.id = ?1 LIMIT 1",
        ) {
            for (id, score) in candidates {
                if let Ok(hit) = stmt.query_row(params![id], |r| {
                    Ok(RagHit {
                        doc_path: r.get(0)?,
                        chunk_index: r.get(1)?,
                        content: r.get(2)?,
                        score,
                        source_kind: r.get(3)?,
                    })
                }) {
                    if hit.source_kind == "file" {
                        let p = Path::new(&hit.doc_path);
                        if p.is_absolute() && !p.exists() {
                            continue;
                        }
                    }
                    pool.push(hit);
                    if pool.len() >= pool_cap {
                        break;
                    }
                }
            }
        }
        rerank_hits_mmr(pool, query, limit)
    }

    /// Seçili klasördeki metin/kod/Markdown dosyalarını artımlı olarak tarayıp indeksler (`folder_sync`).
    pub fn sync_folder(&self, root: &Path) -> Result<Value, String> {
        const MAX_SYNC_FILES: usize = 10_000;
        const MAX_SYNC_BYTES: u64 = 256 * 1024 * 1024;
        let canon_root = canonicalize_and_validate_sync_root(root)?;
        let mut files_scanned = 0usize;
        let mut bytes_scanned = 0u64;
        let mut chunks_added = 0usize;
        let mut budget_reached = false;
        let ignored_dirs: HashSet<&str> = [
            ".git",
            "target",
            "node_modules",
            ".venv",
            "__pycache__",
            "dist",
            "build",
            "_arsiv",
        ]
        .into_iter()
        .collect();

        let mut stack = vec![canon_root.clone()];
        while let Some(dir) = stack.pop() {
            if budget_reached {
                break;
            }
            let Ok(entries) = fs::read_dir(&dir) else { continue };
            for entry in entries.flatten() {
                if files_scanned >= MAX_SYNC_FILES || bytes_scanned >= MAX_SYNC_BYTES {
                    budget_reached = true;
                    break;
                }
                let Ok(ft) = entry.file_type() else { continue };
                if ft.is_symlink() {
                    continue;
                }
                let p = entry.path();
                let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
                if ft.is_dir() {
                    if !ignored_dirs.contains(name) && !name.starts_with('.') {
                        stack.push(p);
                    }
                    continue;
                }
                if is_sensitive_filename(name) || !is_indexable_text_file(&p) {
                    continue;
                }
                let Ok(meta) = entry.metadata() else { continue };
                if meta.len() == 0 || meta.len() > 2 * 1024 * 1024 {
                    continue;
                }
                let Ok(text) = fs::read_to_string(&p) else { continue };
                let mtime_ms = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_millis() as i64)
                    .unwrap_or(0);
                files_scanned += 1;
                bytes_scanned += meta.len();
                let added = self.ingest_text(&p.to_string_lossy(), "file", &text, mtime_ms, None)?;
                chunks_added += added;
                if files_scanned.is_multiple_of(100) {
                    record_sync_root_checkpoint(&self.db_path, &canon_root);
                }
            }
        }

        record_sync_root_checkpoint(&self.db_path, &canon_root);
        let pruned = self.prune_missing_files();

        Ok(json!({
            "ok": true,
            "root": canon_root.to_string_lossy(),
            "files_scanned": files_scanned,
            "chunks_added": chunks_added,
            "pruned_missing": pruned,
            "scan_budget_reached": budget_reached
        }))
    }

    /// Klasördeki dosyaları yapılandırılmış embedding kaynağıyla (Bulut API / yerel BGE / FTS5) indeksler.
    pub async fn sync_folder_async(&self, root: &Path) -> Result<Value, String> {
        const MAX_SYNC_FILES: usize = 10_000;
        const MAX_SYNC_BYTES: u64 = 256 * 1024 * 1024;
        let canon_root = canonicalize_and_validate_sync_root(root)?;
        let data_dir = self
            .db_path
            .parent()
            .and_then(|p| p.parent())
            .unwrap_or_else(|| Path::new("."))
            .to_path_buf();
        let cfg = load_embed_config(&data_dir);
        let embed_sig = Self::embed_sig_for_config(&cfg);

        // Blocking FS taramasını spawn_blocking içinde çalıştır
        let root_for_walk = canon_root.clone();
        let walked = tokio::task::spawn_blocking(move || {
            let ignored_dirs: HashSet<&str> = [
                ".git", "target", "node_modules", ".venv", "__pycache__", "dist", "build", "_arsiv",
            ]
            .into_iter()
            .collect();
            let mut items: Vec<(String, String, i64, u64)> = Vec::new();
            let mut total_bytes = 0u64;
            let mut budget_reached = false;
            let mut stack = vec![root_for_walk];
            while let Some(dir) = stack.pop() {
                if budget_reached {
                    break;
                }
                let Ok(entries) = fs::read_dir(&dir) else { continue };
                for entry in entries.flatten() {
                    if items.len() >= MAX_SYNC_FILES || total_bytes >= MAX_SYNC_BYTES {
                        budget_reached = true;
                        break;
                    }
                    let Ok(ft) = entry.file_type() else { continue };
                    if ft.is_symlink() {
                        continue;
                    }
                    let p = entry.path();
                    let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
                    if ft.is_dir() {
                        if !ignored_dirs.contains(name) && !name.starts_with('.') {
                            stack.push(p);
                        }
                        continue;
                    }
                    if is_sensitive_filename(name) || !is_indexable_text_file(&p) {
                        continue;
                    }
                    let Ok(meta) = entry.metadata() else { continue };
                    if meta.len() == 0 || meta.len() > 2 * 1024 * 1024 {
                        continue;
                    }
                    let Ok(text) = fs::read_to_string(&p) else { continue };
                    let mtime_ms = meta
                        .modified()
                        .ok()
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|d| d.as_millis() as i64)
                        .unwrap_or(0);
                    total_bytes += meta.len();
                    items.push((p.to_string_lossy().to_string(), text, mtime_ms, meta.len()));
                }
            }
            (items, budget_reached)
        })
        .await
        .map_err(|e| format!("Klasör tarama görevi başarısız: {e}"))?;

        let (items, budget_reached) = walked;
        let files_scanned = items.len();
        let mut chunks_added = 0usize;
        let mut last_mode: &str = "fts5_hash";

        for (idx, (doc_path_str, text, mtime_ms, _len)) in items.into_iter().enumerate() {
            let db_path_check = self.db_path.clone();
            let p_check = doc_path_str.clone();
            let t_check = text.clone();
            let sig_check = embed_sig.clone();
            let unchanged = tokio::task::spawn_blocking(move || {
                RagStore { db_path: db_path_check }.unchanged_doc_matches_sig(&p_check, &t_check, &sig_check)
            })
            .await
            .unwrap_or(false);
            if unchanged {
                continue;
            }
            let chunks = chunk_text_smart(&text, 900, 120);
            let embedded = embed_texts(&data_dir, EmbedRole::Document, &chunks).await;
            let mode = embedded.as_ref().map_or("fts5_hash", |e| e.source.label());
            let vecs = embedded.map(|e| e.vectors);
            last_mode = mode;

            let db_path_ing = self.db_path.clone();
            let p_ing = doc_path_str.clone();
            let t_ing = text.clone();
            let sig_ing = embed_sig.clone();
            let mark_sig = vecs.is_some() || cfg.provider == "disabled";
            let added = tokio::task::spawn_blocking(move || -> Result<usize, String> {
                let store = RagStore { db_path: db_path_ing };
                store.ingest_text_with_sig(
                    &p_ing,
                    "file",
                    &t_ing,
                    mtime_ms,
                    vecs.as_deref(),
                    if mark_sig { Some(sig_ing.as_str()) } else { None },
                )
            })
            .await
            .map_err(|e| format!("İndeksleme görevi başarısız: {e}"))??;
            chunks_added += added;

            if (idx + 1).is_multiple_of(100) {
                let db_cp = self.db_path.clone();
                let root_cp = canon_root.clone();
                let _ = tokio::task::spawn_blocking(move || {
                    record_sync_root_checkpoint(&db_cp, &root_cp);
                })
                .await;
            }
        }

        let db_fin = self.db_path.clone();
        let root_fin = canon_root.clone();
        let pruned = tokio::task::spawn_blocking(move || {
            record_sync_root_checkpoint(&db_fin, &root_fin);
            RagStore { db_path: db_fin }.prune_missing_files()
        })
        .await
        .unwrap_or(0);

        Ok(json!({
            "ok": true,
            "root": canon_root.to_string_lossy(),
            "files_scanned": files_scanned,
            "chunks_added": chunks_added,
            "pruned_missing": pruned,
            "embedding_mode": last_mode,
            "scan_budget_reached": budget_reached
        }))
    }

    pub fn stats(&self) -> Value {
        if !self.db_path.exists() {
            return json!({ "documents": 0, "chunks": 0, "sync_roots": 0 });
        }
        let Ok(conn) = open_sqlite_ro(&self.db_path) else {
            return json!({ "documents": 0, "chunks": 0, "sync_roots": 0 });
        };
        let docs: i64 = conn
            .query_row("SELECT COUNT(*) FROM documents", [], |r| r.get(0))
            .unwrap_or(0);
        let chunks: i64 = conn
            .query_row("SELECT COUNT(*) FROM chunks", [], |r| r.get(0))
            .unwrap_or(0);
        let roots: i64 = conn
            .query_row("SELECT COUNT(*) FROM sync_roots", [], |r| r.get(0))
            .unwrap_or(0);
        json!({ "documents": docs, "chunks": chunks, "sync_roots": roots })
    }
}

pub fn canonicalize_and_validate_sync_root(root: &Path) -> Result<PathBuf, String> {
    if !root.is_dir() {
        return Err(format!("Klasör bulunamadı: {}", root.display()));
    }
    let canon = fs::canonicalize(root).map_err(|e| format!("Klasör çözümlenemedi: {e}"))?;
    if !canon.is_dir() {
        return Err(format!("Geçerli bir klasör değil: {}", canon.display()));
    }
    let raw = canon.to_string_lossy();
    let trimmed = raw.strip_prefix(r"\\?\").unwrap_or(&raw);
    let low = trimmed.replace('\\', "/").to_ascii_lowercase();
    let stripped = low.trim_end_matches('/');
    // Sürücü kökü (C:), POSIX kökü (""), sistem dizinleri ve kimlik dizinleri yasak
    let is_drive_root = stripped.len() == 2 && stripped.as_bytes()[1] == b':';
    let is_sensitive_sys = stripped.is_empty()
        || is_drive_root
        || matches!(
            stripped,
            "/etc"
                | "/usr"
                | "/bin"
                | "/sbin"
                | "/var"
                | "/proc"
                | "/sys"
                | "/dev"
                | "/system"
                | "/library"
                | "c:/windows"
                | "c:/program files"
                | "c:/program files (x86)"
                | "c:/programdata"
        )
        || stripped.starts_with("c:/windows/")
        || stripped.ends_with("/.ssh")
        || stripped.ends_with("/.gnupg")
        || stripped.ends_with("/.aws");
    if is_sensitive_sys {
        return Err(format!("Hassas sistem/kimlik klasörü indekslenemez: {}", canon.display()));
    }
    Ok(canon)
}

fn record_sync_root_checkpoint(db_path: &Path, canon_root: &Path) {
    let _ = with_db_write(db_path, |conn| {
        conn.execute(
            "INSERT INTO sync_roots (path, enabled, last_sync_ms) VALUES (?1, 1, ?2)
             ON CONFLICT(path) DO UPDATE SET last_sync_ms = excluded.last_sync_ms",
            params![canon_root.to_string_lossy().to_string(), now_ms()],
        )?;
        Ok(())
    });
}

pub fn is_sensitive_filename(name: &str) -> bool {
    let low = name.to_ascii_lowercase();
    matches!(
        low.as_str(),
        "auth.json"
            | "cloud-providers.json"
            | "embed-config.json"
            | ".env"
            | ".npmrc"
            | ".pypirc"
            | ".netrc"
            | "secrets.json"
            | "credentials.json"
    ) || low.starts_with(".env.")
        || low.starts_with("id_rsa")
        || low.starts_with("id_ed25519")
        || low.starts_with("id_ecdsa")
        || low.starts_with("id_dsa")
        || low.ends_with(".pem")
        || low.ends_with(".key")
        || low.ends_with(".pfx")
        || low.ends_with(".p12")
        || low.ends_with(".jks")
        || low.ends_with(".kdbx")
}

mod cloud;
pub mod embeddings;
pub use cloud::{ask_json, CloudError, TEXT_MODELS};
pub use embeddings::{
    chunk_text_smart, embed_from, embed_query_blocking, embed_query_fast, embed_sources, embed_texts, local_hash_embed, EmbedRole, EmbedSource, Embedded,
    redact_for_cloud_embedding, test_cloud_embeddings, validate_cloud_embed_url,
};
use embeddings::{encode_f32_le, is_indexable_text_file, sanitize_fts_query, sha256_hex};

fn file_exists_cache() -> &'static std::sync::Mutex<std::collections::HashMap<String, (std::time::Instant, bool)>> {
    static CACHE: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String, (std::time::Instant, bool)>>> =
        std::sync::OnceLock::new();
    CACHE.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

fn cached_file_exists(doc_path: &str) -> bool {
    const TTL: std::time::Duration = std::time::Duration::from_secs(15);
    const MAX_ENTRIES: usize = 256;
    let now = std::time::Instant::now();
    if let Ok(g) = file_exists_cache().lock()
        && let Some((ts, exists)) = g.get(doc_path)
        && now.duration_since(*ts) < TTL
    {
        return *exists;
    }
    let exists = Path::new(doc_path).exists();
    if let Ok(mut g) = file_exists_cache().lock() {
        if g.len() >= MAX_ENTRIES && !g.contains_key(doc_path) {
            g.retain(|_, (ts, _)| now.duration_since(*ts) < TTL);
            if g.len() >= MAX_ENTRIES {
                g.clear();
            }
        }
        g.insert(doc_path.to_string(), (now, exists));
    }
    exists
}

fn invalidate_file_exists_cache() {
    if let Ok(mut g) = file_exists_cache().lock() {
        g.clear();
    }
}

fn mmr_token_set(text: &str) -> HashSet<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 3)
        .map(|w| w.to_string())
        .collect()
}

fn token_jaccard(a: &HashSet<String>, b: &HashSet<String>) -> f64 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let inter = a.intersection(b).count();
    let union = a.len() + b.len() - inter;
    if union == 0 {
        0.0
    } else {
        inter as f64 / union as f64
    }
}

/// 0-VRAM Maximal Marginal Relevance (MMR) çeşitlilik yeniden sıralaması (lambda = 0.72) + dosya adı bonusu.
/// Aynı veya >%85 örtüşen tekrarlı parçaları bastırıp farklı kaynaklardan bilgi getirir.
pub fn rerank_hits_mmr(mut hits: Vec<RagHit>, query: &str, limit: usize) -> Vec<RagHit> {
    if limit == 0 || hits.is_empty() {
        return Vec::new();
    }
    // Dosya adı / yol eşleşmesi için hafif deterministik bonus
    let q_tokens: Vec<String> = query
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 3)
        .map(|w| w.to_string())
        .collect();
    if !q_tokens.is_empty() {
        for h in &mut hits {
            let fname = Path::new(&h.doc_path)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(&h.doc_path)
                .to_lowercase();
            let matched = q_tokens.iter().filter(|t| fname.contains(t.as_str())).count();
            if matched > 0 && h.score.is_finite() {
                h.score += (matched.min(3) as f64) * 0.004;
            }
        }
    }
    if hits.len() <= 1 || limit == 1 {
        hits.sort_by(|a, b| b.score.total_cmp(&a.score));
        hits.truncate(limit);
        return hits;
    }

    let max_score = hits
        .iter()
        .map(|h| if h.score.is_finite() { h.score.max(0.0) } else { 0.0 })
        .fold(0.0_f64, f64::max)
        .max(1e-9);
    let token_sets: Vec<HashSet<String>> = hits.iter().map(|h| mmr_token_set(&h.content)).collect();
    let mut used = vec![false; hits.len()];
    let mut selected_idx: Vec<usize> = Vec::with_capacity(limit.min(hits.len()));

    const LAMBDA: f64 = 0.72;
    while selected_idx.len() < limit && selected_idx.len() < hits.len() {
        let mut best_i: Option<usize> = None;
        let mut best_mmr = f64::NEG_INFINITY;
        for i in 0..hits.len() {
            if used[i] {
                continue;
            }
            let rel = if hits[i].score.is_finite() {
                (hits[i].score.max(0.0)) / max_score
            } else {
                0.0
            };
            let max_sim = if selected_idx.is_empty() {
                0.0
            } else {
                selected_idx
                    .iter()
                    .map(|&s| token_jaccard(&token_sets[i], &token_sets[s]))
                    .fold(0.0_f64, f64::max)
            };
            let dup_penalty = if max_sim > 0.85 { 0.35 } else { 0.0 };
            let mmr = LAMBDA * rel - (1.0 - LAMBDA) * max_sim - dup_penalty;
            if mmr > best_mmr {
                best_mmr = mmr;
                best_i = Some(i);
            }
        }
        if let Some(idx) = best_i {
            used[idx] = true;
            selected_idx.push(idx);
        } else {
            break;
        }
    }

    let mut slots: Vec<Option<RagHit>> = hits.into_iter().map(Some).collect();
    selected_idx
        .into_iter()
        .filter_map(|i| slots[i].take())
        .collect()
}

#[cfg(test)]
mod p15_rag_tests {
    use super::*;

    #[test]
    fn p15_01_chunk_text_smart_normalizes_crlf_and_preserves_code_fences() {
        // Windows CRLF paragraf ayrımı
        let crlf_text = "Birinci paragraf içeriği.\r\n\r\nİkinci paragraf içeriği.\r\n\r\nÜçüncü paragraf.";
        let chunks = chunk_text_smart(crlf_text, 64, 10);
        assert!(chunks.len() >= 2, "CRLF paragrafları bölünmeli: {chunks:?}");
        assert!(chunks.iter().all(|c| !c.contains('\r')), "Chunk içinde \\r kalmamalı");

        // Kod bloğu içindeki boş satır kod bloğunu ikiye bölmemeli
        let md = "Giriş metni.\n\n```rust\nfn main() {\n\n    println!(\"merhaba\");\n}\n```\n\nSonuç.";
        let md_chunks = chunk_text_smart(md, 100, 10);
        assert!(
            md_chunks.iter().any(|c| c.contains("fn main()") && c.contains("println!")),
            "Kod çiti içindeki boş satır bloğu bölmemeli: {md_chunks:?}"
        );
    }

    #[test]
    fn p15_02_03_search_hybrid_survives_nan_inf_and_atomic_embed_sig() {
        let dir = std::env::temp_dir().join(format!("minus_p15_rag_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let store = RagStore::new(&dir);

        // Atomik ingest_text_with_sig hem belge/chunk hem doc_embed_sig yazmalı
        let added = store
            .ingest_text_with_sig(
                "doc_a.md",
                "file",
                "Rust bellek güvenliği ve hibrid vektör arama",
                1000,
                Some(&[vec![1.0, 0.0, 0.0, 0.0]]),
                Some("local:bge"),
            )
            .unwrap();
        assert_eq!(added, 1);
        assert!(store.unchanged_doc_matches_sig(
            "doc_a.md",
            "Rust bellek güvenliği ve hibrid vektör arama",
            "local:bge"
        ));
        assert!(!store.unchanged_doc_matches_sig(
            "doc_a.md",
            "Rust bellek güvenliği ve hibrid vektör arama",
            "gemini:text-embedding-004"
        ));

        // Bozuk NaN/Inf vektörlü chunk ekle -> search_hybrid paniklemeden ve sıralama bozulmadan dönmeli
        store
            .ingest_text(
                "doc_nan.md",
                "file",
                "Rust bozuk vektör belgesi",
                1000,
                Some(&[vec![f32::NAN, f32::INFINITY, 0.0, 0.0]]),
            )
            .unwrap();

        let hits_valid = store.search_hybrid("Rust", Some(&[1.0, 0.0, 0.0, 0.0]), 5);
        assert!(!hits_valid.is_empty());
        assert_eq!(hits_valid[0].doc_path, "doc_a.md", "Geçerli vektörlü belge NaN belgeden önde olmalı");
        assert!(hits_valid.iter().all(|h| h.score.is_finite()));

        // NaN sorgu vektörü ile bile FTS5 sonuçları temiz ve sonlu skorla dönmeli
        let hits_nan_q = store.search_hybrid("Rust", Some(&[f32::NAN, 0.0, 0.0, 0.0]), 5);
        assert!(!hits_nan_q.is_empty(), "NaN sorgu vektöründe FTS5 yine sonuç döndürmeli");
        assert!(hits_nan_q.iter().all(|h| h.score.is_finite()));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn mmr_diversity_suppresses_near_duplicates_and_boosts_filename() {
        let hits = vec![
            RagHit {
                doc_path: "notes/a_copy1.md".into(),
                chunk_index: 0,
                content: "Rust memory safety ownership borrow checker lifetimes zero cost".into(),
                score: 0.050,
                source_kind: "file".into(),
            },
            RagHit {
                doc_path: "notes/a_copy2.md".into(),
                chunk_index: 0,
                content: "Rust memory safety ownership borrow checker lifetimes zero cost".into(),
                score: 0.049,
                source_kind: "file".into(),
            },
            RagHit {
                doc_path: "notes/rust_async.md".into(),
                chunk_index: 0,
                content: "Tokio async runtime futures executor concurrency scheduling".into(),
                score: 0.044,
                source_kind: "file".into(),
            },
        ];
        let out = super::rerank_hits_mmr(hits, "rust async", 2);
        assert_eq!(out.len(), 2);
        // İkinci sırada neredeyse birebir kopya yerine farklı içerikli + dosya adı eşleşen belge gelmeli
        let paths: Vec<&str> = out.iter().map(|h| h.doc_path.as_str()).collect();
        assert!(paths.contains(&"notes/rust_async.md"), "Farklı + dosya adı eşleşen belge seçilmeli: {paths:?}");
        assert!(
            !(paths.contains(&"notes/a_copy1.md") && paths.contains(&"notes/a_copy2.md")),
            "Birebir kopya iki parça üst 2'yi doldurmamalı: {paths:?}"
        );
    }
}

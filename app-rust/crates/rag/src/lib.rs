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
    cloudflare_embed_url, discover_cloudflare_creds, discover_gemini_keys, embed_base_url,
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
use reqwest::Client;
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
        static INIT_DBS: OnceLock<Mutex<HashSet<PathBuf>>> = OnceLock::new();
        let set = INIT_DBS.get_or_init(|| Mutex::new(HashSet::new()));
        let key = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        if set.lock().unwrap_or_else(|e| e.into_inner()).contains(&key) {
            return;
        }
        if Self::ensure_schema(path).is_ok() {
            set.lock().unwrap_or_else(|e| e.into_inner()).insert(key);
        }
    }
    fn ensure_schema(path: &Path) -> Result<(), String> {
        with_db_write(path, |conn| {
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
        })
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
        let hash = fnv1a_hex(text.as_bytes());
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
                    if p.is_absolute() && !p.exists() {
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
        let hash = fnv1a_hex(text.as_bytes());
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
    pub(crate) fn record_doc_embed_sig(&self, doc_path: &str, text: &str, embed_sig: &str) {
        let hash = fnv1a_hex(text.as_bytes());
        let _ = with_db_write(&self.db_path, |conn| {
            conn.execute(
                "INSERT INTO doc_embed_sig (doc_path, content_hash, embed_sig)
                 VALUES (?1, ?2, ?3)
                 ON CONFLICT(doc_path) DO UPDATE SET
                   content_hash = excluded.content_hash,
                   embed_sig = excluded.embed_sig",
                params![doc_path, hash, embed_sig],
            )?;
            Ok(())
        });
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
        let _ = Self::ensure_schema(&self.db_path);
        let hash = fnv1a_hex(text.as_bytes());
        let chunks = chunk_text_smart(text, 900, 120);
        if chunks.is_empty() {
            return Ok(0);
        }
        let vecs: Vec<Vec<f32>> = match embeddings {
            Some(v) if v.len() == chunks.len() => v.to_vec(),
            _ => chunks.iter().map(|c| local_hash_embed(c, 128)).collect(),
        };
        with_db_write(&self.db_path, |conn| {
            // Aynı hash ve aynı vektör boyutu zaten yüklüyse atla (boyut değiştiyse yeniden göm!)
            let expected_blob_len = vecs.first().map(|v| v.len() * 4).unwrap_or(0) as i64;
            if let Ok((existing_hash, existing_blob_len)) = conn.query_row(
                "SELECT d.content_hash, COALESCE((SELECT LENGTH(c.embedding) FROM chunks c WHERE c.doc_id = d.id LIMIT 1), 0)
                 FROM documents d WHERE d.path = ?1",
                params![doc_path],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)),
            )
                && existing_hash == hash && existing_blob_len == expected_blob_len {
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
        if !self.db_path.exists() || query.trim().is_empty() {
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

        // 2) Vektör kosinüs sıralaması (iki aşamalı: önce sadece id+embedding taranır,
        // sıfır-tahsisli byte dilimi üzerinden kosinüs hesaplanır; content/path yalnızca kazanan adaylar için çekilir)
        let q_norm = q_vec.iter().map(|x| (*x as f64) * (*x as f64)).sum::<f64>().sqrt();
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
                        let (chunks4, _) = bytes.as_chunks::<4>();
                        for (qa, chunk4) in q_vec.iter().zip(chunks4) {
                            let b = f32::from_le_bytes(*chunk4) as f64;
                            dot += (*qa as f64) * b;
                            nb += b * b;
                        }
                        let s = if nb > 0.0 { dot / (q_norm * nb.sqrt()) } else { 0.0 };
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
        vec_scores.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));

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
        candidates.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        candidates.truncate(limit.max(1));

        // 4) Yalnızca nihai kazanan adayların metin ve belge yollarını çek (silinmiş mutlak dosyaları ele)
        let mut fused: Vec<RagHit> = Vec::with_capacity(candidates.len());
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
                    fused.push(hit);
                    if fused.len() >= limit.max(1) {
                        break;
                    }
                }
            }
        }
        fused
    }

    /// Seçili klasördeki metin/kod/Markdown dosyalarını artımlı olarak tarayıp indeksler (`folder_sync`).
    pub fn sync_folder(&self, root: &Path) -> Result<Value, String> {
        if !root.is_dir() {
            return Err(format!("Klasör bulunamadı: {}", root.display()));
        }
        let mut files_scanned = 0usize;
        let mut chunks_added = 0usize;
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

        let mut stack = vec![root.to_path_buf()];
        while let Some(dir) = stack.pop() {
            let Ok(entries) = fs::read_dir(&dir) else { continue };
            for entry in entries.flatten() {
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
                let added = self.ingest_text(&p.to_string_lossy(), "file", &text, mtime_ms, None)?;
                chunks_added += added;
            }
        }

        let _ = with_db_write(&self.db_path, |conn| {
            conn.execute(
                "INSERT INTO sync_roots (path, enabled, last_sync_ms) VALUES (?1, 1, ?2)
                 ON CONFLICT(path) DO UPDATE SET last_sync_ms = excluded.last_sync_ms",
                params![root.to_string_lossy().to_string(), now_ms()],
            )?;
            Ok(())
        });
        let pruned = self.prune_missing_files();

        Ok(json!({
            "ok": true,
            "root": root.to_string_lossy(),
            "files_scanned": files_scanned,
            "chunks_added": chunks_added,
            "pruned_missing": pruned
        }))
    }

    /// Klasördeki dosyaları yapılandırılmış embedding kaynağıyla (Bulut API / yerel BGE / FTS5) indeksler.
    pub async fn sync_folder_async(&self, root: &Path, http: &Client) -> Result<Value, String> {
        if !root.is_dir() {
            return Err(format!("Klasör bulunamadı: {}", root.display()));
        }
        let data_dir = self
            .db_path
            .parent()
            .and_then(|p| p.parent())
            .unwrap_or_else(|| Path::new("."));
        let mut files_scanned = 0usize;
        let mut chunks_added = 0usize;
        let mut last_mode: &str = "fts5_hash";
        let ignored_dirs: HashSet<&str> = [
            ".git", "target", "node_modules", ".venv", "__pycache__", "dist", "build", "_arsiv",
        ]
        .into_iter()
        .collect();

        let cfg = load_embed_config(data_dir);
        let embed_sig = Self::embed_sig_for_config(&cfg);
        let mut stack = vec![root.to_path_buf()];
        while let Some(dir) = stack.pop() {
            let Ok(entries) = fs::read_dir(&dir) else { continue };
            for entry in entries.flatten() {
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
                files_scanned += 1;
                let doc_path_str = p.to_string_lossy().to_string();
                if self.unchanged_doc_matches_sig(&doc_path_str, &text, &embed_sig) {
                    continue;
                }
                let mtime_ms = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_millis() as i64)
                    .unwrap_or(0);
                let chunks = chunk_text_smart(&text, 900, 120);
                let (vecs, mode) = fetch_embeddings_smart(http, data_dir, &chunks).await;
                last_mode = mode;
                chunks_added += self.ingest_text(&doc_path_str, "file", &text, mtime_ms, vecs.as_deref())?;
                // Yalnızca gerçek embedding üretildiğinde (veya disabled modda) imza damgala;
                // geçici çevrimdışı fts5_hash düşüşünde belgeyi bulutla gömülmüş gibi kilitleme!
                if vecs.is_some() || cfg.provider == "disabled" {
                    self.record_doc_embed_sig(&doc_path_str, &text, &embed_sig);
                }
            }
        }

        let _ = with_db_write(&self.db_path, |conn| {
            conn.execute(
                "INSERT INTO sync_roots (path, enabled, last_sync_ms) VALUES (?1, 1, ?2)
                 ON CONFLICT(path) DO UPDATE SET last_sync_ms = excluded.last_sync_ms",
                params![root.to_string_lossy().to_string(), now_ms()],
            )?;
            Ok(())
        });
        let pruned = self.prune_missing_files();

        Ok(json!({
            "ok": true,
            "root": root.to_string_lossy(),
            "files_scanned": files_scanned,
            "chunks_added": chunks_added,
            "pruned_missing": pruned,
            "embedding_mode": last_mode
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

pub fn is_sensitive_filename(name: &str) -> bool {
    let low = name.to_ascii_lowercase();
    matches!(
        low.as_str(),
        "auth.json" | "cloud-providers.json" | "embed-config.json" | ".env" | "secrets.json" | "credentials.json"
    ) || low.starts_with(".env.")
        || low.starts_with("id_rsa")
        || low.ends_with(".pem")
        || low.ends_with(".key")
}

/// Uzak/yerel `/v1/embeddings` ucundan (opsiyonel Bearer API anahtarıyla, 64'lü partiler halinde) vektör çeker.
pub mod embeddings;
pub use embeddings::{
    chunk_text_smart, fetch_embeddings, fetch_embeddings_smart, fetch_embeddings_with_auth,
    local_hash_embed, redact_for_cloud_embedding, test_cloud_embeddings, validate_cloud_embed_url,
};
use embeddings::{encode_f32_le, fnv1a_hex, is_indexable_text_file, sanitize_fts_query};

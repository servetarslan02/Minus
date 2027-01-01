//! Belge deposu: kaydetme, silme, sayım ve vektörü eksik parçaların tamamlanması.

use crate::{
    embeddings::{embed_from, embed_sources, mask_private_keys, EmbedRole, EmbedSource},
    extractors::is_document,
    load_embed_config, schema, text, EmbedConfig,
};
use minus_core::now_ms;
use minus_memory::{open_sqlite_ro, with_db_write};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

/// Bulut sağlayıcısı yokken ya da yanıt vermezken aramanın adı.
pub const WORDS_ONLY: &str = "fts5";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RagHit {
    pub doc_path: String,
    pub chunk_index: i64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub heading: String,
    pub content: String,
    /// 0 ile 1 arası; hem sözcükte hem anlamda ilk sıradaki parça 1 alır.
    pub score: f64,
    pub source_kind: String,
}

#[derive(Clone, Debug)]
pub struct RagStore {
    pub(crate) db_path: PathBuf,
}

/// Kaydedilecek belge.
#[derive(Clone, Debug)]
pub struct Document {
    pub path: String,
    pub kind: String,
    pub text: String,
    pub mtime_ms: i64,
    /// Diskteki boyut; dosya değilse -1.
    pub size_bytes: i64,
}

/// `ingest` sonucu: yazılan parça sayısı (belge değişmediyse 0) ve parçaların nasıl aranabildiği.
#[derive(Clone, Debug)]
pub struct Ingested {
    pub path: String,
    pub chunks: usize,
    pub mode: &'static str,
    pub dim: usize,
}

/// Kaydeden istek vektörleri en çok bu kadar bekler; kalanlar arkada tamamlanır, belge o sırada sözcükle bulunur.
const VECTOR_PATIENCE: Duration = Duration::from_secs(20);

/// `C:\x` ile `\\?\C:\x` aynı dosyadır.
pub fn plain_path(path: &Path) -> String {
    let path = path.to_string_lossy();
    let plain = path.strip_prefix(r"\\?\").filter(|p| p.as_bytes().get(1) == Some(&b':'));
    plain.unwrap_or(&path).to_string()
}

/// Uzantısı kod ya da ayar dosyası olan belgede `#` başlık değil, yorumdur.
fn is_code(path: &str) -> bool {
    let extension = path.rsplit_once('.').map_or("", |(_, e)| e);
    let extension = extension.to_ascii_lowercase();
    !path.contains("://") && !is_document(&extension) && !matches!(extension.as_str(), "" | "md" | "markdown" | "txt" | "html" | "htm" | "csv")
}

pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// Dosya boyutu ve değişme zamanı aynıysa dosya okunmadan atlanır.
pub(crate) type Stamps = HashMap<String, (i64, i64, i64)>;

impl RagStore {
    pub fn new(data_dir: &Path) -> Self {
        let store = Self { db_path: data_dir.join("veri").join("rag.db") };
        if let Err(e) = schema::prepare(&store.db_path) {
            eprintln!("[minus-rag] {e}");
        }
        store
    }

    pub fn db_path(&self) -> &Path {
        &self.db_path
    }

    pub(crate) fn data_dir(&self) -> &Path {
        self.db_path.parent().and_then(Path::parent).unwrap_or(Path::new("."))
    }

    pub(crate) fn read<T>(&self, work: impl FnOnce(&Connection) -> rusqlite::Result<T>) -> Result<T, String> {
        schema::prepare(&self.db_path)?;
        open_sqlite_ro(&self.db_path).and_then(|conn| work(&conn)).map_err(|e| format!("Belge veritabanı okunamadı: {e}"))
    }

    pub(crate) fn write<T>(&self, work: impl FnOnce(&Connection) -> rusqlite::Result<T>) -> Result<T, String> {
        schema::prepare(&self.db_path)?;
        with_db_write(&self.db_path, |conn| {
            let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            let out = work(&tx)?;
            tx.execute("UPDATE revision SET n = n + 1", [])?;
            tx.commit()?;
            Ok(out)
        })
        .map_err(|e| format!("Belge veritabanına yazılamadı: {e}"))
    }

    /// Belgeyi kaydeder ve vektörlerini üretir. Vektör üretilemezse belge yine sözcüklerle aranır, eksik vektörler sonra tamamlanır.
    pub async fn ingest(&self, path: &str, kind: &str, text: &str, mtime_ms: i64) -> Result<Ingested, String> {
        // Adsız metinler birbirinin üstüne yazılmasın diye adını içeriğinden alır.
        let path = match path.trim() {
            "" => format!("metin-{}.md", &sha256_hex(text.as_bytes())[..12]),
            given => given.to_string(),
        };
        let (store, name, kind, text) = (self.clone(), path.clone(), kind.to_string(), text.to_string());
        let chunks = tokio::task::spawn_blocking(move || store.ingest_text(&name, &kind, &text, mtime_ms)).await.map_err(|e| e.to_string())??;
        self.fill_vectors(Some(&path)).await;
        let (mode, dim) = self.vector_mode(Some(&path))?;
        Ok(Ingested { path, chunks, mode, dim })
    }

    /// Belgeyi vektörsüz kaydeder; eşzamanlı kod içindir.
    pub fn ingest_text(&self, path: &str, kind: &str, text: &str, mtime_ms: i64) -> Result<usize, String> {
        if path.trim().is_empty() {
            return Err("Belgenin adı boş.".into());
        }
        self.save(&[Document { path: path.into(), kind: kind.into(), text: text.into(), mtime_ms, size_bytes: -1 }])
    }

    pub(crate) async fn fill_vectors(&self, path: Option<&str>) {
        let (store, path) = (self.clone(), path.map(str::to_string));
        let work = tokio::spawn(async move { store.embed_missing(path.as_deref()).await });
        let _ = tokio::time::timeout(VECTOR_PATIENCE, work).await;
    }

    /// Kayıtlı vektörlerin kaynağı ve boyutu; vektör yoksa `WORDS_ONLY`.
    pub fn vector_mode(&self, path: Option<&str>) -> Result<(&'static str, usize), String> {
        let found: Option<(String, usize)> = self.read(|conn| {
            conn.query_row(
                "SELECT model, length(embedding) / 4 FROM chunks WHERE model <> '' AND (?1 IS NULL OR doc_id = (SELECT id FROM documents WHERE path = ?1)) ORDER BY id DESC LIMIT 1",
                [path],
                |r| Ok((r.get(0)?, r.get::<_, i64>(1)? as usize)),
            )
            .optional()
        })?;
        let cfg = load_embed_config(self.data_dir());
        let source = |model: &str| embed_sources(&cfg).into_iter().find(|s| s.model(&cfg) == model);
        Ok(found.and_then(|(model, dim)| Some((source(&model)?.label(), dim))).unwrap_or((WORDS_ONLY, 0)))
    }

    /// Belgeleri tek işlemde kaydeder ve yazılan parça sayısını döner. Değişmeyen belge ve değişmeyen parçanın vektörü korunur.
    pub fn save(&self, docs: &[Document]) -> Result<usize, String> {
        // Bölme ve özet alma yazma kilidi dışında yapılır.
        let prepared: Vec<_> = docs
            .iter()
            .map(|doc| {
                let text = mask_private_keys(&doc.text);
                (doc, sha256_hex(doc.text.as_bytes()), text::split(&text, is_code(&doc.path)))
            })
            .collect();
        self.write(|conn| {
            let mut written = 0;
            for (doc, hash, pieces) in &prepared {
                if pieces.is_empty() {
                    remove(conn, &doc.path)?;
                    continue;
                }
                let known: Option<(i64, String, i64)> =
                    conn.query_row("SELECT id, content_hash, chunker FROM documents WHERE path = ?1", [&doc.path], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional()?;
                conn.execute(
                    "INSERT INTO documents (path, source_kind, content_hash, mtime_ms, updated_at_ms, size_bytes, chunker) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                     ON CONFLICT(path) DO UPDATE SET source_kind = excluded.source_kind, content_hash = excluded.content_hash, mtime_ms = excluded.mtime_ms,
                        updated_at_ms = excluded.updated_at_ms, size_bytes = excluded.size_bytes, chunker = excluded.chunker",
                    params![doc.path, doc.kind, hash, doc.mtime_ms, now_ms(), doc.size_bytes, schema::CHUNKER],
                )?;
                if known.as_ref().is_some_and(|(_, old, chunker)| old == hash && *chunker == schema::CHUNKER) {
                    continue;
                }
                let id: i64 = conn.query_row("SELECT id FROM documents WHERE path = ?1", [&doc.path], |r| r.get(0))?;
                let mut vectors: HashMap<(String, String), (Vec<u8>, String)> = HashMap::new();
                {
                    let mut old = conn.prepare_cached("SELECT heading, content, embedding, model FROM chunks WHERE doc_id = ?1 AND model <> ''")?;
                    let mut rows = old.query([id])?;
                    while let Some(r) = rows.next()? {
                        vectors.insert((r.get(0)?, r.get(1)?), (r.get(2)?, r.get(3)?));
                    }
                }
                remove_chunks(conn, id)?;
                for (index, piece) in pieces.iter().enumerate() {
                    let (vector, model) = vectors.remove(&(piece.heading.clone(), piece.text.clone())).unwrap_or_default();
                    conn.prepare_cached("INSERT INTO chunks (doc_id, chunk_index, content, heading, embedding, model) VALUES (?1, ?2, ?3, ?4, ?5, ?6)")?.execute(params![
                        id,
                        index as i64,
                        piece.text,
                        piece.heading,
                        vector,
                        model
                    ])?;
                    schema::add_words(conn, conn.last_insert_rowid(), &piece.text, &doc.path, &piece.heading)?;
                }
                written += pieces.len();
            }
            Ok(written)
        })
    }

    /// Belgeyi aramadan kaldırır; kayıtlı değilse `false`.
    pub fn forget(&self, path: &str) -> Result<bool, String> {
        if !self.db_path.exists() || !self.read(|conn| conn.query_row("SELECT EXISTS(SELECT 1 FROM documents WHERE path = ?1)", [path], |r| r.get(0)))? {
            return Ok(false);
        }
        self.write(|conn| remove(conn, path))
    }

    pub(crate) fn forget_all(&self, paths: &[String]) -> Result<usize, String> {
        if paths.is_empty() {
            return Ok(0);
        }
        self.write(|conn| {
            let mut removed = 0;
            for path in paths {
                removed += usize::from(remove(conn, path)?);
            }
            Ok(removed)
        })
    }

    /// Verilen türdeki belgelerin boyut, zaman ve bölme yöntemi.
    pub(crate) fn stamps(&self, kind: &str) -> Result<Stamps, String> {
        self.read(|conn| {
            conn.prepare("SELECT path, size_bytes, mtime_ms, chunker FROM documents WHERE source_kind = ?1")?
                .query_map([kind], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?, r.get(3)?))))?
                .collect()
        })
    }

    pub fn stats(&self) -> Value {
        let counts = self.read(|conn| {
            conn.query_row(
                "SELECT (SELECT count(*) FROM documents), (SELECT count(*) FROM chunks), (SELECT count(*) FROM sync_roots), (SELECT count(*) FROM chunks WHERE model <> '')",
                [],
                |r| Ok([r.get::<_, i64>(0)?, r.get(1)?, r.get(2)?, r.get(3)?]),
            )
        });
        match counts {
            Ok([documents, chunks, roots, embedded]) => json!({ "documents": documents, "chunks": chunks, "sync_roots": roots, "embedded_chunks": embedded }),
            Err(e) => json!({ "documents": 0, "chunks": 0, "sync_roots": 0, "embedded_chunks": 0, "error": e }),
        }
    }

    /// Ayarlı kaynaklardan birinin vektörü bulunmayan parçalar; `path` verilirse yalnızca o belgenin.
    fn missing(&self, models: &[String], path: Option<&str>, limit: usize) -> Result<Vec<(i64, String)>, String> {
        self.read(|conn| {
            conn.prepare(
                "SELECT c.id, d.path, c.heading, c.content FROM chunks c JOIN documents d ON d.id = c.doc_id
                 WHERE c.model NOT IN (SELECT value FROM json_each(?1)) AND (?2 IS NULL OR d.path = ?2) ORDER BY c.id LIMIT ?3",
            )?
            .query_map(params![json!(models).to_string(), path, limit as i64], |r| {
                let (path, heading, content): (String, String, String) = (r.get(1)?, r.get(2)?, r.get(3)?);
                // Parça tek başına neyi anlattığını söylemez; belgenin adı ve başlığı anlamı tamamlar.
                let name = path.rsplit(['/', '\\']).next().unwrap_or(&path);
                let title = if heading.is_empty() { name.to_string() } else { format!("{name} › {heading}") };
                Ok((r.get(0)?, format!("{title}\n{content}")))
            })?
            .collect()
        })
    }

    /// Eksik vektörleri üretir ve kaç parçanın tamamlandığını döner. Kaynaklar sırayla denenir; hiçbiri yanıt vermezse kalan sonraya kalır.
    pub async fn embed_missing(&self, path: Option<&str>) -> usize {
        static ONE_AT_A_TIME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
        let cfg = load_embed_config(self.data_dir());
        let sources = embed_sources(&cfg);
        if sources.is_empty() {
            return 0;
        }
        let models: Vec<String> = sources.iter().map(|s| s.model(&cfg)).collect();
        let mut done = 0;
        loop {
            // Parti parti sıra alınır; uzun bir tamamlama, yeni kaydedilen belgeyi bekletmez.
            let _turn = ONE_AT_A_TIME.lock().await;
            let (store, wanted, name) = (self.clone(), models.clone(), path.map(str::to_string));
            let batch = tokio::task::spawn_blocking(move || store.missing(&wanted, name.as_deref(), 64)).await;
            let batch = match batch {
                Ok(Ok(batch)) => batch,
                Ok(Err(e)) => return note(done, &e),
                Err(e) => return note(done, &e.to_string()),
            };
            if batch.is_empty() {
                return done;
            }
            let Some((vectors, model)) = embed_batch(&sources, &cfg, &batch).await else { return done };
            let store = self.clone();
            let saved = tokio::task::spawn_blocking(move || {
                store.write(|conn| {
                    let mut update = conn.prepare("UPDATE chunks SET embedding = ?2, model = ?3 WHERE id = ?1")?;
                    batch.iter().zip(&vectors).map(|((id, _), vector)| update.execute(params![id, vector, model])).sum::<rusqlite::Result<usize>>()
                })
            })
            .await;
            match saved {
                Ok(Ok(n)) => done += n,
                Ok(Err(e)) => return note(done, &e),
                Err(e) => return note(done, &e.to_string()),
            }
        }
    }

    /// Eksik vektörleri arkada tamamlar. Kota dolu olabileceği için sık sık yeniden denenmez.
    pub fn embed_missing_in_background(&self) {
        const EVERY: Duration = Duration::from_secs(600);
        static LAST: std::sync::Mutex<Option<Instant>> = std::sync::Mutex::new(None);
        let Ok(runtime) = tokio::runtime::Handle::try_current() else { return };
        {
            let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
            if last.is_some_and(|at| at.elapsed() < EVERY) {
                return;
            }
            *last = Some(Instant::now());
        }
        let store = self.clone();
        runtime.spawn(async move { store.embed_missing(None).await });
    }
}

fn note(done: usize, error: &str) -> usize {
    eprintln!("[minus-rag] vektörler tamamlanamadı: {error}");
    done
}

async fn embed_batch(sources: &[EmbedSource], cfg: &EmbedConfig, batch: &[(i64, String)]) -> Option<(Vec<Vec<u8>>, String)> {
    let texts: Vec<String> = batch.iter().map(|(_, text)| text.clone()).collect();
    for source in sources {
        match embed_from(*source, cfg, EmbedRole::Document, &texts).await {
            Ok(embedded) => return Some((embedded.vectors.iter().map(|v| v.iter().flat_map(|x| x.to_le_bytes()).collect()).collect(), embedded.model)),
            Err(e) => eprintln!("[minus-rag] {} vektör üretemedi: {e}", source.model(cfg)),
        }
    }
    None
}

fn remove_chunks(conn: &Connection, doc_id: i64) -> rusqlite::Result<()> {
    conn.prepare_cached("DELETE FROM chunk_words WHERE rowid IN (SELECT id FROM chunks WHERE doc_id = ?1)")?.execute([doc_id])?;
    conn.prepare_cached("DELETE FROM chunks WHERE doc_id = ?1")?.execute([doc_id])?;
    Ok(())
}

fn remove(conn: &Connection, path: &str) -> rusqlite::Result<bool> {
    let Some(id) = conn.query_row("SELECT id FROM documents WHERE path = ?1", [path], |r| r.get(0)).optional()? else { return Ok(false) };
    remove_chunks(conn, id)?;
    conn.execute("DELETE FROM documents WHERE id = ?1", [id]).map(|_| true)
}

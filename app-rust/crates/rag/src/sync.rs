//! Klasörlerin ve geçmiş sohbetlerin belge deposuna eşitlenmesi.

use crate::{
    extractors::{decode_text, extract_document, is_document, MAX_DOCUMENT_BYTES},
    schema,
    store::{plain_path, Document, RagStore},
};
use minus_core::now_ms;
use minus_memory::open_sqlite_ro;
use rusqlite::params;
use serde_json::{json, Value};
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

const MAX_TEXT_FILE_BYTES: u64 = 2 * 1024 * 1024;
/// Bir eşitlemede okunan yeni ya da değişmiş dosyaların sınırı; kalanlar sonraki eşitlemede okunur.
const MAX_CHANGED_FILES: usize = 10_000;
const MAX_CHANGED_BYTES: u64 = 256 * 1024 * 1024;
const IGNORED_FOLDERS: [&str; 8] = ["target", "node_modules", "__pycache__", "dist", "build", "_arsiv", "$RECYCLE.BIN", "System Volume Information"];

struct Found {
    path: PathBuf,
    name: String,
    size: u64,
    mtime_ms: i64,
}

/// Eşitlenecek dosyanın boyut sınırı; aranmayan türde `None`.
fn size_limit(path: &Path) -> Option<u64> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    match extension.as_str() {
        extension if is_document(extension) => Some(MAX_DOCUMENT_BYTES),
        "md" | "markdown" | "txt" | "rst" | "adoc" | "org" | "tex" | "html" | "htm" | "csv" | "tsv" | "json" | "jsonl" | "xml" | "yaml" | "yml" | "toml" | "ini" | "cfg" | "conf"
        | "properties" | "rs" | "ts" | "tsx" | "js" | "jsx" | "mjs" | "cjs" | "vue" | "svelte" | "css" | "scss" | "py" | "cs" | "go" | "php" | "java" | "kt" | "c" | "h" | "cc" | "cpp"
        | "hpp" | "rb" | "swift" | "lua" | "dart" | "scala" | "r" | "sql" | "sh" | "ps1" | "bat" | "cmd" | "shader" | "hlsl" | "glsl" | "proto" => Some(MAX_TEXT_FILE_BYTES),
        _ => None,
    }
}

/// Klasörün aranabilir dosyaları. Bağlantılar izlenmez: kök dışına ya da sonsuz döngüye çıkabilirler.
fn walk(root: &Path) -> Vec<Found> {
    let mut found = Vec::new();
    let mut folders = vec![root.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(&folder).into_iter().flatten().flatten() {
            let Ok(kind) = entry.file_type() else { continue };
            let (path, name) = (entry.path(), entry.file_name().to_string_lossy().into_owned());
            if kind.is_dir() {
                if !name.starts_with('.') && !IGNORED_FOLDERS.contains(&name.as_str()) {
                    folders.push(path);
                }
            // `~$rapor.xlsx`, Office'in açık dosya için bıraktığı kilit dosyasıdır.
            } else if kind.is_file() && size_limit(&path).is_some() && !is_sensitive_filename(&name) && !name.starts_with("~$") {
                let Ok(meta) = entry.metadata() else { continue };
                let mtime_ms = meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as i64);
                found.push(Found { name: plain_path(&path), path, size: meta.len(), mtime_ms });
            }
        }
    }
    found.sort_by(|a, b| a.name.cmp(&b.name));
    found
}

fn read_text(file: &Found) -> Result<String, String> {
    let limit = size_limit(&file.path).unwrap_or(0);
    if file.size > limit {
        return Err(format!("{} MB sınırını aşıyor", limit / 1024 / 1024));
    }
    match file.path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase().as_str() {
        extension if is_document(extension) => extract_document(&file.path),
        _ => decode_text(&fs::read(&file.path).map_err(|e| e.to_string())?).ok_or_else(|| "metin dosyası değil".into()),
    }
}

impl RagStore {
    /// Klasörü eşitler: yeni ve değişen dosyalar kaydedilir, silinenler ve artık okunamayanlar aramadan çıkar. Vektör üretmez.
    pub fn sync_folder(&self, root: &Path) -> Result<Value, String> {
        let root = canonicalize_and_validate_sync_root(root)?;
        let root_name = plain_path(&root);
        let known = self.stamps("file")?;
        let files = walk(&root);
        let present: HashSet<&str> = files.iter().map(|f| f.name.as_str()).collect();
        // Yalnızca bu klasörün altındaki dosyalar silinmiş sayılabilir; takılı olmayan bir diskin belgeleri kalır.
        let inside = |path: &str| Path::new(path).starts_with(&root_name);
        let mut gone: Vec<String> = known.keys().filter(|p| !present.contains(p.as_str()) && inside(p) && matches!(Path::new(p).try_exists(), Ok(false))).cloned().collect();
        let missing = gone.len();

        let changed: Vec<&Found> = files.iter().filter(|f| known.get(&f.name) != Some(&(f.size as i64, f.mtime_ms, schema::CHUNKER))).collect();
        let (mut chunks, mut bytes, mut taken) = (0, 0u64, 0);
        let mut skipped: Vec<Value> = Vec::new();
        let workers = std::thread::available_parallelism().map_or(2, |n| n.get().div_ceil(2));
        for batch in changed.chunks(64) {
            if taken >= MAX_CHANGED_FILES || bytes >= MAX_CHANGED_BYTES {
                break;
            }
            // Okuma ve PDF çözme paralel, veritabanına yazma tek seferdedir.
            let texts: Vec<Result<String, String>> = std::thread::scope(|scope| {
                let parts: Vec<_> = batch.chunks(batch.len().div_ceil(workers)).map(|part| scope.spawn(move || part.iter().map(|f| read_text(f)).collect::<Vec<_>>())).collect();
                parts.into_iter().flat_map(|p| p.join().unwrap_or_default()).collect()
            });
            let mut docs = Vec::with_capacity(batch.len());
            for (file, text) in batch.iter().zip(texts) {
                match text {
                    Ok(text) => docs.push(Document { path: file.name.clone(), kind: "file".into(), text, mtime_ms: file.mtime_ms, size_bytes: file.size as i64 }),
                    Err(why) => {
                        if known.contains_key(&file.name) {
                            gone.push(file.name.clone());
                        }
                        skipped.push(json!({ "path": file.name, "error": why }));
                    }
                }
            }
            chunks += self.save(&docs)?;
            taken += batch.len();
            bytes += batch.iter().map(|f| f.size).sum::<u64>();
        }
        self.forget_all(&gone)?;
        self.write(|conn| {
            conn.execute(
                "INSERT INTO sync_roots (path, enabled, last_sync_ms) VALUES (?1, 1, ?2) ON CONFLICT(path) DO UPDATE SET last_sync_ms = excluded.last_sync_ms",
                params![root_name, now_ms()],
            )
        })?;
        let skipped_count = skipped.len();
        skipped.truncate(20);
        Ok(json!({
            "ok": true,
            "root": root_name,
            "files_scanned": files.len(),
            "files_changed": taken,
            "chunks_added": chunks,
            "pruned_missing": missing,
            "skipped_count": skipped_count,
            "skipped": skipped,
            "scan_budget_reached": taken < changed.len(),
        }))
    }

    /// `sync_folder` ve ardından eksik vektörler.
    pub async fn sync_folder_async(&self, root: &Path) -> Result<Value, String> {
        let (store, root) = (self.clone(), root.to_path_buf());
        let mut result = tokio::task::spawn_blocking(move || store.sync_folder(&root)).await.map_err(|e| format!("Klasör tarama görevi başarısız: {e}"))??;
        self.add_vectors(&mut result).await?;
        Ok(result)
    }

    async fn add_vectors(&self, result: &mut Value) -> Result<(), String> {
        self.fill_vectors(None).await;
        result["embedding_mode"] = json!(self.vector_mode(None)?.0);
        Ok(())
    }

    /// Son sohbetleri aranabilir yapar; silinmiş sohbetlerin kayıtlarını aramadan çıkarır.
    pub async fn archive_conversations(&self, session_db: &Path, limit: usize) -> Value {
        let (store, db) = (self.clone(), session_db.to_path_buf());
        let result = tokio::task::spawn_blocking(move || store.archive_conversations_text(&db, limit)).await;
        let done = match result {
            Ok(Ok(mut done)) => self.add_vectors(&mut done).await.map(|()| done),
            Ok(Err(e)) => Err(e),
            Err(e) => Err(e.to_string()),
        };
        done.unwrap_or_else(|e| json!({ "ok": false, "error": e }))
    }

    fn archive_conversations_text(&self, session_db: &Path, limit: usize) -> Result<Value, String> {
        if !session_db.exists() {
            return Err("web-session.db bulunamadı".into());
        }
        let known = self.stamps("conversation")?;
        let (docs, alive) = read_conversations(session_db, limit).map_err(|e| format!("Sohbetler okunamadı: {e}"))?;
        let gone: Vec<String> = known.into_keys().filter(|p| !alive.contains(p)).collect();
        let removed = self.forget_all(&gone)?;
        let (mut indexed, mut chunks) = (0, 0);
        for batch in docs.chunks(64) {
            for doc in batch {
                let added = self.save(std::slice::from_ref(doc))?;
                indexed += usize::from(added > 0);
                chunks += added;
            }
        }
        Ok(json!({ "ok": true, "sessions_indexed": indexed, "chunks_added": chunks, "sessions_removed": removed }))
    }
}

/// Belge deposunda sohbetin adı.
pub fn conversation_path(session_id: &str) -> String {
    format!("conversation://{session_id}")
}

/// Son sohbetlerin metni ve var olan bütün sohbetlerin belge adları.
fn read_conversations(session_db: &Path, limit: usize) -> rusqlite::Result<(Vec<Document>, HashSet<String>)> {
    let conn = open_sqlite_ro(session_db)?;
    let sessions: Vec<(String, String)> =
        conn.prepare("SELECT id, COALESCE(title, id) FROM sessions ORDER BY created_at DESC")?.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
    let alive = sessions.iter().map(|(id, _)| conversation_path(id)).collect();
    let mut messages = conn.prepare("SELECT message_json FROM session_items WHERE session_id = ?1 ORDER BY position ASC")?;
    let mut docs = Vec::new();
    for (id, title) in sessions.into_iter().take(limit) {
        let mut text = format!("# Sohbet: {title}");
        let mut rows = messages.query([&id])?;
        let mut count = 0;
        while let Some(row) = rows.next()? {
            let Some(message) = row.get::<_, Option<String>>(0)?.and_then(|raw| serde_json::from_str::<Value>(&raw).ok()) else { continue };
            let who = match message["role"].as_str() {
                Some("user") => "Kullanıcı",
                Some("assistant") => "Minus",
                _ => continue,
            };
            let said = message_text(&message);
            if !said.is_empty() {
                text.push_str(&format!("\n\n{who}: {said}"));
                count += 1;
            }
        }
        if count > 0 {
            docs.push(Document { path: conversation_path(&id), kind: "conversation".into(), text, mtime_ms: now_ms(), size_bytes: -1 });
        }
    }
    Ok((docs, alive))
}

/// Mesajın yazısı; resimli mesajlarda içerik parçalar hâlindedir.
fn message_text(message: &Value) -> String {
    let parts = |value: &Value| -> String {
        let pieces = value.as_array().into_iter().flatten().filter_map(|part| part.as_str().or_else(|| ["text", "content", "caption"].iter().find_map(|key| part[key].as_str())));
        pieces.map(str::trim).filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n")
    };
    let content = message["content"].as_str().map_or_else(|| parts(&message["content"]), |t| t.trim().to_string());
    if content.is_empty() { parts(&message["multi_content"]) } else { content }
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

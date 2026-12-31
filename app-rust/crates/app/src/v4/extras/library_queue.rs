use axum::{
    extract::{Path as AxumPath, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use minus_agent::{AppState, GenerationRunStore};
use minus_core::now_ms;
use minus_memory::{CharacterStore, LibraryStore};
use minus_rag::{chunk_text_smart, extract_docx_text, extract_image_ocr_windows, extract_pdf_text_basic, embed_texts, EmbedRole, index_conversation_archive_async, RagStore};
use serde_json::{json, Value};
use std::{path::PathBuf, sync::Arc};

fn rag_archive_lock() -> &'static tokio::sync::Mutex<()> {
    static LOCK: std::sync::OnceLock<tokio::sync::Mutex<()>> = std::sync::OnceLock::new();
    LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
}

fn is_valid_queue_sid(sid: &str) -> bool {
    let s = sid.trim();
    !s.is_empty()
        && s.len() <= 128
        && !s.contains("..")
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
}

pub async fn api_rag_archive_sessions(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Json<Value> {
    let Ok(_guard) = rag_archive_lock().try_lock() else {
        return Json(json!({
            "ok": false,
            "busy": true,
            "error": "Oturum arşivleme işlemi zaten çalışıyor."
        }));
    };
    let limit = (body.get("limit").and_then(|v| v.as_u64()).unwrap_or(50) as usize).clamp(1, 500);
    let rag = RagStore::new(&state.paths.data_dir);
    Json(index_conversation_archive_async(&rag, &state.paths.session_db, limit).await)
}

const MAX_RAG_PLAIN_TEXT_BYTES: u64 = 8 * 1024 * 1024;
const MAX_RAG_BINARY_DOC_BYTES: u64 = 32 * 1024 * 1024;
const MAX_CHUNKS_PER_INGEST: usize = 500;

fn has_symlink_ancestor(p: &std::path::Path, stop_at: &std::path::Path) -> bool {
    let mut cur = p;
    loop {
        if let Ok(meta) = std::fs::symlink_metadata(cur)
            && meta.file_type().is_symlink()
        {
            return true;
        }
        if cur == stop_at {
            break;
        }
        match cur.parent() {
            Some(parent) if parent != cur => cur = parent,
            _ => break,
        }
    }
    false
}

fn validate_and_extract_rag_ingest_file(
    raw_path: &str,
    workspace_root: &std::path::Path,
) -> Result<(String, String), String> {
    let canon_root = std::fs::canonicalize(workspace_root)
        .map_err(|e| format!("Çalışma alanı kökü çözülemedi: {e}"))?;
    let raw_pb = PathBuf::from(raw_path);
    let cand = if raw_pb.is_absolute() {
        raw_pb
    } else {
        workspace_root.join(raw_pb)
    };
    if crate::server::is_protected_windows_path(&cand) {
        return Err("Korumalı sistem yolundaki dosya indekslenemez.".to_string());
    }
    if has_symlink_ancestor(&cand, workspace_root) {
        return Err("Sembolik bağ (symlink) içeren yol indekslenemez.".to_string());
    }
    let canon = std::fs::canonicalize(&cand).map_err(|e| format!("Dosya bulunamadı: {e}"))?;
    if !canon.starts_with(&canon_root) || crate::server::is_protected_windows_path(&canon) {
        return Err("Güvenlik engeli: yalnızca çalışma alanı kökü içindeki dosyalar indekslenebilir.".to_string());
    }
    let fname = canon.file_name().and_then(|s| s.to_str()).unwrap_or("");
    if minus_rag::is_sensitive_filename(fname) {
        return Err(format!("Hassas sır/yapılandırma dosyası indekslenemez: {fname}"));
    }
    let meta = std::fs::symlink_metadata(&canon).map_err(|e| format!("Dosya okunamadı: {e}"))?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err("Belirtilen yol normal bir dosya değil.".to_string());
    }
    let ext = canon
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let limit = match ext.as_str() {
        "docx" | "pdf" | "png" | "jpg" | "jpeg" | "bmp" | "webp" => MAX_RAG_BINARY_DOC_BYTES,
        _ => MAX_RAG_PLAIN_TEXT_BYTES,
    };
    if meta.len() > limit {
        return Err(format!(
            "Dosya boyutu ({} MB) indeksleme üst sınırını ({} MB) aşıyor.",
            meta.len() / (1024 * 1024),
            limit / (1024 * 1024)
        ));
    }
    let text = match ext.as_str() {
        "docx" => extract_docx_text(&canon),
        "pdf" => extract_pdf_text_basic(&canon),
        "png" | "jpg" | "jpeg" | "bmp" | "webp" => extract_image_ocr_windows(&canon),
        _ => {
            use std::io::Read as _;
            let f = std::fs::File::open(&canon).map_err(|e| e.to_string())?;
            let mut buf = Vec::new();
            f.take(limit + 1).read_to_end(&mut buf).map_err(|e| e.to_string())?;
            if buf.len() as u64 > limit {
                return Err("Dosya okuma sırasında boyut sınırını aştı.".to_string());
            }
            String::from_utf8(buf).map_err(|e| format!("UTF-8 okuma hatası: {e}"))
        }
    }?;
    Ok((ext, text))
}

pub async fn api_rag_ingest_file(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Json<Value> {
    let path_str = body.get("path").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    if path_str.is_empty() {
        return Json(json!({ "ok": false, "error": "Dosya yolu gerekli." }));
    }
    let path_for_read = path_str.clone();
    let root = state.paths.root.clone();
    let extracted = tokio::task::spawn_blocking(move || {
        validate_and_extract_rag_ingest_file(&path_for_read, &root)
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));
    match extracted {
        Ok((ext, text)) => {
            let mut chunks = chunk_text_smart(&text, 900, 120);
            if chunks.len() > MAX_CHUNKS_PER_INGEST {
                chunks.truncate(MAX_CHUNKS_PER_INGEST);
            }
            let embedded = embed_texts(&state.paths.data_dir, EmbedRole::Document, &chunks).await;
    let mode = embedded.as_ref().map_or("fts5_hash", |e| e.source.label());
    let vecs = embedded.map(|e| e.vectors);
            let data_dir = state.paths.data_dir.clone();
            let path_for_db = path_str.clone();
            let ext_for_db = ext.clone();
            let res = tokio::task::spawn_blocking(move || {
                let rag = RagStore::new(&data_dir);
                rag.ingest_text(&path_for_db, &ext_for_db, &text, now_ms(), vecs.as_deref())
            })
            .await
            .unwrap_or_else(|e| Err(e.to_string()));
            match res {
                Ok(n) => Json(json!({ "ok": true, "path": path_str, "chunks_added": n, "embedding_mode": mode })),
                Err(e) => Json(json!({ "ok": false, "error": e })),
            }
        }
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

pub async fn api_library_list(State(state): State<Arc<AppState>>) -> Json<Value> {
    let data_dir = state.paths.data_dir.clone();
    let templates = tokio::task::spawn_blocking(move || LibraryStore::new(&data_dir).list_templates())
        .await
        .unwrap_or_default();
    Json(json!({ "ok": true, "templates": templates }))
}

const MAX_LIBRARY_TITLE_CHARS: usize = 200;
const MAX_LIBRARY_CAT_CHARS: usize = 64;
const MAX_LIBRARY_CONTENT_CHARS: usize = 64_000;
const MAX_CHAR_NAME_CHARS: usize = 120;
const MAX_CHAR_SYS_CHARS: usize = 32_000;
const MAX_CHAR_FIRST_CHARS: usize = 16_000;
const MAX_CHAR_TAGS_CHARS: usize = 512;
const MAX_QUEUE_CONTENT_CHARS: usize = 32_000;

pub async fn api_library_add(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Response {
    let title = body.get("title").and_then(|v| v.as_str()).unwrap_or("Şablon").trim().to_string();
    let cat = body.get("category").and_then(|v| v.as_str()).unwrap_or("genel").trim().to_string();
    let content = body
        .get("content")
        .or_else(|| body.get("prompt"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    if content.trim().is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "Şablon içeriği boş olamaz." })),
        )
            .into_response();
    }
    if title.chars().count() > MAX_LIBRARY_TITLE_CHARS
        || cat.chars().count() > MAX_LIBRARY_CAT_CHARS
        || content.chars().count() > MAX_LIBRARY_CONTENT_CHARS
    {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "Şablon alanı uzunluk üst sınırını aşıyor." })),
        )
            .into_response();
    }
    let data_dir = state.paths.data_dir.clone();
    let res = tokio::task::spawn_blocking(move || LibraryStore::new(&data_dir).add_template(&title, &cat, &content))
        .await
        .unwrap_or_else(|e| Err(e.to_string()));
    match res {
        Ok(id) => Json(json!({ "ok": true, "id": id })).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "ok": false, "error": e }))).into_response(),
    }
}

pub async fn api_library_delete(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<i64>,
) -> Response {
    if id <= 0 {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "Geçersiz şablon kimliği (id > 0 olmalı)." })),
        )
            .into_response();
    }
    let data_dir = state.paths.data_dir.clone();
    let res = tokio::task::spawn_blocking(move || LibraryStore::new(&data_dir).delete_template(id))
        .await
        .unwrap_or_else(|e| Err(e.to_string()));
    match res {
        Ok(removed) => Json(json!({ "ok": true, "removed": removed })).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "ok": false, "error": e }))).into_response(),
    }
}

pub async fn api_characters_list(State(state): State<Arc<AppState>>) -> Json<Value> {
    let data_dir = state.paths.data_dir.clone();
    let characters = tokio::task::spawn_blocking(move || CharacterStore::new(&data_dir).list())
        .await
        .unwrap_or_default();
    Json(json!({ "ok": true, "characters": characters }))
}

pub async fn api_characters_upsert(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Response {
    let name = body.get("name").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    let sys = body.get("system_prompt").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let first = body.get("first_message").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let tags = body.get("tags").and_then(|v| v.as_str()).unwrap_or("").to_string();
    if name.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "Karakter adı gerekli." })),
        )
            .into_response();
    }
    if name.chars().count() > MAX_CHAR_NAME_CHARS
        || sys.chars().count() > MAX_CHAR_SYS_CHARS
        || first.chars().count() > MAX_CHAR_FIRST_CHARS
        || tags.chars().count() > MAX_CHAR_TAGS_CHARS
    {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "Karakter alanı uzunluk üst sınırını aşıyor." })),
        )
            .into_response();
    }
    let data_dir = state.paths.data_dir.clone();
    let res = tokio::task::spawn_blocking(move || CharacterStore::new(&data_dir).upsert(&name, &sys, &first, &tags))
        .await
        .unwrap_or_else(|e| Err(e.to_string()));
    match res {
        Ok(id) => Json(json!({ "ok": true, "id": id })).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "ok": false, "error": e }))).into_response(),
    }
}

pub async fn api_characters_delete(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<i64>,
) -> Response {
    if id <= 0 {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "Geçersiz karakter kimliği (id > 0 olmalı)." })),
        )
            .into_response();
    }
    let data_dir = state.paths.data_dir.clone();
    let res = tokio::task::spawn_blocking(move || CharacterStore::new(&data_dir).delete(id))
        .await
        .unwrap_or_else(|e| Err(e.to_string()));
    match res {
        Ok(removed) => Json(json!({ "ok": true, "removed": removed })).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "ok": false, "error": e }))).into_response(),
    }
}

pub async fn api_queue_list(
    State(state): State<Arc<AppState>>,
    AxumPath(sid): AxumPath<String>,
) -> Response {
    if !is_valid_queue_sid(&sid) {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "Geçersiz oturum kimliği (sid)." })),
        )
            .into_response();
    }
    let data_dir = state.paths.data_dir.clone();
    let items = tokio::task::spawn_blocking(move || {
        GenerationRunStore::new(&data_dir).list_queued(&sid)
    })
    .await
    .unwrap_or_default();
    Json(json!({ "ok": true, "items": items })).into_response()
}

pub async fn api_queue_enqueue(
    State(state): State<Arc<AppState>>,
    AxumPath(sid): AxumPath<String>,
    Json(body): Json<Value>,
) -> Response {
    if !is_valid_queue_sid(&sid) {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "Geçersiz oturum kimliği (sid)." })),
        )
            .into_response();
    }
    let content = body.get("content").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    if content.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "Kuyruk mesajı boş olamaz." })),
        )
            .into_response();
    }
    if content.chars().count() > MAX_QUEUE_CONTENT_CHARS {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "Kuyruk mesajı uzunluk üst sınırını aşıyor." })),
        )
            .into_response();
    }
    let data_dir = state.paths.data_dir.clone();
    let res = tokio::task::spawn_blocking(move || {
        let store = GenerationRunStore::new(&data_dir);
        let id = store.enqueue_prompt(&sid, &content)?;
        let item = store
            .list_queued(&sid)
            .into_iter()
            .find(|v| v.id == id)
            .and_then(|v| serde_json::to_value(v).ok())
            .unwrap_or_else(|| {
                json!({
                    "id": id,
                    "session_id": sid,
                    "content": content,
                    "status": "queued"
                })
            });
        Ok::<(i64, Value), String>((id, item))
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));
    match res {
        Ok((id, item)) => Json(json!({ "ok": true, "id": id, "item": item })).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "ok": false, "error": e }))).into_response(),
    }
}

pub async fn api_queue_pop(
    State(state): State<Arc<AppState>>,
    AxumPath(sid): AxumPath<String>,
) -> Response {
    if !is_valid_queue_sid(&sid) {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "Geçersiz oturum kimliği (sid)." })),
        )
            .into_response();
    }
    let data_dir = state.paths.data_dir.clone();
    let res = tokio::task::spawn_blocking(move || {
        GenerationRunStore::new(&data_dir).pop_prompt(&sid)
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));
    match res {
        Ok(Some(item)) => Json(json!({ "ok": true, "item": item })).into_response(),
        Ok(None) => Json(json!({ "ok": true, "item": Value::Null })).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "ok": false, "error": e, "item": Value::Null }))).into_response(),
    }
}

pub async fn api_queue_delete(
    State(state): State<Arc<AppState>>,
    AxumPath((sid, item_id)): AxumPath<(String, i64)>,
) -> Response {
    if !is_valid_queue_sid(&sid) || item_id <= 0 {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "Geçersiz oturum veya kuyruk öğesi kimliği." })),
        )
            .into_response();
    }
    let data_dir = state.paths.data_dir.clone();
    let res = tokio::task::spawn_blocking(move || {
        GenerationRunStore::new(&data_dir).mark_prompt_status_for_session(&sid, item_id, "cancelled")
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));
    match res {
        Ok(true) => Json(json!({ "ok": true, "id": item_id, "cancelled": true })).into_response(),
        Ok(false) => Json(json!({ "ok": false, "id": item_id, "cancelled": false, "error": "Kuyruk öğesi bu oturumda bulunamadı." })).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "ok": false, "error": e }))).into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rag_ingest_rejects_protected_sensitive_and_oversized_files() {
        let tmp = std::env::temp_dir().join(format!("minus_rag_ingest_guard_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();

        // 1) Korumalı sistem yolu engellenmeli
        assert!(validate_and_extract_rag_ingest_file("C:\\Windows\\win.ini", &tmp).is_err());

        // 2) Hassas dosya adları (.env, auth.json, *.key) engellenmeli
        let env_file = tmp.join(".env");
        std::fs::write(&env_file, "API_KEY=secret").unwrap();
        assert!(validate_and_extract_rag_ingest_file(&env_file.to_string_lossy(), &tmp).is_err());

        let auth_file = tmp.join("auth.json");
        std::fs::write(&auth_file, "{}").unwrap();
        assert!(validate_and_extract_rag_ingest_file(&auth_file.to_string_lossy(), &tmp).is_err());

        // 3) 8 MB üzeri düz metin dosyası engellenmeli
        let big_file = tmp.join("huge.txt");
        let f = std::fs::File::create(&big_file).unwrap();
        f.set_len(MAX_RAG_PLAIN_TEXT_BYTES + 1).unwrap();
        assert!(validate_and_extract_rag_ingest_file(&big_file.to_string_lossy(), &tmp).is_err());

        // 4) Normal küçük metin dosyası geçmeli
        let ok_file = tmp.join("notes.md");
        std::fs::write(&ok_file, "# Güvenli not").unwrap();
        let (ext, txt) = validate_and_extract_rag_ingest_file(&ok_file.to_string_lossy(), &tmp).unwrap();
        assert_eq!(ext, "md");
        assert!(txt.contains("Güvenli not"));

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn queue_sid_validation_rejects_traversal_and_oversized() {
        assert!(is_valid_queue_sid("sess_2026-01.a"));
        assert!(!is_valid_queue_sid(""));
        assert!(!is_valid_queue_sid("../etc/passwd"));
        assert!(!is_valid_queue_sid("a/b"));
        assert!(!is_valid_queue_sid(&"a".repeat(129)));
    }
}


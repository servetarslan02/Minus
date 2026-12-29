use axum::{
    extract::{Path as AxumPath, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use minus_agent::{AppState, GenerationRunStore};
use minus_core::now_ms;
use minus_memory::{CharacterStore, LibraryStore};
use minus_rag::{chunk_text_smart, extract_docx_text, extract_image_ocr_windows, extract_pdf_text_basic, fetch_embeddings_smart, index_conversation_archive_async, RagStore};
use serde_json::{json, Value};
use std::{path::PathBuf, sync::Arc};

pub async fn api_rag_archive_sessions(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Json<Value> {
    let limit = (body.get("limit").and_then(|v| v.as_u64()).unwrap_or(50) as usize).clamp(1, 500);
    let rag = RagStore::new(&state.paths.data_dir);
    Json(index_conversation_archive_async(&rag, &state.paths.session_db, limit, &state.http).await)
}

const MAX_RAG_PLAIN_TEXT_BYTES: u64 = 8 * 1024 * 1024;
const MAX_RAG_BINARY_DOC_BYTES: u64 = 32 * 1024 * 1024;

fn validate_rag_ingest_file_path(p: &std::path::Path) -> Result<String, String> {
    if crate::server::is_protected_windows_path(p) {
        return Err("Korumalı sistem yolundaki dosya indekslenemez.".to_string());
    }
    let fname = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
    if minus_rag::is_sensitive_filename(fname) {
        return Err(format!("Hassas sır/yapılandırma dosyası indekslenemez: {fname}"));
    }
    let meta = std::fs::symlink_metadata(p).map_err(|e| format!("Dosya okunamadı: {e}"))?;
    if meta.file_type().is_symlink() {
        return Err("Sembolik bağ (symlink) dosyaları indekslenemez.".to_string());
    }
    if !meta.is_file() {
        return Err("Belirtilen yol normal bir dosya değil.".to_string());
    }
    let ext = p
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
    Ok(ext)
}

pub async fn api_rag_ingest_file(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Json<Value> {
    let path_str = body.get("path").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    if path_str.is_empty() {
        return Json(json!({ "ok": false, "error": "Dosya yolu gerekli." }));
    }
    let p = PathBuf::from(&path_str);
    let p_check = p.clone();
    let ext = match tokio::task::spawn_blocking(move || validate_rag_ingest_file_path(&p_check))
        .await
        .unwrap_or_else(|e| Err(e.to_string()))
    {
        Ok(ext) => ext,
        Err(e) => return Json(json!({ "ok": false, "error": e })),
    };
    let ext_for_extract = ext.clone();
    let extracted = tokio::task::spawn_blocking(move || match ext_for_extract.as_str() {
        "docx" => extract_docx_text(&p),
        "pdf" => extract_pdf_text_basic(&p),
        "png" | "jpg" | "jpeg" | "bmp" | "webp" => extract_image_ocr_windows(&p),
        _ => std::fs::read_to_string(&p).map_err(|e| e.to_string()),
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));
    match extracted {
        Ok(text) => {
            let chunks = chunk_text_smart(&text, 900, 120);
            let (vecs, mode) = fetch_embeddings_smart(&state.http, &state.paths.data_dir, &chunks).await;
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

pub async fn api_library_add(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Response {
    let title = body.get("title").and_then(|v| v.as_str()).unwrap_or("Şablon").to_string();
    let cat = body.get("category").and_then(|v| v.as_str()).unwrap_or("genel").to_string();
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
) -> Json<Value> {
    let data_dir = state.paths.data_dir.clone();
    let items = tokio::task::spawn_blocking(move || {
        GenerationRunStore::new(&data_dir).list_queued(&sid)
    })
    .await
    .unwrap_or_default();
    Json(json!({ "ok": true, "items": items }))
}

pub async fn api_queue_enqueue(
    State(state): State<Arc<AppState>>,
    AxumPath(sid): AxumPath<String>,
    Json(body): Json<Value>,
) -> Json<Value> {
    let content = body.get("content").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    if content.is_empty() {
        return Json(json!({ "ok": false, "error": "Kuyruk mesajı boş olamaz." }));
    }
    let data_dir = state.paths.data_dir.clone();
    let res = tokio::task::spawn_blocking(move || {
        GenerationRunStore::new(&data_dir).enqueue_prompt(&sid, &content)
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));
    match res {
        Ok(id) => Json(json!({ "ok": true, "id": id })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

pub async fn api_queue_pop(
    State(state): State<Arc<AppState>>,
    AxumPath(sid): AxumPath<String>,
) -> Json<Value> {
    let data_dir = state.paths.data_dir.clone();
    let res = tokio::task::spawn_blocking(move || {
        GenerationRunStore::new(&data_dir).pop_prompt(&sid)
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));
    match res {
        Ok(Some(item)) => Json(json!({ "ok": true, "item": item })),
        Ok(None) => Json(json!({ "ok": true, "item": Value::Null })),
        Err(e) => Json(json!({ "ok": false, "error": e, "item": Value::Null })),
    }
}

pub async fn api_queue_delete(
    State(state): State<Arc<AppState>>,
    AxumPath((sid, item_id)): AxumPath<(String, i64)>,
) -> Json<Value> {
    let data_dir = state.paths.data_dir.clone();
    let res = tokio::task::spawn_blocking(move || {
        GenerationRunStore::new(&data_dir).mark_prompt_status_for_session(&sid, item_id, "cancelled")
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));
    match res {
        Ok(true) => Json(json!({ "ok": true, "id": item_id, "cancelled": true })),
        Ok(false) => Json(json!({ "ok": false, "id": item_id, "cancelled": false, "error": "Kuyruk öğesi bu oturumda bulunamadı." })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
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
        assert!(validate_rag_ingest_file_path(std::path::Path::new("C:\\Windows\\win.ini")).is_err());

        // 2) Hassas dosya adları (.env, auth.json, *.key) engellenmeli
        let env_file = tmp.join(".env");
        std::fs::write(&env_file, "API_KEY=secret").unwrap();
        assert!(validate_rag_ingest_file_path(&env_file).is_err());

        let auth_file = tmp.join("auth.json");
        std::fs::write(&auth_file, "{}").unwrap();
        assert!(validate_rag_ingest_file_path(&auth_file).is_err());

        // 3) 8 MB üzeri düz metin dosyası engellenmeli
        let big_file = tmp.join("huge.txt");
        let f = std::fs::File::create(&big_file).unwrap();
        f.set_len(MAX_RAG_PLAIN_TEXT_BYTES + 1).unwrap();
        assert!(validate_rag_ingest_file_path(&big_file).is_err());

        // 4) Normal küçük metin dosyası geçmeli
        let ok_file = tmp.join("notes.md");
        std::fs::write(&ok_file, "# Güvenli not").unwrap();
        assert_eq!(validate_rag_ingest_file_path(&ok_file).unwrap(), "md");

        let _ = std::fs::remove_dir_all(&tmp);
    }
}


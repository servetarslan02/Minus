use axum::{extract::{Path as AxumPath, State}, Json};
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

pub async fn api_rag_ingest_file(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Json<Value> {
    let path_str = body.get("path").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    if path_str.is_empty() {
        return Json(json!({ "ok": false, "error": "Dosya yolu gerekli." }));
    }
    let p = PathBuf::from(&path_str);
    let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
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
    let lib = LibraryStore::new(&state.paths.data_dir);
    Json(json!({ "ok": true, "templates": lib.list_templates() }))
}

pub async fn api_library_add(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Json<Value> {
    let title = body.get("title").and_then(|v| v.as_str()).unwrap_or("Şablon");
    let cat = body.get("category").and_then(|v| v.as_str()).unwrap_or("genel");
    let content = body.get("content").and_then(|v| v.as_str()).unwrap_or("");
    let lib = LibraryStore::new(&state.paths.data_dir);
    match lib.add_template(title, cat, content) {
        Ok(id) => Json(json!({ "ok": true, "id": id })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

pub async fn api_characters_list(State(state): State<Arc<AppState>>) -> Json<Value> {
    let store = CharacterStore::new(&state.paths.data_dir);
    Json(json!({ "ok": true, "characters": store.list() }))
}

pub async fn api_characters_upsert(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Json<Value> {
    let name = body.get("name").and_then(|v| v.as_str()).unwrap_or("").trim();
    let sys = body.get("system_prompt").and_then(|v| v.as_str()).unwrap_or("");
    let first = body.get("first_message").and_then(|v| v.as_str()).unwrap_or("");
    let tags = body.get("tags").and_then(|v| v.as_str()).unwrap_or("");
    if name.is_empty() {
        return Json(json!({ "ok": false, "error": "Karakter adı gerekli." }));
    }
    let store = CharacterStore::new(&state.paths.data_dir);
    match store.upsert(name, sys, first, tags) {
        Ok(id) => Json(json!({ "ok": true, "id": id })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

pub async fn api_queue_list(
    State(state): State<Arc<AppState>>,
    AxumPath(sid): AxumPath<String>,
) -> Json<Value> {
    let store = GenerationRunStore::new(&state.paths.data_dir);
    Json(json!({ "ok": true, "items": store.list_queued(&sid) }))
}

pub async fn api_queue_enqueue(
    State(state): State<Arc<AppState>>,
    AxumPath(sid): AxumPath<String>,
    Json(body): Json<Value>,
) -> Json<Value> {
    let content = body.get("content").and_then(|v| v.as_str()).unwrap_or("").trim();
    if content.is_empty() {
        return Json(json!({ "ok": false, "error": "Kuyruk mesajı boş olamaz." }));
    }
    let store = GenerationRunStore::new(&state.paths.data_dir);
    match store.enqueue_prompt(&sid, content) {
        Ok(id) => Json(json!({ "ok": true, "id": id })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

pub async fn api_queue_pop(
    State(state): State<Arc<AppState>>,
    AxumPath(sid): AxumPath<String>,
) -> Json<Value> {
    let store = GenerationRunStore::new(&state.paths.data_dir);
    let items = store.list_queued(&sid);
    if let Some(first) = items.into_iter().next() {
        let _ = store.mark_prompt_status(first.id, "done");
        Json(json!({ "ok": true, "item": first }))
    } else {
        Json(json!({ "ok": true, "item": Value::Null }))
    }
}

pub async fn api_queue_delete(
    State(state): State<Arc<AppState>>,
    AxumPath((_sid, item_id)): AxumPath<(String, i64)>,
) -> Json<Value> {
    let store = GenerationRunStore::new(&state.paths.data_dir);
    match store.mark_prompt_status(item_id, "cancelled") {
        Ok(()) => Json(json!({ "ok": true, "id": item_id, "cancelled": true })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}


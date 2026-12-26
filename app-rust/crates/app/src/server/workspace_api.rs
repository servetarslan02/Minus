use super::*;
pub(super) async fn api_memory_global_summary(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Response {
    let content = body.get("content").and_then(|v| v.as_str()).unwrap_or("");
    if content.trim().is_empty() {
        return (StatusCode::BAD_REQUEST, Json(json!({ "ok": false, "error": "content boş" }))).into_response();
    }
    match save_global_summary(&state.paths.memory_db, content) {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "ok": false, "error": e }))).into_response(),
    }
}

pub(super) async fn api_file_read(
    State(state): State<Arc<AppState>>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let rel = q.get("path").map(|s| s.as_str()).unwrap_or("").trim();
    if rel.is_empty() {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "path gerekli" }))).into_response();
    }
    match read_text_file_safe(&state.paths.root, rel) {
        Ok(content) => Json(json!({ "ok": true, "path": rel, "content": content })).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "ok": false, "error": e }))).into_response(),
    }
}

pub(super) async fn api_local_image(
    State(state): State<Arc<AppState>>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let raw = q.get("path").map(|s| s.as_str()).unwrap_or("").trim();
    if raw.is_empty() {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "path gerekli" }))).into_response();
    }
    let cleaned = if let Some(rest) = raw.strip_prefix("file:") {
        rest.trim_start_matches('/')
    } else {
        raw
    };
    let candidate = std::path::PathBuf::from(cleaned);
    let resolved = if candidate.is_absolute() {
        candidate
    } else {
        state.paths.root.join(candidate)
    };
    let Ok(canon) = std::fs::canonicalize(&resolved) else {
        return (StatusCode::NOT_FOUND, Json(json!({ "error": "görsel bulunamadı" }))).into_response();
    };
    if is_protected_windows_path(&canon) {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "korumalı sistem dizininden görsel okunamaz" })),
        )
            .into_response();
    }
    let ext = canon
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    let mime = match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "svg" => "image/svg+xml",
        "bmp" => "image/bmp",
        "ico" => "image/x-icon",
        _ => {
            return (
                StatusCode::FORBIDDEN,
                Json(json!({ "error": "yalnızca görsel dosyaları önizlenebilir" })),
            )
                .into_response();
        }
    };
    const MAX_IMG_BYTES: u64 = 25 * 1024 * 1024;
    if let Ok(meta) = std::fs::metadata(&canon) {
        if meta.len() > MAX_IMG_BYTES {
            return (StatusCode::PAYLOAD_TOO_LARGE, Json(json!({ "error": "görsel 25 MB sınırını aşıyor" }))).into_response();
        }
    }
    match tokio::fs::read(&canon).await {
        Ok(bytes) => (
            StatusCode::OK,
            [
                (header::CONTENT_TYPE, mime),
                (header::CACHE_CONTROL, "no-cache"),
            ],
            bytes,
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": format!("görsel okunamadı: {e}") })),
        )
            .into_response(),
    }
}

pub(super) async fn api_local_media(
    State(state): State<Arc<AppState>>,
    headers: axum::http::HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    use tokio::io::{AsyncReadExt, AsyncSeekExt};

    let raw = q.get("path").map(|s| s.as_str()).unwrap_or("").trim();
    if raw.is_empty() {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "path gerekli" }))).into_response();
    }
    let cleaned = if let Some(rest) = raw.strip_prefix("file:") {
        rest.trim_start_matches('/')
    } else {
        raw
    };
    let candidate = std::path::PathBuf::from(cleaned);
    let resolved = if candidate.is_absolute() {
        candidate
    } else {
        state.paths.root.join(candidate)
    };
    let Ok(canon) = std::fs::canonicalize(&resolved) else {
        return (StatusCode::NOT_FOUND, Json(json!({ "error": "medya dosyası bulunamadı" }))).into_response();
    };
    if is_protected_windows_path(&canon) {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "korumalı sistem dizininden dosya okunamaz" })),
        )
            .into_response();
    }
    let ext = canon
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    let mime = match ext.as_str() {
        "glb" => "model/gltf-binary",
        "gltf" => "model/gltf+json",
        "fbx" => "application/octet-stream",
        "obj" => "text/plain; charset=utf-8",
        "stl" => "model/stl",
        "wav" => "audio/wav",
        "mp3" => "audio/mpeg",
        "ogg" => "audio/ogg",
        "m4a" => "audio/mp4",
        "flac" => "audio/flac",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "pdf" => "application/pdf",
        "csv" => "text/csv; charset=utf-8",
        "json" => "application/json; charset=utf-8",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "svg" => "image/svg+xml",
        "bmp" => "image/bmp",
        "ico" => "image/x-icon",
        _ => {
            return (
                StatusCode::FORBIDDEN,
                Json(json!({ "error": format!("desteklenmeyen medya uzantısı: .{ext}") })),
            )
                .into_response();
        }
    };
    const MAX_MEDIA_BYTES: u64 = 250 * 1024 * 1024;
    let Ok(meta) = tokio::fs::metadata(&canon).await else {
        return (StatusCode::NOT_FOUND, Json(json!({ "error": "dosya bilgisi okunamadı" }))).into_response();
    };
    let total_len = meta.len();
    if total_len > MAX_MEDIA_BYTES {
        return (StatusCode::PAYLOAD_TOO_LARGE, Json(json!({ "error": "medya 250 MB sınırını aşıyor" }))).into_response();
    }

    if let Some(range_val) = headers.get(header::RANGE).and_then(|v| v.to_str().ok()) {
        if let Some(spec) = range_val.strip_prefix("bytes=") {
            let mut parts = spec.splitn(2, '-');
            let start_s = parts.next().unwrap_or("").trim();
            let end_s = parts.next().unwrap_or("").trim();
            let start: u64 = start_s.parse().unwrap_or(0);
            let max_chunk: u64 = 4 * 1024 * 1024;
            let end: u64 = if end_s.is_empty() {
                start.saturating_add(max_chunk - 1).min(total_len.saturating_sub(1))
            } else {
                end_s.parse::<u64>().unwrap_or(total_len.saturating_sub(1)).min(total_len.saturating_sub(1))
            };
            if start < total_len && start <= end {
                let len = (end - start + 1) as usize;
                if let Ok(mut f) = tokio::fs::File::open(&canon).await {
                    if f.seek(std::io::SeekFrom::Start(start)).await.is_ok() {
                        let mut buf = vec![0u8; len];
                        if f.read_exact(&mut buf).await.is_ok() {
                            return (
                                StatusCode::PARTIAL_CONTENT,
                                [
                                    (header::CONTENT_TYPE, mime.to_string()),
                                    (header::ACCEPT_RANGES, "bytes".to_string()),
                                    (header::CONTENT_RANGE, format!("bytes {start}-{end}/{total_len}")),
                                    (header::CONTENT_LENGTH, len.to_string()),
                                    (header::CACHE_CONTROL, "no-cache".to_string()),
                                ],
                                buf,
                            )
                                .into_response();
                        }
                    }
                }
            }
        }
    }

    match tokio::fs::read(&canon).await {
        Ok(bytes) => (
            StatusCode::OK,
            [
                (header::CONTENT_TYPE, mime.to_string()),
                (header::ACCEPT_RANGES, "bytes".to_string()),
                (header::CONTENT_DISPOSITION, "inline".to_string()),
                (header::CACHE_CONTROL, "no-cache".to_string()),
            ],
            bytes,
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": format!("medya okunamadı: {e}") })),
        )
            .into_response(),
    }
}

pub(super) async fn api_reveal_file(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Response {
    let raw = body.get("path").and_then(|v| v.as_str()).unwrap_or("").trim();
    if raw.is_empty() {
        return (StatusCode::BAD_REQUEST, Json(json!({ "ok": false, "error": "path gerekli" }))).into_response();
    }
    let cleaned = raw.strip_prefix("file:").map(|s| s.trim_start_matches('/')).unwrap_or(raw);
    let candidate = std::path::PathBuf::from(cleaned);
    let resolved = if candidate.is_absolute() {
        candidate
    } else {
        state.paths.root.join(candidate)
    };
    let Ok(canon) = std::fs::canonicalize(&resolved) else {
        return (StatusCode::NOT_FOUND, Json(json!({ "ok": false, "error": "dosya bulunamadı" }))).into_response();
    };
    if is_protected_windows_path(&canon) {
        return (StatusCode::FORBIDDEN, Json(json!({ "ok": false, "error": "korumalı sistem dizini" }))).into_response();
    }
    let display = canon.display().to_string();
    let clean_win = display.strip_prefix(r"\\?\").unwrap_or(&display).to_string();
    #[cfg(windows)]
    {
        let mut cmd = Command::new("explorer.exe");
        cmd.arg(format!("/select,\"{clean_win}\""));
        match cmd.spawn() {
            Ok(_) => return Json(json!({ "ok": true, "path": clean_win })).into_response(),
            Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "ok": false, "error": e.to_string() }))).into_response(),
        }
    }
    #[cfg(not(windows))]
    Json(json!({ "ok": true, "path": clean_win })).into_response()
}

pub(super) async fn api_upload_drop(
    Json(body): Json<Value>,
) -> Response {
    let raw_name = body.get("filename").and_then(|v| v.as_str()).unwrap_or("dosya.bin").trim();
    let b64_raw = body.get("content_base64").and_then(|v| v.as_str()).unwrap_or("").trim();
    if b64_raw.is_empty() {
        return (StatusCode::BAD_REQUEST, Json(json!({ "ok": false, "error": "content_base64 boş" }))).into_response();
    }
    let b64_clean = b64_raw.split_once(',').map(|(_, d)| d).unwrap_or(b64_raw);
    let Ok(bytes) = crate::v4::extras::decode_base64_simple(b64_clean) else {
        return (StatusCode::BAD_REQUEST, Json(json!({ "ok": false, "error": "geçersiz base64" }))).into_response();
    };
    if bytes.len() > 100 * 1024 * 1024 {
        return (StatusCode::PAYLOAD_TOO_LARGE, Json(json!({ "ok": false, "error": "dosya 100 MB sınırını aşıyor" }))).into_response();
    }
    let safe_name: String = std::path::Path::new(raw_name)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("dosya.bin")
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') { c } else { '_' })
        .collect();
    let drop_dir = std::env::temp_dir().join("minus").join("drops");
    if let Err(e) = std::fs::create_dir_all(&drop_dir) {
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "ok": false, "error": e.to_string() }))).into_response();
    }
    let ts = now_ms();
    let out_name = format!("{ts}_{safe_name}");
    let out_path = drop_dir.join(&out_name);
    if let Err(e) = tokio::fs::write(&out_path, &bytes).await {
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "ok": false, "error": e.to_string() }))).into_response();
    }
    let ext = out_path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    Json(json!({
        "ok": true,
        "path": out_path.display().to_string(),
        "filename": safe_name,
        "ext": ext,
        "size": bytes.len()
    }))
    .into_response()
}

pub(super) async fn api_file_write(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Response {
    let rel = body.get("path").and_then(|v| v.as_str()).unwrap_or("").trim();
    let content = body.get("content").and_then(|v| v.as_str()).unwrap_or("");
    if rel.is_empty() {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "path gerekli" }))).into_response();
    }
    let syntax_warning = hooks::validate_file_syntax(rel, content);
    if let Some(target) = safe_resolve_under(&state.paths.root, rel) {
        let _ = crate::v4::system::global_file_history().snapshot_before_edit(&target);
    }
    match write_text_file_safe(&state.paths.root, rel, content) {
        Ok(()) => Json(json!({ "ok": true, "path": rel, "syntax_warning": syntax_warning })).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "ok": false, "error": e }))).into_response(),
    }
}

pub(super) async fn api_notes_list(State(state): State<Arc<AppState>>) -> Json<Value> {
    let dir = state.paths.notes_dir.clone();
    let notes = tokio::task::spawn_blocking(move || list_notes(&dir))
        .await
        .unwrap_or_default();
    Json(json!({ "notes": notes }))
}

pub(super) async fn api_notes_get(
    State(state): State<Arc<AppState>>,
    AxumPath(name): AxumPath<String>,
) -> Response {
    match read_note(&state.paths.notes_dir, &name) {
        Ok(content) => Json(json!({ "name": name, "content": content })).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
    }
}

pub(super) async fn api_notes_save(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Response {
    let raw_name = body.get("name").and_then(|v| v.as_str()).unwrap_or("");
    let content = body.get("content").and_then(|v| v.as_str()).unwrap_or("");
    match save_note(&state.paths.notes_dir, raw_name, content) {
        Ok(name) => Json(json!({ "ok": true, "name": name })).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
    }
}

pub(super) fn session_todos_path(state: &AppState, session_id: Option<&str>) -> PathBuf {
    let raw = session_id.unwrap_or("").trim();
    let clean: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(80)
        .collect();
    if clean.is_empty() {
        return state.paths.todos_json.clone();
    }
    state
        .paths
        .data_dir
        .join("veri")
        .join("session-todos")
        .join(format!("{clean}.json"))
}

pub(super) async fn api_todos(
    State(state): State<Arc<AppState>>,
    Query(q): Query<HashMap<String, String>>,
) -> Json<Value> {
    let sid = q.get("session_id").map(|s| s.trim()).filter(|s| !s.is_empty());
    if let Some(sid_str) = sid {
        let p = session_todos_path(&state, Some(sid_str));
        let t1 = tokio::task::spawn_blocking(move || todos::load_todos(&p))
            .await
            .unwrap_or_default();
        return Json(json!({ "session_id": sid_str, "todos": t1, "web_todos": [] }));
    }
    let p1 = state.paths.todos_json.clone();
    let p2 = state.paths.web_todos_json.clone();
    let (t1, t2) = tokio::task::spawn_blocking(move || (todos::load_todos(&p1), todos::load_todos(&p2)))
        .await
        .unwrap_or_default();
    Json(json!({ "todos": t1, "web_todos": t2 }))
}

pub(super) async fn api_todos_add(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Response {
    let aciklama = body.get("aciklama").and_then(|v| v.as_str()).unwrap_or("").trim();
    if aciklama.is_empty() {
        return (StatusCode::BAD_REQUEST, Json(json!({ "ok": false, "error": "aciklama gerekli" }))).into_response();
    }
    let sid = body.get("session_id").and_then(|v| v.as_str());
    let path = session_todos_path(&state, sid);
    match todos::add_todo(&path, aciklama) {
        Ok(item) => Json(json!({ "ok": true, "item": item })).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "ok": false, "error": e }))).into_response(),
    }
}

pub(super) async fn api_todos_update(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Response {
    let id = body.get("id").and_then(|v| v.as_str()).unwrap_or("").trim();
    let durum = body.get("durum").and_then(|v| v.as_str()).unwrap_or("").trim();
    if id.is_empty() || durum.is_empty() {
        return (StatusCode::BAD_REQUEST, Json(json!({ "ok": false, "error": "id ve durum gerekli" }))).into_response();
    }
    let sid = body.get("session_id").and_then(|v| v.as_str());
    let path = session_todos_path(&state, sid);
    match todos::update_todo_status(&path, id, durum) {
        Ok(true) => Json(json!({ "ok": true, "id": id, "durum": todos::normalize_status(durum), "source": "todos" })).into_response(),
        Ok(false) => match todos::update_todo_status(&state.paths.web_todos_json, id, durum) {
            Ok(found) => Json(json!({ "ok": found, "id": id, "durum": todos::normalize_status(durum), "source": "web_todos" })).into_response(),
            Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "ok": false, "error": e }))).into_response(),
        },
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "ok": false, "error": e }))).into_response(),
    }
}

pub(super) async fn api_todos_delete(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Response {
    let id = body.get("id").and_then(|v| v.as_str()).unwrap_or("").trim();
    if id.is_empty() {
        return (StatusCode::BAD_REQUEST, Json(json!({ "ok": false, "error": "id gerekli" }))).into_response();
    }
    let sid = body.get("session_id").and_then(|v| v.as_str());
    let path = session_todos_path(&state, sid);
    match todos::delete_todo(&path, id) {
        Ok(true) => Json(json!({ "ok": true, "id": id })).into_response(),
        Ok(false) => match todos::delete_todo(&state.paths.web_todos_json, id) {
            Ok(found) => Json(json!({ "ok": found, "id": id })).into_response(),
            Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "ok": false, "error": e }))).into_response(),
        },
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "ok": false, "error": e }))).into_response(),
    }
}

pub(super) async fn api_todos_clear(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Response {
    let only_completed = body.get("only_completed").and_then(|v| v.as_bool()).unwrap_or(true);
    let sid = body.get("session_id").and_then(|v| v.as_str());
    let path = session_todos_path(&state, sid);
    let r1 = todos::clear_todos(&path, only_completed).unwrap_or(0);
    let r2 = if sid.is_none() {
        todos::clear_todos(&state.paths.web_todos_json, only_completed).unwrap_or(0)
    } else {
        0
    };
    Json(json!({ "ok": true, "removed": r1 + r2 })).into_response()
}


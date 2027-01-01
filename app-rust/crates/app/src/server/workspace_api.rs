use super::*;
use bytes::Bytes;

fn is_sensitive_filename(path: &Path) -> bool {
    let fname = path
        .file_name()
        .and_then(|n| n.to_str())
        .map(|s| s.trim_end_matches(['.', ' ']).to_ascii_lowercase())
        .unwrap_or_default();
    fname == ".env"
        || fname.starts_with(".env.")
        || fname.ends_with(".pem")
        || fname.ends_with(".key")
        || fname.ends_with(".pfx")
        || fname.ends_with(".p12")
        || fname.ends_with(".kdbx")
        || matches!(
            fname.as_str(),
            ".npmrc"
                | ".netrc"
                | ".git-credentials"
                | "id_rsa"
                | "id_ed25519"
                | "auth.json"
                | "cloud-providers.json"
                | "embed-config.json"
                | "minus-memory.db"
                | "web-session.db"
                | "session.db"
        )
}

fn is_under_allowed_workspace_roots(canon: &Path, root: &Path) -> bool {
    if let Ok(canon_root) = std::fs::canonicalize(root)
        && canon.starts_with(&canon_root)
    {
        return true;
    }
    let drops = minus_core::minus_temp_dir().join("drops");
    if let Ok(canon_drops) = std::fs::canonicalize(&drops)
        && canon.starts_with(&canon_drops)
    {
        return true;
    }
    false
}

/// Yolu izinli bir köke ve onun altındaki göreli parçaya ayırır; göreli yollar çalışma alanına aittir.
/// İzinli kökler dışında kalan ya da var olmayan mutlak yollar için `None` döner.
fn split_allowed_path(raw: &str, root: &Path) -> Option<(PathBuf, String)> {
    let cleaned = raw.strip_prefix("file:").map_or(raw, |s| s.trim_start_matches('/'));
    if !Path::new(cleaned).is_absolute() {
        return Some((root.to_path_buf(), cleaned.to_string()));
    }
    let canon = std::fs::canonicalize(cleaned).ok()?;
    [root.to_path_buf(), minus_core::minus_temp_dir().join("drops")]
        .iter()
        .filter_map(|base| std::fs::canonicalize(base).ok())
        .find_map(|base| {
            let inner = canon.strip_prefix(&base).ok()?.to_str()?.to_string();
            Some((base, inner))
        })
}

fn has_symlink_component(path: &Path, stop_at: Option<&Path>) -> bool {
    let mut cur = path;
    loop {
        if let Ok(meta) = std::fs::symlink_metadata(cur)
            && meta.file_type().is_symlink()
        {
            return true;
        }
        if stop_at.is_some_and(|s| cur == s) {
            break;
        }
        match cur.parent() {
            Some(p) if p != cur => cur = p,
            _ => break,
        }
    }
    false
}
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
    let Some((base, inner)) = split_allowed_path(rel, &state.paths.root) else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "çalışma alanı dışından dosya okunamaz" })),
        )
            .into_response();
    };
    if is_sensitive_filename(Path::new(&inner)) {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "ok": false, "error": "gizli bilgi içeren dosya okunamaz" })),
        )
            .into_response();
    }
    match read_text_file_safe(&base, &inner) {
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
    if is_protected_windows_path(&resolved) || is_sensitive_filename(&resolved) {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "korumalı sistem dizininden görsel okunamaz" })),
        )
            .into_response();
    }
    if has_symlink_component(&resolved, Some(&state.paths.root)) {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "sembolik bağ (symlink) üzerinden görsel okunamaz" })),
        )
            .into_response();
    }
    let Ok(canon) = std::fs::canonicalize(&resolved) else {
        return (StatusCode::NOT_FOUND, Json(json!({ "error": "görsel bulunamadı" }))).into_response();
    };
    if !is_under_allowed_workspace_roots(&canon, &state.paths.root)
        || is_protected_windows_path(&canon)
        || is_sensitive_filename(&canon)
    {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "çalışma alanı dışından veya korumalı dizinden görsel okunamaz" })),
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
    if let Ok(meta) = std::fs::metadata(&canon)
        && meta.len() > MAX_IMG_BYTES {
            return (StatusCode::PAYLOAD_TOO_LARGE, Json(json!({ "error": "görsel 25 MB sınırını aşıyor" }))).into_response();
        }
    let csp = if ext == "svg" {
        "default-src 'none'; sandbox"
    } else {
        "default-src 'none'"
    };
    match tokio::fs::read(&canon).await {
        Ok(bytes) => (
            StatusCode::OK,
            [
                (header::CONTENT_TYPE, mime),
                (header::CACHE_CONTROL, "no-cache"),
                (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
                (header::CONTENT_SECURITY_POLICY, csp),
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
    if is_protected_windows_path(&resolved) || is_sensitive_filename(&resolved) {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "korumalı sistem dizininden dosya okunamaz" })),
        )
            .into_response();
    }
    if has_symlink_component(&resolved, Some(&state.paths.root)) {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "sembolik bağ (symlink) üzerinden medya okunamaz" })),
        )
            .into_response();
    }
    let Ok(canon) = std::fs::canonicalize(&resolved) else {
        return (StatusCode::NOT_FOUND, Json(json!({ "error": "medya dosyası bulunamadı" }))).into_response();
    };
    if !is_under_allowed_workspace_roots(&canon, &state.paths.root)
        || is_protected_windows_path(&canon)
        || is_sensitive_filename(&canon)
    {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "çalışma alanı dışından veya korumalı dizinden medya okunamaz" })),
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
    const MAX_MEDIA_BYTES: u64 = 2 * 1024 * 1024 * 1024;
    let Ok(meta) = tokio::fs::metadata(&canon).await else {
        return (StatusCode::NOT_FOUND, Json(json!({ "error": "dosya bilgisi okunamadı" }))).into_response();
    };
    let total_len = meta.len();
    if total_len > MAX_MEDIA_BYTES {
        return (StatusCode::PAYLOAD_TOO_LARGE, Json(json!({ "error": "medya 2 GB sınırını aşıyor" }))).into_response();
    }

    if total_len > 0
        && let Some(range_val) = headers.get(header::RANGE).and_then(|v| v.to_str().ok())
            && let Some(spec) = range_val.strip_prefix("bytes=") {
                let first_range = spec.split(',').next().unwrap_or("").trim();
                let mut parts = first_range.splitn(2, '-');
                let start_s = parts.next().unwrap_or("").trim();
                let end_s = parts.next().unwrap_or("").trim();
                let parsed_start: Option<u64> = if start_s.is_empty() {
                    None
                } else {
                    start_s.parse().ok()
                };
                if let Some(start) = parsed_start {
                    let max_chunk: u64 = 4 * 1024 * 1024;
                    let max_end = start
                        .saturating_add(max_chunk - 1)
                        .min(total_len.saturating_sub(1));
                    let end: u64 = if end_s.is_empty() {
                        max_end
                    } else if let Ok(req_end) = end_s.parse::<u64>() {
                        req_end.min(max_end)
                    } else {
                        max_end
                    };
                    if start < total_len && start <= end {
                        let len = (end - start + 1) as usize;
                        if let Ok(mut f) = tokio::fs::File::open(&canon).await
                            && f.seek(std::io::SeekFrom::Start(start)).await.is_ok() {
                                let mut buf = vec![0u8; len];
                                if f.read_exact(&mut buf).await.is_ok() {
                                    let media_csp = if ext == "svg" {
                                        "default-src 'none'; sandbox"
                                    } else {
                                        "default-src 'self'"
                                    };
                                    return (
                                        StatusCode::PARTIAL_CONTENT,
                                        [
                                            (header::CONTENT_TYPE, mime.to_string()),
                                            (header::ACCEPT_RANGES, "bytes".to_string()),
                                            (header::CONTENT_RANGE, format!("bytes {start}-{end}/{total_len}")),
                                            (header::CONTENT_LENGTH, len.to_string()),
                                            (header::CACHE_CONTROL, "no-cache".to_string()),
                                            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
                                            (header::CONTENT_SECURITY_POLICY, media_csp.to_string()),
                                        ],
                                        buf,
                                    )
                                        .into_response();
                                }
                            }
                    } else if start >= total_len {
                        return (
                            StatusCode::RANGE_NOT_SATISFIABLE,
                            [(header::CONTENT_RANGE, format!("bytes */{total_len}"))],
                        )
                            .into_response();
                    }
                }
            }

    match tokio::fs::File::open(&canon).await {
        Ok(file) => {
            let stream = futures_util::stream::unfold(Some(file), |state| async move {
                let mut f = state?;
                let mut buf = vec![0u8; 256 * 1024];
                match f.read(&mut buf).await {
                    Ok(0) => None,
                    Ok(n) => {
                        buf.truncate(n);
                        Some((Ok::<Bytes, std::io::Error>(Bytes::from(buf)), Some(f)))
                    }
                    Err(e) => Some((Err(e), None)),
                }
            });
            let media_csp = if ext == "svg" {
                "default-src 'none'; sandbox"
            } else {
                "default-src 'self'"
            };
            (
                StatusCode::OK,
                [
                    (header::CONTENT_TYPE, mime.to_string()),
                    (header::ACCEPT_RANGES, "bytes".to_string()),
                    (header::CONTENT_LENGTH, total_len.to_string()),
                    (header::CONTENT_DISPOSITION, "inline".to_string()),
                    (header::CACHE_CONTROL, "no-cache".to_string()),
                    (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
                    (header::CONTENT_SECURITY_POLICY, media_csp.to_string()),
                ],
                axum::body::Body::from_stream(stream),
            )
                .into_response()
        }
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
    if is_protected_windows_path(&resolved) || has_symlink_component(&resolved, Some(&state.paths.root)) {
        return (StatusCode::FORBIDDEN, Json(json!({ "ok": false, "error": "korumalı veya symlink yolu" }))).into_response();
    }
    let Ok(canon) = std::fs::canonicalize(&resolved) else {
        return (StatusCode::NOT_FOUND, Json(json!({ "ok": false, "error": "dosya bulunamadı" }))).into_response();
    };
    if !is_under_allowed_workspace_roots(&canon, &state.paths.root) || is_protected_windows_path(&canon) {
        return (StatusCode::FORBIDDEN, Json(json!({ "ok": false, "error": "çalışma alanı dışı veya korumalı sistem dizini" }))).into_response();
    }
    let display = canon.display().to_string();
    let clean_win = display.strip_prefix(r"\\?\").unwrap_or(&display).to_string();
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let mut cmd = Command::new("explorer.exe");
        if canon.is_dir() {
            cmd.arg(&clean_win);
        } else {
            // Rust'un Command::arg'ı iç tırnakları \" olarak kaçırdığı için explorer.exe /select, bozulur;
            // raw_arg doğrudan Windows'un beklediği /select,"C:\yol\dosya.glb" sözdizimini iletir.
            let safe_win = clean_win.replace('"', "");
            cmd.raw_arg(format!("/select,\"{safe_win}\""));
        }
        match cmd.spawn() {
            Ok(_) => Json(json!({ "ok": true, "path": clean_win })).into_response(),
            Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "ok": false, "error": e.to_string() }))).into_response(),
        }
    }
    #[cfg(not(windows))]
    Json(json!({ "ok": true, "path": clean_win })).into_response()
}

pub(super) async fn api_upload_drop(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Response {
    use std::sync::atomic::{AtomicU64, Ordering};
    static DROP_SEQ: AtomicU64 = AtomicU64::new(1);

    let raw_name = body
        .get("filename")
        .and_then(|v| v.as_str())
        .unwrap_or("dosya.bin")
        .trim()
        .to_string();
    let b64_raw = body
        .get("content_base64")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let session_id = body
        .get("session_id")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    if b64_raw.is_empty() {
        return (StatusCode::BAD_REQUEST, Json(json!({ "ok": false, "error": "content_base64 boş" }))).into_response();
    }
    let root = state.paths.root.clone();
    let res = tokio::task::spawn_blocking(move || -> Result<(StatusCode, Value), (StatusCode, String)> {
        let b64_clean = b64_raw.split_once(',').map(|(_, d)| d).unwrap_or(&b64_raw);
        if b64_clean.len() > 140 * 1024 * 1024 {
            return Err((StatusCode::PAYLOAD_TOO_LARGE, "dosya 100 MB sınırını aşıyor".to_string()));
        }
        // `decode_base64_simple` 32 MB'ta durur; buradaki sınır 100 MB.
        let bytes = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, b64_clean)
            .map_err(|_| (StatusCode::BAD_REQUEST, "geçersiz base64".to_string()))?;
        if bytes.len() > 100 * 1024 * 1024 {
            return Err((StatusCode::PAYLOAD_TOO_LARGE, "dosya 100 MB sınırını aşıyor".to_string()));
        }
        let mut safe_name: String = std::path::Path::new(&raw_name)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("dosya.bin")
            .chars()
            .map(|c| match c {
                'ç' => 'c',
                'Ç' => 'C',
                'ğ' => 'g',
                'Ğ' => 'G',
                'ı' => 'i',
                'İ' => 'I',
                'ö' => 'o',
                'Ö' => 'O',
                'ş' => 's',
                'Ş' => 'S',
                'ü' => 'u',
                'Ü' => 'U',
                c if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') => c,
                _ => '_',
            })
            .collect();
        // Uzun adın ortası kısalır: uzantı giderse dosya türü tanınmaz.
        if safe_name.len() > 120 {
            safe_name = format!("{}{}", &safe_name[..90], &safe_name[safe_name.len() - 30..]);
        }
        if safe_name.trim_matches('.').is_empty() {
            safe_name = "dosya.bin".to_string();
        }
        let drop_dir = if let Some(ref sid) = session_id
            && let Some(sb) = session_sandbox_dir(&root, sid)
        {
            sb.join(tools_fs::sandbox_category_for_file(&safe_name))
        } else {
            minus_core::minus_temp_dir().join("drops")
        };
        std::fs::create_dir_all(&drop_dir)
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        let ts = now_ms();
        let seq = DROP_SEQ.fetch_add(1, Ordering::Relaxed);
        let out_name = format!("{ts}_{seq}_{safe_name}");
        let out_path = drop_dir.join(&out_name);
        if let Ok(meta) = std::fs::symlink_metadata(&out_path)
            && meta.file_type().is_symlink()
        {
            return Err((StatusCode::FORBIDDEN, "symlink üzerine yazılamaz".to_string()));
        }
        {
            use std::io::Write as _;
            let mut f = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&out_path)
                .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
            f.write_all(&bytes)
                .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
            f.sync_all()
                .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        }
        let ext = out_path
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        Ok((
            StatusCode::OK,
            json!({
                "ok": true,
                "path": out_path.display().to_string(),
                "filename": safe_name,
                "ext": ext,
                "size": bytes.len()
            }),
        ))
    })
    .await;

    match res {
        Ok(Ok((status, val))) => (status, Json(val)).into_response(),
        Ok(Err((status, err))) => (status, Json(json!({ "ok": false, "error": err }))).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "ok": false, "error": e.to_string() }))).into_response(),
    }
}

pub(super) async fn api_undo_revert_files(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Response {
    let paths: Vec<String> = body
        .get("paths")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(|s| s.trim().to_string()))
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default();
    if paths.is_empty() {
        return (StatusCode::BAD_REQUEST, Json(json!({ "ok": false, "error": "Geri alınacak dosya listesi boş." }))).into_response();
    }
    let since: HashMap<String, u64> = body.get("since").cloned().and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();
    let root = state.paths.root.clone();
    let (reverted, errors) = tokio::task::spawn_blocking(move || {
        let mut reverted = Vec::new();
        let mut errors = Vec::new();
        for p in paths {
            let raw_pb = PathBuf::from(&p);
            let pb = if raw_pb.is_absolute() { raw_pb } else { root.join(raw_pb) };
            if is_protected_windows_path(&pb) {
                errors.push(format!("{p}: korumalı sistem yolu"));
                continue;
            }
            let history = crate::v4::system::global_file_history();
            let undone = match since.get(&p) {
                Some(&version) => history.undo_to(&pb, version),
                None => history.undo_last_turn(&pb),
            };
            match undone {
                Ok(true) => reverted.push(p),
                Ok(false) => errors.push(format!("{p}: geri alınacak snapshot yok")),
                Err(e) => errors.push(format!("{p}: {e}")),
            }
        }
        (reverted, errors)
    })
    .await
    .unwrap_or_else(|e| (Vec::new(), vec![e.to_string()]));
    Json(json!({
        "ok": !reverted.is_empty(),
        "error": if reverted.is_empty() { errors.join("\n") } else { String::new() },
        "reverted": reverted,
        "errors": errors
    }))
    .into_response()
}

pub(super) async fn api_file_history_diff(
    State(state): State<Arc<AppState>>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let raw_path = q.get("path").map(|s| s.trim()).unwrap_or("").to_string();
    if raw_path.is_empty() {
        return (StatusCode::BAD_REQUEST, Json(json!({ "ok": false, "error": "path gerekli" }))).into_response();
    }
    let raw_pb = PathBuf::from(&raw_path);
    let pb = if raw_pb.is_absolute() {
        raw_pb
    } else {
        state.paths.root.join(raw_pb)
    };
    if is_protected_windows_path(&pb) {
        return (StatusCode::FORBIDDEN, Json(json!({ "ok": false, "error": "Korumalı sistem yolu" }))).into_response();
    }
    let since = q.get("since").and_then(|s| s.parse::<u64>().ok());
    let root = state.paths.root.clone();
    let diff_res = tokio::task::spawn_blocking(move || -> Result<Value, (StatusCode, String)> {
        let as_text = |bytes: Vec<u8>| tools_fs::TextEncoding::decode(&bytes).map(|(text, _)| text);
        let history = crate::v4::system::global_file_history();
        let before = since.and_then(|v| history.content_at(&pb, v)).or_else(|| history.before_last_turn(&pb)).and_then(as_text);
        let in_workspace = std::fs::canonicalize(&root)
            .ok()
            .zip(std::fs::canonicalize(&pb).ok())
            .is_some_and(|(r, p)| p.starts_with(&r));
        if before.is_none() && !in_workspace {
            return Err((
                StatusCode::FORBIDDEN,
                "Dosya geçmişinde kaydı bulunmayan çalışma klasörü dışı dosya okunamaz.".to_string(),
            ));
        }
        let after = match std::fs::symlink_metadata(&pb) {
            Ok(meta) if meta.file_type().is_symlink() => {
                return Err((StatusCode::FORBIDDEN, "Sembolik bağ (symlink) için diff alınamaz.".to_string()));
            }
            Ok(meta) if meta.len() > minus_tools::sandbox::FILE_HISTORY_MAX_BYTES => {
                return Err((
                    StatusCode::PAYLOAD_TOO_LARGE,
                    format!(
                        "Dosya {} MB diff sınırını aşıyor.",
                        minus_tools::sandbox::FILE_HISTORY_MAX_BYTES / (1024 * 1024)
                    ),
                ));
            }
            Ok(_) => std::fs::read(&pb).ok().and_then(as_text),
            Err(_) => None,
        };
        let filename = pb
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(&raw_path)
            .to_string();
        Ok(json!({
            "ok": true,
            "path": pb.display().to_string(),
            "filename": filename,
            "has_snapshot": before.is_some(),
            "before": before.unwrap_or_default(),
            "after": after.unwrap_or_default()
        }))
    })
    .await;
    match diff_res {
        Ok(Ok(val)) => Json(val).into_response(),
        Ok(Err((status, err))) => (status, Json(json!({ "ok": false, "error": err }))).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "ok": false, "error": e.to_string() }))).into_response(),
    }
}

pub(super) async fn api_chat_compare(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Response {
    const MAX_COMPARE_PROMPT_CHARS: usize = 32_000;
    let prompt = body.get("prompt").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    if prompt.is_empty() {
        return (StatusCode::BAD_REQUEST, Json(json!({ "ok": false, "error": "Karşılaştırma istemi boş." }))).into_response();
    }
    if prompt.chars().count() > MAX_COMPARE_PROMPT_CHARS {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": format!("Karşılaştırma istemi en fazla {MAX_COMPARE_PROMPT_CHARS} karakter olabilir.") })),
        )
            .into_response();
    }
    let max_tokens = body
        .get("max_tokens")
        .and_then(|v| v.as_u64())
        .map(|n| n.clamp(1, 32_768))
        .unwrap_or(4096);
    let targets = body
        .get("targets")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    if targets.is_empty() {
        return (StatusCode::BAD_REQUEST, Json(json!({ "ok": false, "error": "En az 1 hedef model seçin." }))).into_response();
    }
    const LOCAL_COMPARE_TIMEOUT_SECS: u64 = 120;
    let started_total = std::time::Instant::now();
    let strata_port = state.paths.strata_port;
    let llama_port = state.paths.llama_port;
    let data_dir = state.paths.data_dir.clone();
    let qwen_yaml = state.paths.qwen_yaml.clone();
    let (cloud_providers, strata_up, llama_up, yaml_default_model) = tokio::task::spawn_blocking(move || {
        let cps = minus_agent::cloud::load_cloud_providers(&data_dir);
        let su = port_open(strata_port);
        let lu = port_open(llama_port);
        let (dm, _, _) = minus_core::read_active_model_from_yaml(&qwen_yaml);
        (cps, su, lu, dm)
    })
    .await
    .unwrap_or_else(|_| (Vec::new(), false, false, String::new()));
    let strata_key = if strata_up {
        minus_agent::get_strata_api_key()
    } else {
        None
    };
    let local_serial = Arc::new(tokio::sync::Mutex::new(()));
    let futs = targets.into_iter().take(2).map(|t| {
        let state = state.clone();
        let prompt = prompt.clone();
        let cloud_providers = cloud_providers.clone();
        let strata_key = strata_key.clone();
        let yaml_default_model = yaml_default_model.clone();
        let local_serial = local_serial.clone();
        async move {
            let tid = t.get("id").and_then(|v| v.as_str()).unwrap_or("model").to_string();
            let label = t.get("label").and_then(|v| v.as_str()).unwrap_or(&tid).to_string();
            let kind = t.get("kind").and_then(|v| v.as_str()).unwrap_or("local").to_string();
            let model = t.get("model").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let provider_id = t.get("provider_id").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let started = std::time::Instant::now();

            if kind == "cloud" {
                let Some((cp, _)) = cloud_providers.iter().find(|(p, _)| p.id.eq_ignore_ascii_case(&provider_id)) else {
                    return json!({ "id": tid, "label": label, "model": model, "ok": false, "error": "Bulut sağlayıcı bulunamadı", "ms": started.elapsed().as_millis() as u64 });
                };
                if !cp.enabled || cp.api_key.trim().is_empty() {
                    return json!({ "id": tid, "label": label, "model": model, "ok": false, "error": "Bulut sağlayıcı devre dışı veya API anahtarı eksik", "ms": started.elapsed().as_millis() as u64 });
                }
                let eff_model = if model.is_empty() { cp.resolved_model() } else { model.clone() };
                let payload = json!({
                    "model": eff_model,
                    "max_tokens": max_tokens,
                    "messages": [{ "role": "user", "content": prompt }]
                });
                let res = minus_agent::cloud::send_cloud_chat_once(&state.http, cp, &payload).await;
                let ms = started.elapsed().as_millis() as u64;
                match res {
                    Ok(val) => {
                        let txt = val
                            .pointer("/choices/0/message/content")
                            .and_then(|v| v.as_str())
                            .filter(|s| !s.is_empty())
                            .or_else(|| {
                                val.pointer("/choices/0/message/reasoning_content")
                                    .and_then(|v| v.as_str())
                                    .filter(|s| !s.is_empty())
                            })
                            .unwrap_or("")
                            .to_string();
                        let usage = val.get("usage").cloned().unwrap_or(Value::Null);
                        json!({ "id": tid, "label": label, "model": eff_model, "ok": true, "text": txt, "usage": usage, "ms": ms })
                    }
                    Err(e) => json!({ "id": tid, "label": label, "model": eff_model, "ok": false, "error": e, "ms": ms }),
                }
            } else {
                if !strata_up && !llama_up {
                    return json!({
                        "id": tid,
                        "label": label,
                        "model": model,
                        "ok": false,
                        "error": "Aktif yerel motor (strata / llama.cpp) bulunamadı.",
                        "ms": started.elapsed().as_millis() as u64
                    });
                }
                let _local_guard = local_serial.lock().await;
                let _admit = crate::v4::engine::global_admission().acquire_low().await;
                let base = if strata_up { state.paths.strata_base() } else { state.paths.llama_base() };
                let eff_model = if !model.is_empty() {
                    model.clone()
                } else if !yaml_default_model.trim().is_empty() {
                    yaml_default_model.clone()
                } else if strata_up {
                    "strata".to_string()
                } else {
                    "default".to_string()
                };
                let url = format!("{}/v1/chat/completions", base.trim_end_matches('/'));
                let mut req = state.http.post(&url)
                    .timeout(Duration::from_secs(LOCAL_COMPARE_TIMEOUT_SECS))
                    .json(&json!({
                        "model": eff_model,
                        "max_tokens": max_tokens,
                        "stream": false,
                        "messages": [{ "role": "user", "content": prompt }]
                    }));
                if let Some(tk) = strata_key {
                    req = req.bearer_auth(tk);
                }
                let res = req.send().await;
                let ms = started.elapsed().as_millis() as u64;
                match res {
                    Ok(resp) => {
                        let status = resp.status();
                        if !status.is_success() {
                            let err_body = resp.text().await.unwrap_or_default();
                            let snippet: String = err_body.chars().take(200).collect();
                            let err_msg = if snippet.trim().is_empty() {
                                format!("HTTP {status}")
                            } else {
                                format!("HTTP {status}: {snippet}")
                            };
                            return json!({ "id": tid, "label": label, "model": eff_model, "ok": false, "error": err_msg, "ms": ms });
                        }
                        let val: Value = match resp.json().await {
                            Ok(v) => v,
                            Err(e) => {
                                return json!({
                                    "id": tid,
                                    "label": label,
                                    "model": eff_model,
                                    "ok": false,
                                    "error": format!("Geçersiz JSON yanıtı: {e}"),
                                    "ms": ms
                                });
                            }
                        };
                        let txt = val.pointer("/choices/0/message/content")
                            .and_then(|v| v.as_str())
                            .filter(|s| !s.is_empty())
                            .or_else(|| {
                                val.pointer("/choices/0/message/reasoning_content")
                                    .and_then(|v| v.as_str())
                                    .filter(|s| !s.is_empty())
                            })
                            .unwrap_or("")
                            .to_string();
                        let usage = val.get("usage").cloned().unwrap_or(Value::Null);
                        json!({ "id": tid, "label": label, "model": eff_model, "ok": true, "text": txt, "usage": usage, "ms": ms })
                    }
                    Err(e) => json!({ "id": tid, "label": label, "model": eff_model, "ok": false, "error": e.to_string(), "ms": ms }),
                }
            }
        }
    });
    let results = futures_util::future::join_all(futs).await;
    let any_ok = results.iter().any(|r| r.get("ok").and_then(|v| v.as_bool()) == Some(true));
    let mut out = json!({ "ok": any_ok, "results": results });
    if !any_ok {
        out["error"] = json!("Tüm hedef modeller başarısız oldu.");
        eprintln!(
            "[minus-compare] tüm hedef modeller başarısız (total_ms={})",
            started_total.elapsed().as_millis() as u64
        );
    } else {
        eprintln!(
            "[minus-compare] tamamlandı (total_ms={})",
            started_total.elapsed().as_millis() as u64
        );
    }
    Json(out).into_response()
}

pub(super) async fn api_workspace_symbols(
    State(state): State<Arc<AppState>>,
    Query(q): Query<HashMap<String, String>>,
) -> Json<Value> {
    let root_raw = q.get("root").map(|s| s.trim()).unwrap_or("");
    let query = q
        .get("q")
        .map(|s| minus_memory::normalize_tr_lower(s.trim()))
        .unwrap_or_default();
    let limit = q.get("limit").and_then(|v| v.parse::<usize>().ok()).unwrap_or(20).clamp(1, 60);
    let base = if root_raw.is_empty() {
        state.paths.root.clone()
    } else {
        PathBuf::from(root_raw)
    };
    if is_protected_windows_path(&base) || !base.exists() {
        return Json(json!({ "ok": true, "symbols": [] }));
    }
    let symbols = tokio::task::spawn_blocking(move || {
        use std::sync::{Mutex, OnceLock};
        #[derive(Clone)]
        struct CachedSym {
            name: String,
            name_lower: String,
            kind: &'static str,
            rel: String,
            rel_lower: String,
            path: String,
            line: usize,
            preview: String,
        }
        type SymCacheMap = HashMap<PathBuf, (i64, Vec<CachedSym>)>;
        static SYM_CACHE: OnceLock<Mutex<SymCacheMap>> = OnceLock::new();
        let cache = SYM_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
        let now = now_ms();
        let cached_all: Option<Vec<CachedSym>> = {
            let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
            guard.retain(|_, (ts, _)| now - *ts <= 30_000);
            guard.get(&base).map(|(_, list)| list.clone())
        };

        let all_syms = if let Some(list) = cached_all {
            list
        } else {
            const SKIP_DIRS: &[&str] = &[
                ".git", "target", "node_modules", "dist", "build", "ui-dist", "_arsiv",
                ".venv", "__pycache__", ".next", "araclar", "yedekler", "cdp-profile",
                "Minus.exe.WebView2", "veri", "logs",
            ];
            const EXTS: &[&str] = &["rs", "js", "jsx", "ts", "tsx", "py", "cs"];
            let mut stack = vec![base.clone()];
            let mut built: Vec<CachedSym> = Vec::new();
            let mut scanned_files = 0usize;

            while let Some(dir) = stack.pop() {
                if scanned_files >= 400 || built.len() >= 2500 {
                    break;
                }
                let Ok(entries) = std::fs::read_dir(&dir) else { continue };
                for entry in entries.flatten() {
                    if scanned_files >= 400 || built.len() >= 2500 {
                        break;
                    }
                    let p = entry.path();
                    let Ok(meta) = std::fs::symlink_metadata(&p) else { continue };
                    if meta.file_type().is_symlink() || is_protected_windows_path(&p) {
                        continue;
                    }
                    let fname = entry.file_name().to_string_lossy().to_string();
                    if meta.is_dir() {
                        if !SKIP_DIRS.iter().any(|s| fname.eq_ignore_ascii_case(s)) {
                            stack.push(p);
                        }
                        continue;
                    }
                    let ext = p.extension().and_then(|e| e.to_str()).map(|s| s.to_ascii_lowercase()).unwrap_or_default();
                    if !EXTS.contains(&ext.as_str()) {
                        continue;
                    }
                    if meta.len() > 262_144 {
                        continue;
                    }
                    scanned_files += 1;
                    let Ok(content) = std::fs::read_to_string(&p) else { continue };
                    let rel = p.strip_prefix(&base).unwrap_or(&p).to_string_lossy().replace('\\', "/");
                    let rel_lower = minus_memory::normalize_tr_lower(&rel);
                    let path_str = p.display().to_string();
                    for (idx, line) in content.lines().enumerate() {
                        if built.len() >= 2500 {
                            break;
                        }
                        let tr = line.trim();
                        let parsed = extract_symbol_from_line(tr);
                        if let Some((kind, name)) = parsed {
                            if name.len() < 2 {
                                continue;
                            }
                            built.push(CachedSym {
                                name: name.to_string(),
                                name_lower: minus_memory::normalize_tr_lower(name),
                                kind,
                                rel: rel.clone(),
                                rel_lower: rel_lower.clone(),
                                path: path_str.clone(),
                                line: idx + 1,
                                preview: truncate_utf8_chars(tr, 90),
                            });
                        }
                    }
                }
            }
            let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
            guard.retain(|_, (ts, _)| now - *ts <= 30_000);
            if guard.len() >= 3 {
                guard.clear();
            }
            guard.insert(base.clone(), (now, built.clone()));
            built
        };

        let mut out: Vec<Value> = Vec::with_capacity(limit);
        for s in all_syms {
            if out.len() >= limit {
                break;
            }
            if !query.is_empty() && !s.name_lower.contains(&query) && !s.rel_lower.contains(&query) {
                continue;
            }
            out.push(json!({
                "name": s.name,
                "kind": s.kind,
                "rel": s.rel,
                "path": s.path,
                "line": s.line,
                "preview": s.preview
            }));
        }
        out
    })
    .await
    .unwrap_or_default();
    Json(json!({ "ok": true, "symbols": symbols }))
}

pub(super) async fn api_workspace_symbol_body(
    State(state): State<Arc<AppState>>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let raw_path = q.get("path").map(|s| s.trim()).unwrap_or("");
    let line = q.get("line").and_then(|v| v.parse::<usize>().ok()).unwrap_or(1).max(1);
    let span = q.get("lines").and_then(|v| v.parse::<usize>().ok()).unwrap_or(45).clamp(10, 120);
    if raw_path.is_empty() {
        return (StatusCode::BAD_REQUEST, Json(json!({ "ok": false, "error": "path gerekli" }))).into_response();
    }
    let raw_pb = PathBuf::from(raw_path);
    let pb = if raw_pb.is_absolute() { raw_pb } else { state.paths.root.join(raw_pb) };
    if is_protected_windows_path(&pb)
        || is_sensitive_filename(&pb)
        || has_symlink_component(&pb, Some(&state.paths.root))
    {
        return (StatusCode::FORBIDDEN, Json(json!({ "ok": false, "error": "Dosya okunamadı veya engellendi" }))).into_response();
    }
    const MAX_SYMBOL_FILE_BYTES: u64 = 16 * 1024 * 1024;
    match tokio::fs::symlink_metadata(&pb).await {
        Ok(meta) if meta.file_type().is_symlink() => {
            return (StatusCode::FORBIDDEN, Json(json!({ "ok": false, "error": "Sembolik bağ (symlink) okunamaz" }))).into_response();
        }
        Ok(meta) if !meta.is_file() => {
            return (StatusCode::FORBIDDEN, Json(json!({ "ok": false, "error": "Dosya okunamadı veya engellendi" }))).into_response();
        }
        Ok(meta) if meta.len() > MAX_SYMBOL_FILE_BYTES => {
            return (StatusCode::PAYLOAD_TOO_LARGE, Json(json!({ "ok": false, "error": "Dosya çok büyük (>16 MB)" }))).into_response();
        }
        Err(_) => {
            return (StatusCode::FORBIDDEN, Json(json!({ "ok": false, "error": "Dosya okunamadı veya engellendi" }))).into_response();
        }
        _ => {}
    }
    let canon = match tokio::fs::canonicalize(&pb).await {
        Ok(c) => c,
        Err(_) => {
            return (StatusCode::FORBIDDEN, Json(json!({ "ok": false, "error": "Dosya okunamadı veya engellendi" }))).into_response();
        }
    };
    let Ok(canon_root) = tokio::fs::canonicalize(&state.paths.root).await else {
        return (StatusCode::FORBIDDEN, Json(json!({ "ok": false, "error": "Çalışma alanı kökü çözülemedi" }))).into_response();
    };
    if !canon.starts_with(&canon_root) || is_protected_windows_path(&canon) || is_sensitive_filename(&canon) {
        return (StatusCode::FORBIDDEN, Json(json!({ "ok": false, "error": "Çalışma alanı dışındaki dosya okunamaz" }))).into_response();
    }
    match tokio::fs::read_to_string(&canon).await {
        Ok(content) => {
            let lines: Vec<&str> = content.lines().collect();
            let start = line.saturating_sub(2).min(lines.len());
            let end = (start + span).min(lines.len());
            let body = lines[start..end]
                .iter()
                .enumerate()
                .map(|(i, l)| format!("{:>4} | {l}", start + i + 1))
                .collect::<Vec<_>>()
                .join("\n");
            Json(json!({
                "ok": true,
                "path": canon.display().to_string(),
                "line": start + 1,
                "end_line": end,
                "chars": body.chars().count(),
                "text": body
            }))
            .into_response()
        }
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "ok": false, "error": e.to_string() }))).into_response(),
    }
}

pub(super) async fn api_file_write(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Response {
    let rel = body.get("path").and_then(|v| v.as_str()).unwrap_or("").trim();
    if rel.is_empty() {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "path gerekli" }))).into_response();
    }
    let Some(content) = body.get("content").and_then(|v| v.as_str()) else {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "content gerekli" }))).into_response();
    };
    let syntax_warning = hooks::validate_file_syntax(rel, content);
    let history = crate::v4::system::global_file_history();
    let target = safe_resolve_under(&state.paths.root, rel).filter(|t| matches!(history.snapshot_before_edit(t), Ok(true)));
    let written = write_text_file_safe(&state.paths.root, rel, content);
    if let Some(target) = target {
        match written {
            Ok(()) => history.record_written(&target, content.as_bytes()),
            Err(_) => history.discard_last(&target),
        }
    }
    match written {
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

/// `?version=N` notun N önceki hâlini verir. Yanıttaki `versions` en yenisi başta saklanan sürümlerdir; silinmiş not da
/// bu listeyle bulunur ve metni yeniden kaydedilerek geri gelir.
pub(super) async fn api_notes_get(
    State(state): State<Arc<AppState>>,
    AxumPath(name): AxumPath<String>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let dir = state.paths.notes_dir.clone();
    let back = q.get("version").and_then(|v| v.parse::<usize>().ok()).unwrap_or(0);
    let res = tokio::task::spawn_blocking(move || {
        let text = if back > 0 { minus_memory::read_note_version(&dir, &name, back) } else { read_note(&dir, &name) };
        let versions: Vec<Value> = minus_memory::note_versions(&dir, &name)
            .unwrap_or_default()
            .iter()
            .enumerate()
            .map(|(i, v)| json!({ "version": i + 1, "saved_ms": v.saved_ms, "size": v.size }))
            .collect();
        (name, text, versions)
    })
    .await;
    match res {
        Ok((name, Ok(content), versions)) => Json(json!({ "name": name, "content": content, "versions": versions })).into_response(),
        Ok((_, Err(e), versions)) => {
            let status = if e == "Not bulunamadı" { StatusCode::NOT_FOUND } else { StatusCode::BAD_REQUEST };
            (status, Json(json!({ "error": e, "versions": versions }))).into_response()
        }
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e.to_string() }))).into_response(),
    }
}

pub(super) async fn api_notes_save(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Response {
    let raw_name = body.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let Some(content) = body.get("content").and_then(|v| v.as_str()).map(str::to_string) else {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "content gerekli" }))).into_response();
    };
    let dir = state.paths.notes_dir.clone();
    let res = tokio::task::spawn_blocking(move || save_note(&dir, &raw_name, &content))
        .await
        .unwrap_or_else(|e| Err(e.to_string()));
    match res {
        Ok(name) => Json(json!({ "ok": true, "name": name })).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
    }
}

pub(super) async fn api_notes_delete(
    State(state): State<Arc<AppState>>,
    AxumPath(name): AxumPath<String>,
) -> Response {
    let dir = state.paths.notes_dir.clone();
    let res = tokio::task::spawn_blocking(move || {
        let removed = delete_note(&dir, &name)?;
        Ok::<bool, &'static str>(removed)
    })
    .await
    .unwrap_or(Err("Not silinemedi"));
    match res {
        Ok(removed) => Json(json!({ "ok": true, "removed": removed })).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "ok": false, "error": e }))).into_response(),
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
    let aciklama = body.get("aciklama").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    if aciklama.is_empty() {
        return (StatusCode::BAD_REQUEST, Json(json!({ "ok": false, "error": "aciklama gerekli" }))).into_response();
    }
    let sid = body.get("session_id").and_then(|v| v.as_str());
    let path = session_todos_path(&state, sid);
    let res = tokio::task::spawn_blocking(move || todos::add_todo(&path, &aciklama))
        .await
        .unwrap_or_else(|e| Err(format!("Görev ekleme görevi başarısız: {e}")));
    match res {
        Ok(item) => Json(json!({ "ok": true, "item": item })).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "ok": false, "error": e }))).into_response(),
    }
}

pub(super) async fn api_todos_update(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Response {
    let id = body.get("id").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    let durum = body.get("durum").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    if id.is_empty() || durum.is_empty() {
        return (StatusCode::BAD_REQUEST, Json(json!({ "ok": false, "error": "id ve durum gerekli" }))).into_response();
    }
    let sid_is_none = body.get("session_id").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty()).is_none();
    let sid = body.get("session_id").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty());
    let path = session_todos_path(&state, sid);
    let web_path = state.paths.web_todos_json.clone();
    let id_bg = id.clone();
    let durum_bg = durum.clone();
    let res = tokio::task::spawn_blocking(move || -> Result<(bool, &'static str), String> {
        if todos::update_todo_status(&path, &id_bg, &durum_bg)? {
            return Ok((true, "todos"));
        }
        if sid_is_none {
            let found = todos::update_todo_status(&web_path, &id_bg, &durum_bg)?;
            return Ok((found, "web_todos"));
        }
        Ok((false, "todos"))
    })
    .await
    .unwrap_or_else(|e| Err(format!("Görev güncelleme görevi başarısız: {e}")));
    match res {
        Ok((ok, source)) => Json(json!({ "ok": ok, "id": id, "durum": todos::normalize_status(&durum), "source": source })).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "ok": false, "error": e }))).into_response(),
    }
}

pub(super) async fn api_todos_delete(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Response {
    let id = body.get("id").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    if id.is_empty() {
        return (StatusCode::BAD_REQUEST, Json(json!({ "ok": false, "error": "id gerekli" }))).into_response();
    }
    let sid = body.get("session_id").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty());
    let sid_is_none = sid.is_none();
    let path = session_todos_path(&state, sid);
    let web_path = state.paths.web_todos_json.clone();
    let id_bg = id.clone();
    let res = tokio::task::spawn_blocking(move || -> Result<bool, String> {
        if todos::delete_todo(&path, &id_bg)? {
            return Ok(true);
        }
        if sid_is_none {
            return todos::delete_todo(&web_path, &id_bg);
        }
        Ok(false)
    })
    .await
    .unwrap_or_else(|e| Err(format!("Görev silme görevi başarısız: {e}")));
    match res {
        Ok(found) => Json(json!({ "ok": found, "id": id })).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "ok": false, "error": e }))).into_response(),
    }
}

pub(super) async fn api_todos_clear(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Response {
    let only_completed = body.get("only_completed").and_then(|v| v.as_bool()).unwrap_or(true);
    let sid = body.get("session_id").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty());
    let sid_is_none = sid.is_none();
    let path = session_todos_path(&state, sid);
    let web_path = state.paths.web_todos_json.clone();
    let res = tokio::task::spawn_blocking(move || -> Result<usize, String> {
        let r1 = todos::clear_todos(&path, only_completed)?;
        let r2 = if sid_is_none {
            todos::clear_todos(&web_path, only_completed)?
        } else {
            0
        };
        Ok(r1 + r2)
    })
    .await
    .unwrap_or_else(|e| Err(format!("Görev temizleme görevi başarısız: {e}")));
    match res {
        Ok(removed) => Json(json!({ "ok": true, "removed": removed })).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "ok": false, "error": e }))).into_response(),
    }
}

pub(crate) fn extract_symbol_from_line(tr: &str) -> Option<(&'static str, &str)> {
    fn take_ident(rest: &str) -> Option<&str> {
        rest.split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .next()
            .filter(|n| n.len() >= 2)
    }
    if let Some(rest) = tr
        .strip_prefix("pub async fn ")
        .or_else(|| tr.strip_prefix("pub(super) async fn "))
        .or_else(|| tr.strip_prefix("pub(crate) async fn "))
        .or_else(|| tr.strip_prefix("pub const fn "))
        .or_else(|| tr.strip_prefix("pub(crate) const fn "))
        .or_else(|| tr.strip_prefix("pub unsafe fn "))
        .or_else(|| tr.strip_prefix("pub fn "))
        .or_else(|| tr.strip_prefix("pub(super) fn "))
        .or_else(|| tr.strip_prefix("pub(crate) fn "))
        .or_else(|| tr.strip_prefix("const fn "))
        .or_else(|| tr.strip_prefix("async fn "))
        .or_else(|| tr.strip_prefix("fn "))
    {
        return take_ident(rest).map(|n| ("fn", n));
    }
    if let Some(rest) = tr
        .strip_prefix("pub struct ")
        .or_else(|| tr.strip_prefix("pub(crate) struct "))
        .or_else(|| tr.strip_prefix("pub(super) struct "))
        .or_else(|| tr.strip_prefix("struct "))
    {
        return take_ident(rest).map(|n| ("struct", n));
    }
    if let Some(rest) = tr
        .strip_prefix("pub enum ")
        .or_else(|| tr.strip_prefix("pub(crate) enum "))
        .or_else(|| tr.strip_prefix("pub(super) enum "))
        .or_else(|| tr.strip_prefix("enum "))
    {
        return take_ident(rest).map(|n| ("enum", n));
    }
    if let Some(rest) = tr
        .strip_prefix("pub trait ")
        .or_else(|| tr.strip_prefix("pub(crate) trait "))
        .or_else(|| tr.strip_prefix("trait "))
    {
        return take_ident(rest).map(|n| ("trait", n));
    }
    if let Some(rest) = tr
        .strip_prefix("pub type ")
        .or_else(|| tr.strip_prefix("pub(crate) type "))
        .or_else(|| tr.strip_prefix("export type "))
        .or_else(|| tr.strip_prefix("type "))
    {
        return take_ident(rest).map(|n| ("type", n));
    }
    if let Some(rest) = tr
        .strip_prefix("export interface ")
        .or_else(|| tr.strip_prefix("interface "))
    {
        return take_ident(rest).map(|n| ("interface", n));
    }
    if let Some(rest) = tr
        .strip_prefix("export default function ")
        .or_else(|| tr.strip_prefix("export async function "))
        .or_else(|| tr.strip_prefix("export function "))
        .or_else(|| tr.strip_prefix("async function "))
        .or_else(|| tr.strip_prefix("function "))
        .or_else(|| tr.strip_prefix("async def "))
        .or_else(|| tr.strip_prefix("def "))
    {
        return take_ident(rest).map(|n| ("fn", n));
    }
    if let Some(rest) = tr
        .strip_prefix("export const ")
        .or_else(|| tr.strip_prefix("const "))
        && rest.contains("=>")
    {
        return take_ident(rest).map(|n| ("fn", n));
    }
    if let Some(rest) = tr
        .strip_prefix("export default class ")
        .or_else(|| tr.strip_prefix("export class "))
        .or_else(|| tr.strip_prefix("public class "))
        .or_else(|| tr.strip_prefix("class "))
    {
        return take_ident(rest).map(|n| ("class", n));
    }
    None
}

#[cfg(test)]
mod workspace_symbol_tests {
    use super::extract_symbol_from_line;

    #[test]
    fn extracts_rust_ts_and_python_symbols() {
        assert_eq!(extract_symbol_from_line("pub(crate) async fn handle_req() {"), Some(("fn", "handle_req")));
        assert_eq!(extract_symbol_from_line("pub const fn max_len() -> usize {"), Some(("fn", "max_len")));
        assert_eq!(extract_symbol_from_line("pub enum RiskLevel {"), Some(("enum", "RiskLevel")));
        assert_eq!(extract_symbol_from_line("pub trait AuditCheck {"), Some(("trait", "AuditCheck")));
        assert_eq!(extract_symbol_from_line("export interface WorkspaceSymbol {"), Some(("interface", "WorkspaceSymbol")));
        assert_eq!(extract_symbol_from_line("export type SessionId = string;"), Some(("type", "SessionId")));
        assert_eq!(extract_symbol_from_line("export const formatDate = (d) => d;"), Some(("fn", "formatDate")));
        assert_eq!(extract_symbol_from_line("async def fetch_metrics():"), Some(("fn", "fetch_metrics")));
        assert_eq!(extract_symbol_from_line("const plainValue = 42;"), None);
    }
}



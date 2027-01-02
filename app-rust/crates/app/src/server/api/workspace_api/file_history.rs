//! Geri alma ve dosya farkı uçları.

use super::*;

pub(in super::super) async fn api_undo_revert_files(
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
        return crate::server::api_error(StatusCode::BAD_REQUEST, "Geri alınacak dosya listesi boş.");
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

pub(in super::super) async fn api_file_history_diff(
    State(state): State<Arc<AppState>>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let raw_path = q.get("path").map(|s| s.trim()).unwrap_or("").to_string();
    if raw_path.is_empty() {
        return crate::server::api_error(StatusCode::BAD_REQUEST, "path gerekli");
    }
    let raw_pb = PathBuf::from(&raw_path);
    let pb = if raw_pb.is_absolute() {
        raw_pb
    } else {
        state.paths.root.join(raw_pb)
    };
    if is_protected_windows_path(&pb) {
        return crate::server::api_error(StatusCode::FORBIDDEN, "Korumalı sistem yolu");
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
        // Minus'un yeni oluşturduğu dosyanın önceki hâli yoktur ama kaydı vardır.
        if !in_workspace && history.snapshot_count(&pb) == 0 {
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
        Ok(Err((status, err))) => (status, Json(minus_core::fail(err))).into_response(),
        Err(e) => crate::server::api_error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

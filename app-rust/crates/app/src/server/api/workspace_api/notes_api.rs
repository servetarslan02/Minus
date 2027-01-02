//! Not uçları.

use super::*;

pub(in super::super) async fn api_notes_list(State(state): State<Arc<AppState>>) -> Json<Value> {
    let dir = state.paths.notes_dir.clone();
    let notes = tokio::task::spawn_blocking(move || list_notes(&dir))
        .await
        .unwrap_or_default();
    Json(json!({ "notes": notes }))
}

/// `?version=N` notun N önceki hâlini verir. Yanıttaki `versions` en yenisi başta saklanan sürümlerdir; silinmiş not da
/// bu listeyle bulunur ve metni yeniden kaydedilerek geri gelir.
pub(in super::super) async fn api_notes_get(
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

pub(in super::super) async fn api_notes_save(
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

pub(in super::super) async fn api_notes_delete(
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
        Err(e) => crate::server::api_error(StatusCode::BAD_REQUEST, e),
    }
}

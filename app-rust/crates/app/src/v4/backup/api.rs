//! Yedekleme uçları.

use minus_core::Locked as _;
use super::*;

pub(super) async fn blocking(work: impl FnOnce() -> Result<Value, String> + Send + 'static) -> Json<Value> {
    let done = tokio::task::spawn_blocking(work).await.unwrap_or_else(|e| Err(e.to_string()));
    Json(done.unwrap_or_else(minus_core::fail))
}

pub async fn api_maintenance_backup_all(State(state): State<Arc<AppState>>) -> Json<Value> {
    let paths = state.paths.clone();
    blocking(move || back_up_everything(&paths)).await
}

pub async fn api_maintenance_backups(State(state): State<Arc<AppState>>) -> Json<Value> {
    let paths = state.paths.clone();
    blocking(move || {
        let here = backups_dir(&paths);
        let list: Vec<Value> = sets(&paths).into_iter().map(|(at, path, manifest)| json!({
            "name": path.file_name().unwrap_or_default().to_string_lossy(),
            "created_ms": at,
            "second_disk": !path.starts_with(&here),
            "complete": manifest.as_ref().map(|m| m.complete),
            "files": manifest.as_ref().map(|m| m.files.len()),
            "bytes": manifest.as_ref().map(|m| m.files.iter().map(|f| f.bytes).sum::<u64>()),
            "errors": manifest.map(|m| m.errors).unwrap_or_default(),
        })).collect();
        Ok(json!({ "ok": true, "backups": list }))
    })
    .await
}

pub async fn api_maintenance_restore_preview(State(state): State<Arc<AppState>>, Json(body): Json<Value>) -> Json<Value> {
    let backup = body["backup"].as_str().unwrap_or("").to_string();
    blocking(move || preview(&state.paths, &backup)).await
}

pub async fn api_maintenance_restore(State(state): State<Arc<AppState>>, Json(body): Json<Value>) -> Response {
    let busy = state.active_streams.locked().values().any(|job| !job.inner.locked().done);
    if busy {
        let error = "Bir sohbet yanıt yazıyor; bitince ya da durdurunca yeniden deneyin.";
        return crate::server::api_error(StatusCode::CONFLICT, error);
    }
    let backup = body["backup"].as_str().unwrap_or("").to_string();
    // Anlaşılmayan seçim "hepsi" sayılmaz.
    let parts = match body.get("parts").filter(|p| !p.is_null()).map(|p| serde_json::from_value::<Vec<String>>(p.clone())) {
        Some(Err(_)) => {
            return crate::server::api_error(StatusCode::BAD_REQUEST, "Bölüm seçimi okunamadı.");
        }
        chosen => chosen.and_then(Result::ok),
    };
    blocking(move || {
        let _metrics = state.metrics_lock.locked();
        restore(&state.paths, &backup, parts.as_deref())
    })
    .await
    .into_response()
}

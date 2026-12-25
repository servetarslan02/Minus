use super::*;
pub(super) async fn api_skills(State(state): State<Arc<AppState>>) -> Json<Value> {
    let dir = state.paths.skills_dir.clone();
    let skills = tokio::task::spawn_blocking(move || list_skills(&dir))
        .await
        .unwrap_or_default();
    Json(json!({ "skills": skills }))
}

pub(super) async fn api_save_skill(
    State(state): State<Arc<AppState>>,
    AxumPath(name): AxumPath<String>,
    Json(body): Json<Value>,
) -> Response {
    let content = body.get("content").and_then(|v| v.as_str()).unwrap_or("");
    match save_skill(&state.paths.skills_dir, &name, content) {
        Ok(()) => Json(json!({ "ok": true, "name": name })).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
    }
}

pub(super) async fn api_delete_skill(
    State(state): State<Arc<AppState>>,
    AxumPath(name): AxumPath<String>,
) -> Response {
    match delete_skill(&state.paths.skills_dir, &name) {
        Ok(true) => Json(json!({ "ok": true, "deleted": name })).into_response(),
        Ok(false) => (StatusCode::NOT_FOUND, Json(json!({ "error": "Bulunamadı" }))).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
    }
}


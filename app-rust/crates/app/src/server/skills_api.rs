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
    let content = body
        .get("content")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let state_bg = state.clone();
    let name_bg = name.clone();
    let res = tokio::task::spawn_blocking(move || {
        save_skill(&state_bg.paths.skills_dir, &name_bg, &content)?;
        let clean = name_bg.trim();
        let skill_md = state_bg.paths.skills_dir.join(clean).join("SKILL.md");
        let index_synced = match minus_memory::upsert_skill_index(
            &state_bg.paths.arac_index_db,
            clean,
            &skill_md,
            &content,
        ) {
            Ok(()) => true,
            Err(e) => {
                eprintln!("[minus] skill index upsert hatası ({clean}): {e}");
                false
            }
        };
        let cache_db = tool_cache_db_path(&state_bg);
        let _ = tool_cache::invalidate_ns(&cache_db, "api_skills");
        Ok::<bool, String>(index_synced)
    })
    .await
    .unwrap_or_else(|e| Err(format!("Beceri kaydetme görevi başarısız: {e}")));

    match res {
        Ok(index_synced) => {
            Json(json!({ "ok": true, "name": name.trim(), "index_synced": index_synced })).into_response()
        }
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
    }
}

pub(super) async fn api_delete_skill(
    State(state): State<Arc<AppState>>,
    AxumPath(name): AxumPath<String>,
) -> Response {
    let state_bg = state.clone();
    let name_bg = name.clone();
    let res = tokio::task::spawn_blocking(move || {
        let deleted = delete_skill(&state_bg.paths.skills_dir, &name_bg)
            .map_err(|e| e.to_string())?;
        if !deleted {
            return Ok::<Option<bool>, String>(None);
        }
        let clean = name_bg.trim();
        let index_synced = match minus_memory::delete_skill_index(&state_bg.paths.arac_index_db, clean) {
            Ok(()) => true,
            Err(e) => {
                eprintln!("[minus] skill index silme hatası ({clean}): {e}");
                false
            }
        };
        let cache_db = tool_cache_db_path(&state_bg);
        let _ = tool_cache::invalidate_ns(&cache_db, "api_skills");
        Ok(Some(index_synced))
    })
    .await
    .unwrap_or_else(|e| Err(format!("Beceri silme görevi başarısız: {e}")));

    match res {
        Ok(Some(index_synced)) => {
            Json(json!({ "ok": true, "deleted": name.trim(), "index_synced": index_synced })).into_response()
        }
        Ok(None) => (StatusCode::NOT_FOUND, Json(json!({ "error": "Bulunamadı" }))).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
    }
}


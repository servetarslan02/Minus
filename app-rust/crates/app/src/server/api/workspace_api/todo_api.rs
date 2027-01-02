//! Yapılacaklar uçları.

use super::*;

pub(in super::super) fn session_todos_path(state: &AppState, session_id: Option<&str>) -> PathBuf {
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

pub(in super::super) async fn api_todos(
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

pub(in super::super) async fn api_todos_add(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Response {
    let aciklama = body.get("aciklama").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    if aciklama.is_empty() {
        return crate::server::api_error(StatusCode::BAD_REQUEST, "aciklama gerekli");
    }
    let sid = body.get("session_id").and_then(|v| v.as_str());
    let path = session_todos_path(&state, sid);
    let res = tokio::task::spawn_blocking(move || todos::add_todo(&path, &aciklama))
        .await
        .unwrap_or_else(|e| Err(format!("Görev ekleme görevi başarısız: {e}")));
    match res {
        Ok(item) => Json(json!({ "ok": true, "item": item })).into_response(),
        Err(e) => crate::server::api_error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

pub(in super::super) async fn api_todos_update(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Response {
    let id = body.get("id").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    let durum = body.get("durum").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    if id.is_empty() || durum.is_empty() {
        return crate::server::api_error(StatusCode::BAD_REQUEST, "id ve durum gerekli");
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
        Err(e) => crate::server::api_error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

pub(in super::super) async fn api_todos_delete(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Response {
    let id = body.get("id").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    if id.is_empty() {
        return crate::server::api_error(StatusCode::BAD_REQUEST, "id gerekli");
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
        Err(e) => crate::server::api_error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

pub(in super::super) async fn api_todos_clear(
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
        Err(e) => crate::server::api_error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

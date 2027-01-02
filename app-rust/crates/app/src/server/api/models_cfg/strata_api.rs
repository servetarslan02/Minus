//! Strata sunucusu, profil ve disk koruması uçları.

use super::*;

pub(in super::super) async fn api_strata_server(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Json<Value> {
    let action = body.get("action").and_then(|v| v.as_str()).unwrap_or("start");
    let config_path = body
        .get("config_path")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| {
            let m = body.get("model").and_then(|v| v.as_str()).unwrap_or("");
            if !m.is_empty() {
                find_strata_config_for_model(m)
                    .and_then(|v| v.get("config_path").and_then(|x| x.as_str()).map(|s| s.to_string()))
            } else {
                None
            }
        });

    match action {
        "start" => {
            let st = state.clone();
            let res = tokio::task::spawn_blocking(move || {
                let _lock = lock_engine_lifecycle();
                start_strata_server(&st, config_path.as_deref())
            })
                .await
                .unwrap_or_else(|e| minus_core::fail(e.to_string()));
            activate_started_model(&state, &body, &res).await;
            warm_up_if_started(&state, &res);
            Json(res)
        }
        "stop" => {
            let st = state.clone();
            let res = tokio::task::spawn_blocking(move || {
                let _lock = lock_engine_lifecycle();
                stop_strata_server(&st)
            })
                .await
                .unwrap_or_else(|e| minus_core::fail(e.to_string()));
            Json(res)
        }
        "restart" => {
            let st = state.clone();
            let res = tokio::task::spawn_blocking(move || {
                let _lock = lock_engine_lifecycle();
                let stop_res = stop_strata_server(&st);
                if stop_res.get("ok").and_then(|v| v.as_bool()) == Some(false) {
                    return stop_res;
                }
                std::thread::sleep(Duration::from_millis(600));
                start_strata_server(&st, config_path.as_deref())
            })
            .await
            .unwrap_or_else(|e| minus_core::fail(e.to_string()));
            activate_started_model(&state, &body, &res).await;
            warm_up_if_started(&state, &res);
            Json(res)
        }
        _ => Json(minus_core::fail(format!("Bilinmeyen Strata action: {action}"))),
    }
}

pub(in super::super) async fn api_strata_scan(Json(body): Json<Value>) -> Json<Value> {
    let target = body
        .get("path")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let res = tokio::task::spawn_blocking(move || scan_strata_model_path(&target))
        .await
        .unwrap_or_else(|e| minus_core::fail(e.to_string()));
    Json(res)
}

pub(in super::super) async fn api_strata_adopt(Json(body): Json<Value>) -> Json<Value> {
    let res = tokio::task::spawn_blocking(move || adopt_strata_model_profile(&body))
        .await
        .unwrap_or_else(|e| minus_core::fail(e.to_string()));
    Json(res)
}

pub(in super::super) async fn api_strata_profile_delete(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Response {
    let raw_path = body
        .get("config_path")
        .or_else(|| body.get("path"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if raw_path.is_empty() {
        return crate::server::api_error(StatusCode::BAD_REQUEST, "config_path gerekli.");
    }
    let st = state.clone();
    let res = tokio::task::spawn_blocking(move || delete_strata_profile(&st, Path::new(&raw_path)))
        .await
        .unwrap_or_else(|e| Err(e.to_string()));
    match res {
        Ok(val) => Json(val).into_response(),
        Err(err) => crate::server::api_error(StatusCode::BAD_REQUEST, err),
    }
}

pub(in super::super) async fn api_io_guard_get(State(state): State<Arc<AppState>>) -> Json<Value> {
    Json(get_io_guard_status(&state))
}

pub(in super::super) async fn api_io_guard_post(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Json<Value> {
    Json(update_io_guard_config(&state, &body))
}

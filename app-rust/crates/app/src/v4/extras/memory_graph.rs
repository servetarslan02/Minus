use axum::{
    extract::{Path as AxumPath, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use crate::memory::is_injection;
use minus_agent::AppState;

use minus_memory::{delete_memory_edge, memory_edge_stats, query_memory_edges_scoped, upsert_memory_edge_scoped};
use serde_json::{json, Value};
use std::{collections::HashMap, path::PathBuf, sync::Arc};

fn memory_extract_config_path(data_dir: &std::path::Path) -> PathBuf {
    data_dir.join("memory-extract-config.json")
}

pub fn memory_learning_enabled(data_dir: &std::path::Path) -> bool {
    let p = memory_extract_config_path(data_dir);
    let raw = match std::fs::read_to_string(&p) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return true,
        Err(_) => return false,
    };
    serde_json::from_str::<Value>(&raw)
        .ok()
        .and_then(|v| v.get("enabled").and_then(|b| b.as_bool()))
        .unwrap_or(false)
}

pub async fn api_memory_auto_extract_config_get(State(state): State<Arc<AppState>>) -> Json<Value> {
    let data_dir = state.paths.data_dir.clone();
    // Öğrenme Gemini ya da Cloudflare ile çalışır; anahtar yoksa ekran bunu açıkken de söyler.
    let (enabled, has_key) = tokio::task::spawn_blocking(move || {
        let config = minus_rag::load_embed_config(&data_dir);
        let has_key = !minus_rag::discover_gemini_keys(&config).is_empty() || !minus_rag::discover_cloudflare_accounts(&config).is_empty();
        (memory_learning_enabled(&data_dir), has_key)
    })
    .await
    .unwrap_or((false, false));
    let last = crate::memory::last_run();
    Json(json!({ "ok": true, "enabled": enabled, "has_key": has_key, "last": last }))
}

pub async fn api_memory_auto_extract_config_post(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Json<Value> {
    use std::io::Write as _;
    use std::sync::atomic::{AtomicU64, Ordering};
    static EXTRACT_CFG_SEQ: AtomicU64 = AtomicU64::new(1);

    let enabled = body.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true);
    let p = memory_extract_config_path(&state.paths.data_dir);
    let res = tokio::task::spawn_blocking(move || {
        if let Some(parent) = p.parent()
            && let Err(e) = std::fs::create_dir_all(parent)
        {
            return json!({ "ok": false, "error": e.to_string() });
        }
        let payload =
            serde_json::to_string_pretty(&json!({ "enabled": enabled })).unwrap_or_default();
        let seq = EXTRACT_CFG_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp = p.with_file_name(format!("memory-extract-config.json.tmp.{}.{seq}", std::process::id()));
        let write_res = (|| -> std::io::Result<()> {
            let mut f = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&tmp)?;
            f.write_all(payload.as_bytes())?;
            f.sync_all()?;
            Ok(())
        })();
        if let Err(e) = write_res {
            let _ = std::fs::remove_file(&tmp);
            return json!({ "ok": false, "error": e.to_string() });
        }
        match std::fs::rename(&tmp, &p) {
            Ok(()) => json!({ "ok": true, "enabled": enabled }),
            Err(e) => {
                let _ = std::fs::remove_file(&tmp);
                json!({ "ok": false, "error": e.to_string() })
            }
        }
    })
    .await
    .unwrap_or_else(|e| json!({ "ok": false, "error": e.to_string() }));
    Json(res)
}

pub async fn api_memory_graph_list(
    State(state): State<Arc<AppState>>,
    Query(q): Query<HashMap<String, String>>,
) -> Json<Value> {
    let query = q.get("q").cloned().unwrap_or_default();
    let workspace = q.get("workspace").cloned().unwrap_or_default();
    let include_history = q
        .get("include_history")
        .map(|s| s == "1" || s.eq_ignore_ascii_case("true"))
        .unwrap_or(false);
    let raw_limit = q
        .get("limit")
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(50);
    let db_stats = state.paths.memory_db.clone();
    let (edges, (total_active, total_superseded)) = if raw_limit == 0 {
        let stats = tokio::task::spawn_blocking(move || memory_edge_stats(&db_stats))
            .await
            .unwrap_or((0, 0));
        (Vec::new(), stats)
    } else {
        let db = state.paths.memory_db.clone();
        let lim = raw_limit.clamp(1, 200);
        tokio::task::spawn_blocking(move || {
            let list = query_memory_edges_scoped(&db, &query, include_history, lim, &workspace);
            let stats = memory_edge_stats(&db);
            (list, stats)
        })
        .await
        .unwrap_or_default()
    };
    Json(json!({
        "ok": true,
        "edges": edges,
        "total_active": total_active,
        "total_superseded": total_superseded
    }))
}

pub async fn api_memory_graph_add(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Response {
    let subject = body
        .get("subject")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let predicate = body
        .get("predicate")
        .or_else(|| body.get("relation"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let object = body
        .get("object")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let workspace = body
        .get("workspace")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if is_injection(&subject)
        || is_injection(&predicate)
        || is_injection(&object)
    {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "Güvenlik engeli: bilgi grafı girdisinde zararlı talimat tespit edildi." })),
        )
            .into_response();
    }
    let raw_conf = body.get("confidence").and_then(|v| v.as_f64()).unwrap_or(0.9);
    let confidence = if raw_conf.is_finite() {
        raw_conf.clamp(0.0, 1.0)
    } else {
        0.9
    };
    let db = state.paths.memory_db.clone();
    let res = tokio::task::spawn_blocking(move || {
        upsert_memory_edge_scoped(&db, &subject, &predicate, &object, confidence, &workspace)
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));
    match res {
        Ok((id, superseded)) => {
            Json(json!({ "ok": true, "id": id, "superseded": superseded })).into_response()
        }
        Err(e) => {
            (StatusCode::BAD_REQUEST, Json(json!({ "ok": false, "error": e }))).into_response()
        }
    }
}

pub async fn api_memory_graph_delete(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<i64>,
) -> Response {
    if id <= 0 {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "Geçersiz kenar kimliği (id > 0 olmalı)." })),
        )
            .into_response();
    }
    let db = state.paths.memory_db.clone();
    let res = tokio::task::spawn_blocking(move || delete_memory_edge(&db, id))
        .await
        .unwrap_or_else(|e| Err(e.to_string()));
    match res {
        Ok(removed) => {
            Json(json!({ "ok": true, "removed": removed })).into_response()
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": e })),
        )
            .into_response(),
    }
}

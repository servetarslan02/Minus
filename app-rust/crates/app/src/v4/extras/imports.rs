use axum::{extract::State, Json};
use minus_agent::AppState;
use minus_browser::fetch_youtube_transcript;
use minus_mcp_server::{import_mcp_config, McpRegistryStore};
use serde_json::{json, Value};
use std::sync::Arc;

pub async fn api_youtube_transcript(Json(body): Json<Value>) -> Json<Value> {
    Json(match fetch_youtube_transcript(body["url"].as_str().unwrap_or("")).await {
        Ok(t) => json!({ "ok": true, "video_id": t.video_id, "title": t.title, "author": t.author, "language": t.language, "transcript": t.text }),
        Err(e) => minus_core::fail(e),
    })
}

pub async fn api_mcp_import(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Json<Value> {
    const MAX_IMPORT_BYTES: usize = 256 * 1024;
    let raw = body.get("config").and_then(|v| v.as_str()).unwrap_or("").to_string();
    if raw.len() > MAX_IMPORT_BYTES {
        return Json(minus_core::fail("MCP yapılandırması 256 KB sınırını aşıyor."));
    }
    let data_dir = state.paths.data_dir.clone();
    match tokio::task::spawn_blocking(move || {
        let store = McpRegistryStore::new(&data_dir);
        import_mcp_config(&store, &raw)
    })
    .await
    {
        Ok(Ok(v)) => Json(v),
        Ok(Err(e)) => Json(minus_core::fail(e)),
        Err(e) => Json(minus_core::fail(format!("MCP içe aktarma hatası: {e}"))),
    }
}

use axum::{extract::State, Json};
use minus_agent::{get_strata_api_key, AppState};
use minus_browser::{execute_deep_research, fetch_youtube_transcript, ResearchStore, WebAccessPolicy};
use minus_core::{port_open, read_active_model_from_yaml};
use minus_mcp_server::{import_mcp_config, McpRegistryStore};
use serde_json::{json, Value};
use std::{sync::Arc, time::Duration};
pub async fn api_research_run(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Json<Value> {
    let query = body.get("query").and_then(|v| v.as_str()).unwrap_or("").trim();
    let urls: Vec<String> = body
        .get("urls")
        .and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
        .unwrap_or_default();
    if query.is_empty() {
        return Json(json!({ "ok": false, "error": "Araştırma sorgusu gerekli." }));
    }
    let store = ResearchStore::new(&state.paths.data_dir);
    let pol = WebAccessPolicy::default();
    Json(execute_deep_research(&state.http, &store, query, &urls, &pol).await)
}

pub async fn api_youtube_transcript(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Json<Value> {
    let url = body.get("url").and_then(|v| v.as_str()).unwrap_or("");
    match fetch_youtube_transcript(&state.http, url).await {
        Ok(v) => Json(v),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

pub async fn api_mcp_import(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Json<Value> {
    let raw = body.get("config").and_then(|v| v.as_str()).unwrap_or("");
    let store = McpRegistryStore::new(&state.paths.data_dir);
    match import_mcp_config(&store, raw) {
        Ok(v) => Json(v),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

pub async fn api_battle_compare(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Json<Value> {
    let prompt = body.get("prompt").and_then(|v| v.as_str()).unwrap_or("").trim();
    if prompt.is_empty() {
        return Json(json!({ "ok": false, "error": "Karşılaştırma için prompt gerekli." }));
    }
    let (default_model, _, _) = read_active_model_from_yaml(&state.paths.qwen_yaml);
    let model_a = body.get("model_a").and_then(|v| v.as_str()).filter(|s| !s.is_empty()).unwrap_or(&default_model);
    let model_b = body.get("model_b").and_then(|v| v.as_str()).filter(|s| !s.is_empty()).unwrap_or(&default_model);
    let strata_port = state.paths.strata_port;
    let strata_up = tokio::task::spawn_blocking(move || port_open(strata_port))
        .await
        .unwrap_or(false);
    let base_url = if strata_up {
        state.paths.strata_base()
    } else {
        state.paths.llama_base()
    };
    let base_trimmed = base_url.trim_end_matches('/').to_string();
    let key = if strata_up { get_strata_api_key() } else { None };

    let run_one = |model: String, temp: f64| {
        let http = state.http.clone();
        let url = format!("{base_trimmed}/v1/chat/completions");
        let k = key.clone();
        let p = prompt.to_string();
        async move {
            let mut req = http
                .post(url)
                .json(&json!({
                    "model": model,
                    "messages": [{ "role": "user", "content": p }],
                    "temperature": temp,
                    "max_tokens": 4096,
                    "stream": false
                }))
                .timeout(Duration::from_secs(300));
            if let Some(tk) = k {
                req = req.bearer_auth(tk);
            }
            match req.send().await {
                Ok(r) if r.status().is_success() => {
                    r.json::<Value>().await.unwrap_or_else(|e| json!({ "error": e.to_string() }))
                }
                Ok(r) => {
                    let code = r.status().as_u16();
                    let txt = r.text().await.unwrap_or_default();
                    let snippet: String = txt.chars().take(200).collect();
                    json!({ "error": format!("HTTP {code}: {snippet}") })
                }
                Err(e) => json!({ "error": e.to_string() }),
            }
        }
    };

    let (res_a, res_b) = tokio::join!(run_one(model_a.to_string(), 0.2), run_one(model_b.to_string(), 0.8));
    let err_a = res_a.get("error").cloned().unwrap_or(Value::Null);
    let err_b = res_b.get("error").cloned().unwrap_or(Value::Null);
    let ok_a = err_a.is_null();
    let ok_b = err_b.is_null();
    let mut out = json!({
        "ok": ok_a || ok_b,
        "a": {
            "model": model_a,
            "temperature": 0.2,
            "text": res_a.pointer("/choices/0/message/content").cloned().unwrap_or(Value::Null),
            "usage": res_a.get("usage").cloned().unwrap_or(Value::Null),
            "error": err_a
        },
        "b": {
            "model": model_b,
            "temperature": 0.8,
            "text": res_b.pointer("/choices/0/message/content").cloned().unwrap_or(Value::Null),
            "usage": res_b.get("usage").cloned().unwrap_or(Value::Null),
            "error": err_b
        }
    });
    if !ok_a && !ok_b {
        out["error"] = json!(format!("Her iki model yanıtı da başarısız oldu (A: {}, B: {})", out["a"]["error"], out["b"]["error"]));
    }
    Json(out)
}

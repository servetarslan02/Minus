//! Çok protokollü `/v1/*` proxy uçları (gerçek SSE streaming + non-streaming),
//! canlı `ApiMonitor`, `profile_stats.db` ve `jarvis start`.

mod compat;
pub use compat::{v1_embeddings, v1_messages, v1_responses};

use axum::{
    body::Body,
    extract::{Path as AxumPath, Query, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use bytes::Bytes;
use futures_util::StreamExt;
use minus_agent::{get_strata_api_key, AppState};
use minus_core::{now_ms, port_open, read_active_model_from_yaml};
use minus_engine::{
    attach_stream_usage_option, EngineRouter, ProfileStatsStore, TurnStatRecord, UsageTelemetry,
};
use minus_proxy::{build_agent_launch_profile, ApiMonitor, ApiTraceEntry};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    convert::Infallible,
    sync::{Arc, OnceLock},
    time::{Duration, Instant},
};
use tokio::sync::mpsc;

pub fn global_api_monitor() -> &'static Arc<ApiMonitor> {
    static MON: OnceLock<Arc<ApiMonitor>> = OnceLock::new();
    MON.get_or_init(|| ApiMonitor::new(200))
}

pub(super) async fn active_backend_base_async(state: &Arc<AppState>) -> (String, String, Option<String>) {
    let paths = state.paths.clone();
    let fallback = ("llama.cpp".to_string(), state.paths.llama_base(), None);
    tokio::task::spawn_blocking(move || {
        let (active_model, _, _) = read_active_model_from_yaml(&paths.qwen_yaml);
        let router = EngineRouter::from_paths(&paths, active_model, get_strata_api_key());
        if let Some(ep) = router.select_active_endpoint(&paths) {
            (ep.name, ep.base_url, ep.api_key)
        } else if port_open(paths.strata_port) {
            ("strata".into(), paths.strata_base(), get_strata_api_key())
        } else {
            ("llama.cpp".into(), paths.llama_base(), None)
        }
    })
    .await
    .unwrap_or(fallback)
}

pub(super) fn sse_response(rx: mpsc::Receiver<Result<Bytes, Infallible>>) -> Response {
    let stream = futures_util::stream::unfold(rx, |mut rx| async {
        rx.recv().await.map(|item| (item, rx))
    });
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "text/event-stream; charset=utf-8")
        .header(header::CACHE_CONTROL, "no-cache")
        .header("X-Accel-Buffering", "no")
        .body(Body::from_stream(stream))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

pub async fn v1_models(State(state): State<Arc<AppState>>) -> Json<Value> {
    let qwen_yaml = state.paths.qwen_yaml.clone();
    let (active_model, _, _) = tokio::task::spawn_blocking(move || read_active_model_from_yaml(&qwen_yaml))
        .await
        .unwrap_or_else(|_| (String::new(), String::new(), 0));
    Json(json!({
        "object": "list",
        "data": [{
            "id": active_model,
            "object": "model",
            "created": now_ms() / 1000,
            "owned_by": "minus"
        }]
    }))
}

pub async fn v1_chat_completions(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(mut body): Json<Value>,
) -> Response {
    let t0 = Instant::now();
    let (active_model, _, _) = read_active_model_from_yaml(&state.paths.qwen_yaml);
    let model = body
        .get("model")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(&active_model)
        .to_string();
    let is_stream = body.get("stream").and_then(|v| v.as_bool()).unwrap_or(false);
    let client_name = headers
        .get("user-agent")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("openai-client")
        .to_string();

    if body.get("model").and_then(|v| v.as_str()).map(|s| s.trim().is_empty()).unwrap_or(true) {
        body["model"] = json!(model);
    }
    attach_stream_usage_option(&mut body);
    let (backend_name, base_url, api_key) = active_backend_base_async(&state).await;
    let base_trimmed = base_url.trim_end_matches('/');
    let mut req = state
        .http
        .post(format!("{base_trimmed}/v1/chat/completions"))
        .json(&body)
        .timeout(Duration::from_secs(1800));
    if let Some(k) = api_key {
        req = req.bearer_auth(k);
    }

    match req.send().await {
        Ok(resp) if is_stream && resp.status().is_success() => {
            let (tx, rx) = mpsc::channel::<Result<Bytes, Infallible>>(64);
            let data_dir = state.paths.data_dir.clone();
            tokio::spawn(async move {
                let mut stream = resp.bytes_stream();
                let mut raw_buf: Vec<u8> = Vec::new();
                let mut telem = UsageTelemetry::default();
                while let Some(Ok(chunk)) = stream.next().await {
                    raw_buf.extend_from_slice(&chunk);
                    while let Some(nl) = raw_buf.iter().position(|&b| b == b'\n') {
                        let line_bytes: Vec<u8> = raw_buf.drain(..=nl).collect();
                        let line = String::from_utf8_lossy(&line_bytes);
                        if let Some(d) = line.trim().strip_prefix("data:").map(str::trim) {
                            if d != "[DONE]" {
                                if let Ok(v) = serde_json::from_str::<Value>(d) {
                                    telem.ingest_chunk(&v);
                                }
                            }
                        }
                    }
                    if tx.send(Ok(chunk)).await.is_err() {
                        break;
                    }
                }
                if !raw_buf.is_empty() {
                    let line = String::from_utf8_lossy(&raw_buf);
                    if let Some(d) = line.trim().strip_prefix("data:").map(str::trim) {
                        if d != "[DONE]" {
                            if let Ok(v) = serde_json::from_str::<Value>(d) {
                                telem.ingest_chunk(&v);
                            }
                        }
                    }
                }
                let rec = TurnStatRecord {
                    session_id: "proxy-sse".into(),
                    model: model.clone(),
                    backend: backend_name,
                    prompt_tokens: telem.prompt_tokens,
                    cached_tokens: telem.cached_tokens,
                    completion_tokens: telem.completion_tokens,
                    ttft_ms: telem.ttft_ms,
                    decode_tps: telem.decode_tps,
                    cache_hit_pct: telem.cache_hit_pct(),
                    tool_calls: 0,
                    tool_healed: 0,
                    tool_errors: 0,
                    client: client_name.clone(),
                };
                let _ = tokio::task::spawn_blocking(move || {
                    let _ = ProfileStatsStore::new(&data_dir).record(&rec);
                })
                .await;
                global_api_monitor().record(ApiTraceEntry {
                    id: format!("sse_{}", now_ms()),
                    ts_ms: now_ms(),
                    protocol: "openai_chat_sse".into(),
                    endpoint: "/v1/chat/completions".into(),
                    client: client_name,
                    model,
                    status: 200,
                    prompt_tokens: telem.prompt_tokens,
                    cached_tokens: telem.cached_tokens,
                    completion_tokens: telem.completion_tokens,
                    cache_hit_pct: telem.cache_hit_pct(),
                    ttft_ms: telem.ttft_ms,
                    duration_ms: t0.elapsed().as_millis() as u64,
                    healed_tools: 0,
                    error: None,
                    replay_payload: Some(body),
                });
            });
            sse_response(rx)
        }
        Ok(resp) => {
            let status = resp.status();
            let raw = resp.text().await.unwrap_or_default();
            let mut telem = UsageTelemetry::default();
            if let Ok(v) = serde_json::from_str::<Value>(&raw) {
                telem.ingest_chunk(&v);
            }
            let rec = TurnStatRecord {
                session_id: "proxy".into(),
                model: model.clone(),
                backend: backend_name,
                prompt_tokens: telem.prompt_tokens,
                cached_tokens: telem.cached_tokens,
                completion_tokens: telem.completion_tokens,
                ttft_ms: telem.ttft_ms,
                decode_tps: telem.decode_tps,
                cache_hit_pct: telem.cache_hit_pct(),
                tool_calls: 0,
                tool_healed: 0,
                tool_errors: 0,
                client: client_name.clone(),
            };
            let stats_dir = state.paths.data_dir.clone();
            let _ = tokio::task::spawn_blocking(move || {
                let _ = ProfileStatsStore::new(&stats_dir).record(&rec);
            })
            .await;
            global_api_monitor().record(ApiTraceEntry {
                id: format!("req_{}", now_ms()),
                ts_ms: now_ms(),
                protocol: "openai_chat".into(),
                endpoint: "/v1/chat/completions".into(),
                client: client_name,
                model,
                status: status.as_u16(),
                prompt_tokens: telem.prompt_tokens,
                cached_tokens: telem.cached_tokens,
                completion_tokens: telem.completion_tokens,
                cache_hit_pct: telem.cache_hit_pct(),
                ttft_ms: telem.ttft_ms,
                duration_ms: t0.elapsed().as_millis() as u64,
                healed_tools: 0,
                error: if status.is_success() { None } else { Some(raw.chars().take(200).collect()) },
                replay_payload: Some(body),
            });
            (status, [(header::CONTENT_TYPE, "application/json")], raw).into_response()
        }
        Err(e) => (
            StatusCode::BAD_GATEWAY,
            Json(json!({ "error": { "message": e.to_string(), "type": "proxy_error" } })),
        )
            .into_response(),
    }
}

pub async fn api_monitor(Query(q): Query<HashMap<String, String>>) -> Json<Value> {
    let limit = q.get("limit").and_then(|v| v.parse::<usize>().ok()).unwrap_or(50).clamp(1, 200);
    Json(json!({ "ok": true, "entries": global_api_monitor().list(limit) }))
}

pub async fn api_monitor_replay(AxumPath(id): AxumPath<String>) -> Json<Value> {
    match global_api_monitor().get_replay(&id) {
        Some(payload) => Json(json!({ "ok": true, "id": id, "payload": payload })),
        None => Json(json!({ "ok": false, "id": id, "error": "Kayıt bulunamadı." })),
    }
}

pub async fn api_profile_stats(
    State(state): State<Arc<AppState>>,
    Query(q): Query<HashMap<String, String>>,
) -> Json<Value> {
    let limit = q.get("limit").and_then(|v| v.parse::<usize>().ok()).unwrap_or(40).clamp(1, 500);
    let store = ProfileStatsStore::new(&state.paths.data_dir);
    Json(json!({ "ok": true, "stats": store.summary(limit) }))
}

pub async fn api_agent_launch_profile(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Json<Value> {
    let (active_model, _, _) = read_active_model_from_yaml(&state.paths.qwen_yaml);
    let agent = body.get("agent").and_then(|v| v.as_str()).unwrap_or("claude");
    let model = body.get("model").and_then(|v| v.as_str()).filter(|s| !s.is_empty()).unwrap_or(&active_model);
    let lean = body.get("lean").and_then(|v| v.as_bool()).unwrap_or(false);
    match build_agent_launch_profile(agent, state.paths.web_port, model, lean) {
        Ok(p) => Json(json!({ "ok": true, "profile": p })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

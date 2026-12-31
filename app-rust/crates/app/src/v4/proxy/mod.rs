//! Çok protokollü `/v1/*` proxy uçları (gerçek SSE streaming + non-streaming),
//! canlı `ApiMonitor`, `profile_stats.db` ve `jarvis start`.

mod compat;
pub use compat::{v1_embeddings, v1_messages, v1_messages_lean, v1_responses, v1_responses_lean};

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
    let paths_init = paths.clone();
    let Ok(router) = tokio::task::spawn_blocking(move || {
        let (active_model, _, _) = read_active_model_from_yaml(&paths_init.qwen_yaml);
        EngineRouter::from_paths(&paths_init, active_model, get_strata_api_key())
    })
    .await
    else {
        return fallback;
    };
    if let Some(ep) = router.select_active_endpoint(&paths).await {
        return (ep.name, ep.base_url, ep.api_key);
    }
    let paths_fb = paths.clone();
    tokio::task::spawn_blocking(move || {
        if port_open(paths_fb.strata_port) {
            ("strata".into(), paths_fb.strata_base(), get_strata_api_key())
        } else {
            ("llama.cpp".into(), paths_fb.llama_base(), None)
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

pub(super) fn header_requests_lean(headers: &HeaderMap) -> bool {
    headers
        .get("x-minus-lean")
        .and_then(|v| v.to_str().ok())
        .map(|s| matches!(s.trim().to_ascii_lowercase().as_str(), "1" | "true" | "on" | "yes"))
        .unwrap_or(false)
}

/// Lean Mod: çıktı üst sınırını 4096'da tutar ve eski uzun araç çıktılarını (son 4 mesaj hariç) kısaltır.
pub(super) fn apply_lean_proxy_optimization(body: &mut Value) {
    const LEAN_MAX_TOKENS: u64 = 4096;
    const LEAN_TOOL_CHAR_LIMIT: usize = 1500;
    if let Some(obj) = body.as_object_mut() {
        let cur_max = obj.get("max_tokens").and_then(|v| v.as_u64());
        if cur_max.map(|n| n == 0 || n > LEAN_MAX_TOKENS).unwrap_or(true) {
            obj.insert("max_tokens".into(), json!(LEAN_MAX_TOKENS));
        }
        if let Some(cur_mc) = obj.get("max_completion_tokens").and_then(|v| v.as_u64())
            && (cur_mc == 0 || cur_mc > LEAN_MAX_TOKENS) {
                obj.insert("max_completion_tokens".into(), json!(LEAN_MAX_TOKENS));
            }
        if let Some(msgs) = obj.get_mut("messages").and_then(|v| v.as_array_mut()) {
            let len = msgs.len();
            if len > 6 {
                let cutoff = len.saturating_sub(4);
                for msg in msgs.iter_mut().take(cutoff) {
                    let is_tool = msg.get("role").and_then(|v| v.as_str()) == Some("tool");
                    if is_tool
                        && let Some(txt) = msg.get("content").and_then(|v| v.as_str())
                            && txt.chars().count() > LEAN_TOOL_CHAR_LIMIT {
                                let clipped: String = txt.chars().take(LEAN_TOOL_CHAR_LIMIT).collect();
                                msg["content"] = json!(format!("{clipped}\n...[lean-mod: eski araç çıktısı kısaltıldı]"));
                            }
                }
            }
        }
    }
}

pub async fn v1_chat_completions(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    let lean = header_requests_lean(&headers);
    v1_chat_completions_inner(state, headers, body, lean).await
}

pub async fn v1_chat_completions_lean(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    v1_chat_completions_inner(state, headers, body, true).await
}

async fn v1_chat_completions_inner(
    state: Arc<AppState>,
    headers: HeaderMap,
    mut body: Value,
    lean: bool,
) -> Response {
    let t0 = Instant::now();
    let qwen_yaml = state.paths.qwen_yaml.clone();
    let (active_model, _, _) = tokio::task::spawn_blocking(move || read_active_model_from_yaml(&qwen_yaml))
        .await
        .unwrap_or_else(|_| (String::new(), String::new(), 0));
    let explicit_model = body.get("model").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty());
    if let Some(m) = explicit_model
        && let Err(msg) = validate_proxy_model_name(m)
    {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": { "message": msg, "type": "invalid_request_error" } })),
        )
            .into_response();
    }
    let model = explicit_model.unwrap_or(&active_model).to_string();
    let is_stream = body.get("stream").and_then(|v| v.as_bool()).unwrap_or(false);
    let client_name = headers
        .get("user-agent")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("openai-client")
        .to_string();

    if explicit_model.is_none() {
        body["model"] = json!(model);
    }
    if lean {
        apply_lean_proxy_optimization(&mut body);
    }
    attach_stream_usage_option(&mut body);
    let ep_label = if lean { "/lean/v1/chat/completions" } else { "/v1/chat/completions" };
    let proto_sse = if lean { "openai_chat_sse_lean" } else { "openai_chat_sse" };
    let proto_sync = if lean { "openai_chat_lean" } else { "openai_chat" };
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
                let mut stream_err: Option<String> = None;
                let mut client_disconnected = false;
                const MAX_SSE_LINE_BUF: usize = 2 * 1024 * 1024;
                while let Some(item) = stream.next().await {
                    let chunk = match item {
                        Ok(c) => c,
                        Err(e) => {
                            stream_err = Some(e.to_string());
                            break;
                        }
                    };
                    if raw_buf.len().saturating_add(chunk.len()) > MAX_SSE_LINE_BUF {
                        stream_err = Some("SSE satır tampon sınırı aşıldı".to_string());
                        break;
                    }
                    raw_buf.extend_from_slice(&chunk);
                    while let Some(nl) = raw_buf.iter().position(|&b| b == b'\n') {
                        let line_bytes: Vec<u8> = raw_buf.drain(..=nl).collect();
                        let line = String::from_utf8_lossy(&line_bytes);
                        if let Some(d) = line.trim().strip_prefix("data:").map(str::trim)
                            && d != "[DONE]"
                                && let Ok(v) = serde_json::from_str::<Value>(d) {
                                    telem.ingest_chunk(&v);
                                }
                    }
                    if tx.send(Ok(chunk)).await.is_err() {
                        client_disconnected = true;
                        break;
                    }
                }
                if !raw_buf.is_empty() {
                    let line = String::from_utf8_lossy(&raw_buf);
                    if let Some(d) = line.trim().strip_prefix("data:").map(str::trim)
                        && d != "[DONE]"
                            && let Ok(v) = serde_json::from_str::<Value>(d) {
                                telem.ingest_chunk(&v);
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
                    if let Err(e) = ProfileStatsStore::new(&data_dir).record(&rec) {
                        eprintln!("[minus] profile_stats kayıt hatası (proxy sse): {e}");
                    }
                })
                .await;
                let sse_status = if stream_err.is_some() {
                    502
                } else if client_disconnected {
                    499
                } else {
                    200
                };
                global_api_monitor().record(ApiTraceEntry {
                    id: ApiMonitor::next_id("sse"),
                    ts_ms: now_ms(),
                    protocol: proto_sse.into(),
                    endpoint: ep_label.into(),
                    client: client_name,
                    model,
                    status: sse_status,
                    prompt_tokens: telem.prompt_tokens,
                    cached_tokens: telem.cached_tokens,
                    completion_tokens: telem.completion_tokens,
                    cache_hit_pct: telem.cache_hit_pct(),
                    ttft_ms: telem.ttft_ms,
                    duration_ms: t0.elapsed().as_millis() as u64,
                    healed_tools: 0,
                    error: stream_err.or_else(|| client_disconnected.then(|| "client_disconnected".to_string())),
                    replay_payload: Some(redact_proxy_value(&body)),
                });
            });
            sse_response(rx)
        }
        Ok(resp) => {
            let status = resp.status();
            let raw = read_proxy_body_bounded(resp, 16 * 1024 * 1024).await;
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
                if let Err(e) = ProfileStatsStore::new(&stats_dir).record(&rec) {
                    eprintln!("[minus] profile_stats kayıt hatası (proxy sync): {e}");
                }
            })
            .await;
            global_api_monitor().record(ApiTraceEntry {
                id: ApiMonitor::next_id("req"),
                ts_ms: now_ms(),
                protocol: proto_sync.into(),
                endpoint: ep_label.into(),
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
                replay_payload: Some(redact_proxy_value(&body)),
            });
            (status, [(header::CONTENT_TYPE, "application/json")], raw).into_response()
        }
        Err(e) => {
            let err_str = e.to_string();
            global_api_monitor().record(ApiTraceEntry {
                id: ApiMonitor::next_id("err"),
                ts_ms: now_ms(),
                protocol: proto_sync.into(),
                endpoint: ep_label.into(),
                client: client_name,
                model,
                status: 502,
                prompt_tokens: 0,
                cached_tokens: 0,
                completion_tokens: 0,
                cache_hit_pct: 0.0,
                ttft_ms: 0.0,
                duration_ms: t0.elapsed().as_millis() as u64,
                healed_tools: 0,
                error: Some(err_str.chars().take(200).collect()),
                replay_payload: Some(redact_proxy_value(&body)),
            });
            (
                StatusCode::BAD_GATEWAY,
                Json(json!({ "error": { "message": err_str, "type": "proxy_error" } })),
            )
                .into_response()
        }
    }
}

fn redact_proxy_value(v: &Value) -> Value {
    match v {
        Value::String(s) => Value::String(minus_browser::redact_sensitive_text(s)),
        Value::Array(arr) => Value::Array(arr.iter().map(redact_proxy_value).collect()),
        Value::Object(map) => {
            let mut out = serde_json::Map::with_capacity(map.len());
            for (k, val) in map {
                let kl = k.to_ascii_lowercase();
                if matches!(kl.as_str(), "api_key" | "apikey" | "authorization" | "token" | "secret" | "password") {
                    out.insert(k.clone(), Value::String("[REDACTED]".to_string()));
                } else {
                    out.insert(k.clone(), redact_proxy_value(val));
                }
            }
            Value::Object(out)
        }
        _ => v.clone(),
    }
}

async fn read_proxy_body_bounded(mut resp: reqwest::Response, max_bytes: usize) -> String {
    let mut buf: Vec<u8> = Vec::new();
    while let Ok(Some(chunk)) = resp.chunk().await {
        let remaining = max_bytes.saturating_sub(buf.len());
        if remaining == 0 {
            break;
        }
        let take = chunk.len().min(remaining);
        buf.extend_from_slice(&chunk[..take]);
        if buf.len() >= max_bytes {
            break;
        }
    }
    String::from_utf8_lossy(&buf).into_owned()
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
    let data_dir = state.paths.data_dir.clone();
    let stats = tokio::task::spawn_blocking(move || ProfileStatsStore::new(&data_dir).summary(limit))
        .await
        .unwrap_or_else(|_| json!({}));
    Json(json!({ "ok": true, "stats": stats }))
}

pub async fn api_agent_launch_profile(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Json<Value> {
    let qwen_yaml = state.paths.qwen_yaml.clone();
    let (active_model, _, _) = tokio::task::spawn_blocking(move || read_active_model_from_yaml(&qwen_yaml))
        .await
        .unwrap_or_else(|_| (String::new(), String::new(), 0));
    let agent = body.get("agent").and_then(|v| v.as_str()).unwrap_or("claude");
    let model = body.get("model").and_then(|v| v.as_str()).filter(|s| !s.is_empty()).unwrap_or(&active_model);
    let lean = body.get("lean").and_then(|v| v.as_bool()).unwrap_or(false);
    let active_port = crate::server::actual_web_port().unwrap_or(state.paths.web_port);
    match build_agent_launch_profile(agent, active_port, model, lean) {
        Ok(p) => Json(json!({ "ok": true, "profile": p })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

pub(super) fn validate_proxy_model_name(model: &str) -> Result<(), &'static str> {
    let trimmed = model.trim();
    if trimmed.is_empty() || trimmed.len() > 256 {
        return Err("Geçersiz model adı: 1-256 karakter olmalıdır.");
    }
    if trimmed.chars().any(|c| c.is_control()) {
        return Err("Geçersiz model adı: kontrol karakteri içeremez.");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{apply_lean_proxy_optimization, validate_proxy_model_name};
    use serde_json::json;

    #[test]
    fn validate_proxy_model_name_rejects_control_chars_and_oversized() {
        assert!(validate_proxy_model_name("qwen3-32b").is_ok());
        assert!(validate_proxy_model_name("org/model:latest").is_ok());
        assert!(validate_proxy_model_name("").is_err());
        assert!(validate_proxy_model_name("bad\nmodel").is_err());
        assert!(validate_proxy_model_name(&"a".repeat(257)).is_err());
    }

    #[test]
    fn lean_proxy_caps_max_tokens_and_clips_old_tool_outputs() {
        let long_tool = "x".repeat(3000);
        let mut body = json!({
            "model": "qwen4",
            "max_tokens": 16384,
            "messages": [
                {"role": "system", "content": "sys"},
                {"role": "user", "content": "u1"},
                {"role": "tool", "content": long_tool},
                {"role": "assistant", "content": "a1"},
                {"role": "user", "content": "u2"},
                {"role": "tool", "content": long_tool},
                {"role": "assistant", "content": "a2"}
            ]
        });
        apply_lean_proxy_optimization(&mut body);
        assert_eq!(body["max_tokens"], json!(4096));
        // Eski tool çıktısı (index 2) kısaltılmalı
        let old_tool = body["messages"][2]["content"].as_str().unwrap();
        assert!(old_tool.contains("lean-mod"));
        assert!(old_tool.chars().count() < 1600);
        // Son 4 mesaj içindeki güncel tool çıktısı (index 5) korunmalı
        let recent_tool = body["messages"][5]["content"].as_str().unwrap();
        assert_eq!(recent_tool.len(), 3000);
    }
}

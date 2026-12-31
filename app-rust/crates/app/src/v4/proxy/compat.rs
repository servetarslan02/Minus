use super::{
    active_backend_base_async, apply_lean_proxy_optimization, global_api_monitor,
    header_requests_lean, sse_response,
};
use axum::{
    extract::State,
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use bytes::Bytes;
use futures_util::StreamExt;
use minus_agent::AppState;
use minus_core::{now_ms, port_open, read_active_model_from_yaml};
use minus_engine::{attach_stream_usage_option, ProfileStatsStore, TurnStatRecord, UsageTelemetry};
use minus_proxy::{
    anthropic_to_openai_request, chat_to_responses_output, openai_to_anthropic_response,
    responses_to_chat_request, AnthropicSseState, ApiMonitor, ApiTraceEntry, ResponsesSseState,
};
use serde_json::{json, Value};
use std::{
    convert::Infallible,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::mpsc;
pub async fn v1_responses(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    let lean = header_requests_lean(&headers);
    v1_responses_inner(state, headers, body, lean).await
}

pub async fn v1_responses_lean(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    v1_responses_inner(state, headers, body, true).await
}

async fn v1_responses_inner(
    state: Arc<AppState>,
    headers: HeaderMap,
    body: Value,
    lean: bool,
) -> Response {
    let t0 = Instant::now();
    let qwen_yaml = state.paths.qwen_yaml.clone();
    let (active_model, _, _) = tokio::task::spawn_blocking(move || read_active_model_from_yaml(&qwen_yaml))
        .await
        .unwrap_or_else(|_| (String::new(), String::new(), 0));
    let want_stream = body.get("stream").and_then(|v| v.as_bool()).unwrap_or(false);
    let mut chat_req = responses_to_chat_request(&body, &active_model);
    chat_req["stream"] = json!(want_stream);
    if lean {
        apply_lean_proxy_optimization(&mut chat_req);
    }
    attach_stream_usage_option(&mut chat_req);
    let model = chat_req["model"].as_str().unwrap_or(&active_model).to_string();
    let client_name = headers
        .get("user-agent")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("codex-responses")
        .to_string();
    let ep_label = if lean { "/lean/v1/responses" } else { "/v1/responses" };
    let proto_sse = if lean { "openai_responses_sse_lean" } else { "openai_responses_sse" };
    let proto_sync = if lean { "openai_responses_lean" } else { "openai_responses" };

    let (backend_name, base_url, api_key) = active_backend_base_async(&state).await;
    let base_trimmed = base_url.trim_end_matches('/');
    let mut req = state
        .http
        .post(format!("{base_trimmed}/v1/chat/completions"))
        .json(&chat_req)
        .timeout(Duration::from_secs(1800));
    if let Some(k) = api_key {
        req = req.bearer_auth(k);
    }

    match req.send().await {
        Ok(resp) if want_stream && resp.status().is_success() => {
            let (tx, rx) = mpsc::channel::<Result<Bytes, Infallible>>(64);
            let data_dir = state.paths.data_dir.clone();
            tokio::spawn(async move {
                let mut stream = resp.bytes_stream();
                let mut raw_buf: Vec<u8> = Vec::new();
                let mut sse = ResponsesSseState::new(model.clone());
                let mut telem = UsageTelemetry::default();
                let mut stream_err: Option<String> = None;
                let mut client_disconnected = false;
                const MAX_SSE_LINE_BUF: usize = 2 * 1024 * 1024;
                'outer: while let Some(item) = stream.next().await {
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
                            && let Ok(v) = serde_json::from_str::<Value>(d)
                        {
                            telem.ingest_chunk(&v);
                            let frame = sse.push_openai_chunk(&v);
                            if !frame.is_empty() && tx.send(Ok(Bytes::from(frame))).await.is_err() {
                                client_disconnected = true;
                                stream_err = Some("client_disconnected".to_string());
                                break 'outer;
                            }
                        }
                    }
                }
                if stream_err.is_none() && !raw_buf.is_empty() {
                    let line = String::from_utf8_lossy(&raw_buf);
                    if let Some(d) = line.trim().strip_prefix("data:").map(str::trim)
                        && d != "[DONE]"
                        && let Ok(v) = serde_json::from_str::<Value>(d)
                    {
                        telem.ingest_chunk(&v);
                        let frame = sse.push_openai_chunk(&v);
                        if !frame.is_empty() && tx.send(Ok(Bytes::from(frame))).await.is_err() {
                            client_disconnected = true;
                            stream_err = Some("client_disconnected".to_string());
                        }
                    }
                }
                let end_frame = sse.finish();
                if !client_disconnected {
                    let _ = tx.send(Ok(Bytes::from(end_frame))).await;
                }
                let healed_tools = sse.healed_tools;
                let rec = TurnStatRecord {
                    session_id: "proxy-responses-sse".into(),
                    model: model.clone(),
                    backend: backend_name,
                    prompt_tokens: telem.prompt_tokens,
                    cached_tokens: telem.cached_tokens,
                    completion_tokens: telem.completion_tokens,
                    ttft_ms: telem.ttft_ms,
                    decode_tps: telem.decode_tps,
                    cache_hit_pct: telem.cache_hit_pct(),
                    tool_calls: 0,
                    tool_healed: healed_tools,
                    tool_errors: 0,
                    client: client_name.clone(),
                };
                let _ = tokio::task::spawn_blocking(move || {
                    if let Err(e) = ProfileStatsStore::new(&data_dir).record(&rec) {
                        eprintln!("[minus] profile_stats kayıt hatası (responses sse): {e}");
                    }
                })
                .await;
                global_api_monitor().record(ApiTraceEntry {
                    id: ApiMonitor::next_id("resp_sse"),
                    ts_ms: now_ms(),
                    protocol: proto_sse.into(),
                    endpoint: ep_label.into(),
                    client: client_name,
                    model,
                    status: if client_disconnected { 499 } else if stream_err.is_some() { 502 } else { 200 },
                    prompt_tokens: telem.prompt_tokens,
                    cached_tokens: telem.cached_tokens,
                    completion_tokens: telem.completion_tokens,
                    cache_hit_pct: telem.cache_hit_pct(),
                    ttft_ms: telem.ttft_ms,
                    duration_ms: t0.elapsed().as_millis() as u64,
                    healed_tools,
                    error: stream_err,
                    replay_payload: Some(super::redact_proxy_value(&body)),
                });
            });
            sse_response(rx)
        }
        Ok(resp) if resp.status().is_success() => {
            let val = match resp.json::<Value>().await {
                Ok(v) => v,
                Err(e) => {
                    let err_str = format!("upstream geçersiz JSON: {e}");
                    global_api_monitor().record(ApiTraceEntry {
                        id: ApiMonitor::next_id("resp_err"),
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
                        replay_payload: Some(super::redact_proxy_value(&body)),
                    });
                    return (StatusCode::BAD_GATEWAY, Json(json!({ "error": err_str }))).into_response();
                }
            };
            let mut telem = UsageTelemetry::default();
            telem.ingest_chunk(&val);
            let (out, healed) = chat_to_responses_output(&val, &model);
            let rec = TurnStatRecord {
                session_id: "proxy-responses".into(),
                model: model.clone(),
                backend: backend_name,
                prompt_tokens: telem.prompt_tokens,
                cached_tokens: telem.cached_tokens,
                completion_tokens: telem.completion_tokens,
                ttft_ms: telem.ttft_ms,
                decode_tps: telem.decode_tps,
                cache_hit_pct: telem.cache_hit_pct(),
                tool_calls: 0,
                tool_healed: healed,
                tool_errors: 0,
                client: client_name.clone(),
            };
            let stats_dir = state.paths.data_dir.clone();
            let _ = tokio::task::spawn_blocking(move || {
                if let Err(e) = ProfileStatsStore::new(&stats_dir).record(&rec) {
                    eprintln!("[minus] profile_stats kayıt hatası (responses sync): {e}");
                }
            })
            .await;
            global_api_monitor().record(ApiTraceEntry {
                id: ApiMonitor::next_id("resp"),
                ts_ms: now_ms(),
                protocol: proto_sync.into(),
                endpoint: ep_label.into(),
                client: client_name,
                model,
                status: 200,
                prompt_tokens: telem.prompt_tokens,
                cached_tokens: telem.cached_tokens,
                completion_tokens: telem.completion_tokens,
                cache_hit_pct: telem.cache_hit_pct(),
                ttft_ms: telem.ttft_ms,
                duration_ms: t0.elapsed().as_millis() as u64,
                healed_tools: healed,
                error: None,
                replay_payload: Some(super::redact_proxy_value(&body)),
            });
            Json(out).into_response()
        }
        Ok(resp) => {
            let code = resp.status();
            let txt = super::read_proxy_body_bounded(resp, 16 * 1024 * 1024).await;
            global_api_monitor().record(ApiTraceEntry {
                id: ApiMonitor::next_id("resp_err"),
                ts_ms: now_ms(),
                protocol: proto_sync.into(),
                endpoint: ep_label.into(),
                client: client_name,
                model,
                status: code.as_u16(),
                prompt_tokens: 0,
                cached_tokens: 0,
                completion_tokens: 0,
                cache_hit_pct: 0.0,
                ttft_ms: 0.0,
                duration_ms: t0.elapsed().as_millis() as u64,
                healed_tools: 0,
                error: Some(txt.chars().take(200).collect()),
                replay_payload: Some(super::redact_proxy_value(&body)),
            });
            (code, Json(json!({ "error": txt }))).into_response()
        }
        Err(e) => {
            let err_str = e.to_string();
            global_api_monitor().record(ApiTraceEntry {
                id: ApiMonitor::next_id("resp_err"),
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
                replay_payload: Some(super::redact_proxy_value(&body)),
            });
            (StatusCode::BAD_GATEWAY, Json(json!({ "error": err_str }))).into_response()
        }
    }
}

pub async fn v1_messages(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    let lean = header_requests_lean(&headers);
    v1_messages_inner(state, headers, body, lean).await
}

pub async fn v1_messages_lean(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    v1_messages_inner(state, headers, body, true).await
}

async fn v1_messages_inner(
    state: Arc<AppState>,
    headers: HeaderMap,
    body: Value,
    lean: bool,
) -> Response {
    let t0 = Instant::now();
    let qwen_yaml = state.paths.qwen_yaml.clone();
    let (active_model, _, _) = tokio::task::spawn_blocking(move || read_active_model_from_yaml(&qwen_yaml))
        .await
        .unwrap_or_else(|_| (String::new(), String::new(), 0));
    let want_stream = body.get("stream").and_then(|v| v.as_bool()).unwrap_or(false);
    let mut chat_req = anthropic_to_openai_request(&body, &active_model);
    chat_req["stream"] = json!(want_stream);
    if lean {
        apply_lean_proxy_optimization(&mut chat_req);
    }
    attach_stream_usage_option(&mut chat_req);
    let model = chat_req["model"].as_str().unwrap_or(&active_model).to_string();
    let client_name = headers
        .get("user-agent")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("anthropic-client")
        .to_string();
    let ep_label = if lean { "/lean/v1/messages" } else { "/v1/messages" };
    let proto_sse = if lean { "anthropic_messages_sse_lean" } else { "anthropic_messages_sse" };
    let proto_sync = if lean { "anthropic_messages_lean" } else { "anthropic_messages" };

    let (backend_name, base_url, api_key) = active_backend_base_async(&state).await;
    let base_trimmed = base_url.trim_end_matches('/');
    let mut req = state
        .http
        .post(format!("{base_trimmed}/v1/chat/completions"))
        .json(&chat_req)
        .timeout(Duration::from_secs(1800));
    if let Some(k) = api_key {
        req = req.bearer_auth(k);
    }

    match req.send().await {
        Ok(resp) if want_stream && resp.status().is_success() => {
            let (tx, rx) = mpsc::channel::<Result<Bytes, Infallible>>(64);
            let data_dir = state.paths.data_dir.clone();
            tokio::spawn(async move {
                let mut stream = resp.bytes_stream();
                let mut raw_buf: Vec<u8> = Vec::new();
                let mut sse = AnthropicSseState::new(model.clone());
                let mut telem = UsageTelemetry::default();
                let mut stream_err: Option<String> = None;
                let mut client_disconnected = false;
                const MAX_SSE_LINE_BUF: usize = 2 * 1024 * 1024;
                'outer: while let Some(item) = stream.next().await {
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
                            && let Ok(v) = serde_json::from_str::<Value>(d)
                        {
                            telem.ingest_chunk(&v);
                            let frame = sse.push_openai_chunk(&v);
                            if !frame.is_empty() && tx.send(Ok(Bytes::from(frame))).await.is_err() {
                                client_disconnected = true;
                                stream_err = Some("client_disconnected".to_string());
                                break 'outer;
                            }
                        }
                    }
                }
                if stream_err.is_none() && !raw_buf.is_empty() {
                    let line = String::from_utf8_lossy(&raw_buf);
                    if let Some(d) = line.trim().strip_prefix("data:").map(str::trim)
                        && d != "[DONE]"
                        && let Ok(v) = serde_json::from_str::<Value>(d)
                    {
                        telem.ingest_chunk(&v);
                        let frame = sse.push_openai_chunk(&v);
                        if !frame.is_empty() && tx.send(Ok(Bytes::from(frame))).await.is_err() {
                            client_disconnected = true;
                            stream_err = Some("client_disconnected".to_string());
                        }
                    }
                }
                let end_frame = sse.finish();
                if !client_disconnected {
                    let _ = tx.send(Ok(Bytes::from(end_frame))).await;
                }
                let healed_tools = sse.healed_tools;
                let rec = TurnStatRecord {
                    session_id: "proxy-messages-sse".into(),
                    model: model.clone(),
                    backend: backend_name,
                    prompt_tokens: telem.prompt_tokens,
                    cached_tokens: telem.cached_tokens,
                    completion_tokens: telem.completion_tokens,
                    ttft_ms: telem.ttft_ms,
                    decode_tps: telem.decode_tps,
                    cache_hit_pct: telem.cache_hit_pct(),
                    tool_calls: 0,
                    tool_healed: healed_tools,
                    tool_errors: 0,
                    client: client_name.clone(),
                };
                let _ = tokio::task::spawn_blocking(move || {
                    if let Err(e) = ProfileStatsStore::new(&data_dir).record(&rec) {
                        eprintln!("[minus] profile_stats kayıt hatası (messages sse): {e}");
                    }
                })
                .await;
                global_api_monitor().record(ApiTraceEntry {
                    id: ApiMonitor::next_id("msg_sse"),
                    ts_ms: now_ms(),
                    protocol: proto_sse.into(),
                    endpoint: ep_label.into(),
                    client: client_name,
                    model,
                    status: if client_disconnected { 499 } else if stream_err.is_some() { 502 } else { 200 },
                    prompt_tokens: telem.prompt_tokens,
                    cached_tokens: telem.cached_tokens,
                    completion_tokens: telem.completion_tokens,
                    cache_hit_pct: telem.cache_hit_pct(),
                    ttft_ms: telem.ttft_ms,
                    duration_ms: t0.elapsed().as_millis() as u64,
                    healed_tools,
                    error: stream_err,
                    replay_payload: Some(super::redact_proxy_value(&body)),
                });
            });
            sse_response(rx)
        }
        Ok(resp) if resp.status().is_success() => {
            let val = match resp.json::<Value>().await {
                Ok(v) => v,
                Err(e) => {
                    let err_str = format!("upstream geçersiz JSON: {e}");
                    global_api_monitor().record(ApiTraceEntry {
                        id: ApiMonitor::next_id("msg_err"),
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
                        replay_payload: Some(super::redact_proxy_value(&body)),
                    });
                    return (
                        StatusCode::BAD_GATEWAY,
                        Json(json!({ "type": "error", "error": { "message": err_str } })),
                    )
                        .into_response();
                }
            };
            let mut telem = UsageTelemetry::default();
            telem.ingest_chunk(&val);
            let (out, healed) = openai_to_anthropic_response(&val, &model);
            let rec = TurnStatRecord {
                session_id: "proxy-messages".into(),
                model: model.clone(),
                backend: backend_name,
                prompt_tokens: telem.prompt_tokens,
                cached_tokens: telem.cached_tokens,
                completion_tokens: telem.completion_tokens,
                ttft_ms: telem.ttft_ms,
                decode_tps: telem.decode_tps,
                cache_hit_pct: telem.cache_hit_pct(),
                tool_calls: 0,
                tool_healed: healed,
                tool_errors: 0,
                client: client_name.clone(),
            };
            let stats_dir = state.paths.data_dir.clone();
            let _ = tokio::task::spawn_blocking(move || {
                if let Err(e) = ProfileStatsStore::new(&stats_dir).record(&rec) {
                    eprintln!("[minus] profile_stats kayıt hatası (messages sync): {e}");
                }
            })
            .await;
            global_api_monitor().record(ApiTraceEntry {
                id: ApiMonitor::next_id("msg"),
                ts_ms: now_ms(),
                protocol: proto_sync.into(),
                endpoint: ep_label.into(),
                client: client_name,
                model,
                status: 200,
                prompt_tokens: telem.prompt_tokens,
                cached_tokens: telem.cached_tokens,
                completion_tokens: telem.completion_tokens,
                cache_hit_pct: telem.cache_hit_pct(),
                ttft_ms: telem.ttft_ms,
                duration_ms: t0.elapsed().as_millis() as u64,
                healed_tools: healed,
                error: None,
                replay_payload: Some(super::redact_proxy_value(&body)),
            });
            Json(out).into_response()
        }
        Ok(resp) => {
            let code = resp.status();
            let txt = super::read_proxy_body_bounded(resp, 16 * 1024 * 1024).await;
            global_api_monitor().record(ApiTraceEntry {
                id: ApiMonitor::next_id("msg_err"),
                ts_ms: now_ms(),
                protocol: proto_sync.into(),
                endpoint: ep_label.into(),
                client: client_name,
                model,
                status: code.as_u16(),
                prompt_tokens: 0,
                cached_tokens: 0,
                completion_tokens: 0,
                cache_hit_pct: 0.0,
                ttft_ms: 0.0,
                duration_ms: t0.elapsed().as_millis() as u64,
                healed_tools: 0,
                error: Some(txt.chars().take(200).collect()),
                replay_payload: Some(super::redact_proxy_value(&body)),
            });
            (code, Json(json!({ "type": "error", "error": { "message": txt } }))).into_response()
        }
        Err(e) => {
            let err_str = e.to_string();
            global_api_monitor().record(ApiTraceEntry {
                id: ApiMonitor::next_id("msg_err"),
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
                replay_payload: Some(super::redact_proxy_value(&body)),
            });
            (
                StatusCode::BAD_GATEWAY,
                Json(json!({ "type": "error", "error": { "message": err_str } })),
            )
                .into_response()
        }
    }
}

pub async fn v1_embeddings(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Response {
    let t0 = Instant::now();
    let inputs: Vec<String> = match body.get("input") {
        Some(Value::String(s)) => vec![s.clone()],
        Some(Value::Array(arr)) => arr
            .iter()
            .filter_map(|x| x.as_str().map(String::from))
            .collect(),
        _ => Vec::new(),
    };
    let model_label = body
        .get("model")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("auto")
        .to_string();

    let allow_smart_cloud = !{
        let cfg = crate::v4::auth_mw::global_auth_config()
            .read()
            .unwrap_or_else(|e| e.into_inner());
        cfg.enabled && cfg.disable_tools_remote
    };
    if !inputs.is_empty() && allow_smart_cloud {
        let (vecs_opt, mode) =
            minus_rag::fetch_embeddings_smart(&state.http, &state.paths.data_dir, &inputs).await;
        if let Some(vecs) = vecs_opt {
            let data: Vec<Value> = vecs
                .into_iter()
                .enumerate()
                .map(|(i, emb)| {
                    json!({
                        "object": "embedding",
                        "index": i,
                        "embedding": emb
                    })
                })
                .collect();
            global_api_monitor().record(ApiTraceEntry {
                id: ApiMonitor::next_id("emb"),
                ts_ms: now_ms(),
                protocol: format!("embeddings_{mode}"),
                endpoint: "/v1/embeddings".into(),
                client: "embeddings".into(),
                model: model_label.clone(),
                status: 200,
                prompt_tokens: 0,
                cached_tokens: 0,
                completion_tokens: 0,
                cache_hit_pct: 0.0,
                ttft_ms: 0.0,
                duration_ms: t0.elapsed().as_millis() as u64,
                healed_tools: 0,
                error: None,
                replay_payload: None,
            });
            return (
                StatusCode::OK,
                Json(json!({
                    "object": "list",
                    "data": data,
                    "model": model_label,
                    "provider_mode": mode
                })),
            )
                .into_response();
        }
    }

    let embed_up = tokio::task::spawn_blocking(|| port_open(minus_rag::DEFAULT_EMBED_PORT))
        .await
        .unwrap_or(false);
    let (base_url, api_key) = if embed_up {
        (minus_rag::embed_base_url(), None)
    } else {
        let (_b, u, k) = active_backend_base_async(&state).await;
        (u, k)
    };
    let base_trimmed = base_url.trim_end_matches('/');
    let mut req = state
        .http
        .post(format!("{base_trimmed}/v1/embeddings"))
        .json(&body)
        .timeout(Duration::from_secs(300));
    if let Some(k) = api_key {
        req = req.bearer_auth(k);
    }
    match req.send().await {
        Ok(resp) => {
            let status = resp.status();
            let txt = super::read_proxy_body_bounded(resp, 16 * 1024 * 1024).await;
            global_api_monitor().record(ApiTraceEntry {
                id: ApiMonitor::next_id("emb"),
                ts_ms: now_ms(),
                protocol: "embeddings_proxy".into(),
                endpoint: "/v1/embeddings".into(),
                client: "embeddings".into(),
                model: model_label,
                status: status.as_u16(),
                prompt_tokens: 0,
                cached_tokens: 0,
                completion_tokens: 0,
                cache_hit_pct: 0.0,
                ttft_ms: 0.0,
                duration_ms: t0.elapsed().as_millis() as u64,
                healed_tools: 0,
                error: if status.is_success() { None } else { Some(txt.chars().take(200).collect()) },
                replay_payload: None,
            });
            (status, [(header::CONTENT_TYPE, "application/json")], txt).into_response()
        }
        Err(e) => {
            let err_str = e.to_string();
            global_api_monitor().record(ApiTraceEntry {
                id: ApiMonitor::next_id("emb_err"),
                ts_ms: now_ms(),
                protocol: "embeddings_proxy".into(),
                endpoint: "/v1/embeddings".into(),
                client: "embeddings".into(),
                model: model_label,
                status: 502,
                prompt_tokens: 0,
                cached_tokens: 0,
                completion_tokens: 0,
                cache_hit_pct: 0.0,
                ttft_ms: 0.0,
                duration_ms: t0.elapsed().as_millis() as u64,
                healed_tools: 0,
                error: Some(err_str.chars().take(200).collect()),
                replay_payload: None,
            });
            (StatusCode::BAD_GATEWAY, Json(json!({ "error": err_str }))).into_response()
        }
    }
}


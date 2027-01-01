//! Çok protokollü `/v1/*` proxy uçları (gerçek SSE streaming + non-streaming),
//! canlı `ApiMonitor`, `profile_stats.db` ve `minus start`.

mod compat;
mod relay;
#[cfg(test)]
mod relay_tests;
pub use compat::{v1_embeddings, v1_messages, v1_messages_count_tokens, v1_messages_lean, v1_responses, v1_responses_lean};

use axum::{
    extract::{rejection::JsonRejection, Path as AxumPath, Query, State},
    http::HeaderMap,
    response::{IntoResponse, Response},
    Json,
};
use minus_agent::AppState;
use minus_core::read_active_model_from_yaml;
use minus_engine::{ProfileStatsStore, UsageTelemetry};
use minus_proxy::{build_agent_launch_profile, ApiMonitor, ProxyError};
use relay::{error_response, fetch, stream, Engine, Exchange, Outcome, Reply};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    path::Path,
    sync::{Arc, OnceLock},
};

pub fn global_api_monitor() -> &'static Arc<ApiMonitor> {
    static MON: OnceLock<Arc<ApiMonitor>> = OnceLock::new();
    MON.get_or_init(|| ApiMonitor::new(200))
}

/// İstekteki model adının bu makinede neye karşılık geldiği.
#[derive(Clone, Debug)]
struct RequestContext {
    /// Motora giden ad.
    model: String,
    /// İstemcinin sorduğu ad; yanıtta aynısı yazılır.
    shown: String,
}

/// Claude Code ve Codex yan işlerde kendi bulut modellerinin adını gönderir; yerel motor bu adları tanımaz.
fn is_cloud_model_name(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    let name = name.rsplit('/').next().unwrap_or(&name);
    ["claude-", "gpt-", "chatgpt-", "codex-", "o1", "o3", "o4", "gemini-"].iter().any(|p| name.starts_with(p)) && !name.starts_with("gpt-oss")
}

fn request_context(yaml: &Path, requested: Option<&str>) -> Result<RequestContext, ProxyError> {
    let requested = requested.map(str::trim).filter(|m| !m.is_empty());
    if let Some(name) = requested {
        validate_proxy_model_name(name).map_err(ProxyError::bad_request)?;
    }
    let active = || read_active_model_from_yaml(yaml).0;
    let model = match requested {
        Some(name) if is_cloud_model_name(name) && minus_agent::find_strata_config_for_model(name).is_none() => active(),
        Some(name) => name.to_string(),
        None => active(),
    };
    Ok(RequestContext { shown: requested.map_or_else(|| model.clone(), str::to_string), model })
}

/// Motora gidecek gövdenin son hâli: gerçek model adı, istemcinin yazmadığı örnekleme ayarları, akış ölçümü ve düşük bağlam.
fn prepare(chat: &mut Value, context: &RequestContext, lean: bool) {
    const SAMPLING: [&str; 9] =
        ["temperature", "top_p", "top_k", "min_p", "repetition_penalty", "presence_penalty", "frequency_penalty", "penalty_last_n", "seed"];
    chat["model"] = json!(context.model);
    let config = minus_agent::find_strata_config_for_model(&context.model);
    if let Some(sampling) = config.as_ref().and_then(|c| c["sampling"].as_object()) {
        for key in SAMPLING {
            if let Some(value) = sampling.get(key).filter(|v| chat.get(key).is_none_or(Value::is_null) && (key != "penalty_last_n" || v.as_u64() != Some(0))) {
                chat[key] = value.clone();
            }
        }
    }
    if lean {
        apply_lean_proxy_optimization(chat);
    }
    minus_engine::attach_stream_usage_option(chat);
}

/// Aynı kayıt hem OpenAI hem Anthropic istemcisinin beklediği alanları taşır. Anthropic, bilinmeyen yayın tarihi için
/// 1970'i kabul eder.
fn model_entry(id: &str, context: u64, created: u64) -> Value {
    json!({
        "id": id, "object": "model", "created": created, "owned_by": "minus",
        "type": "model", "display_name": id, "created_at": "1970-01-01T00:00:00Z", "context_length": context, "max_input_tokens": context
    })
}

async fn active_model_entry(state: &Arc<AppState>) -> Value {
    let yaml = state.paths.qwen_yaml.clone();
    tokio::task::spawn_blocking(move || {
        let (model, _, context) = read_active_model_from_yaml(&yaml);
        // Ayar dosyasının tarihi: her istekte değişen bir tarih istemcinin model önbelleğini boşa düşürür.
        let created = std::fs::metadata(&yaml).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
        model_entry(&model, context, created)
    })
    .await
    .unwrap_or_else(|_| model_entry("", 0, 0))
}

pub async fn v1_models(State(state): State<Arc<AppState>>) -> Json<Value> {
    let entry = active_model_entry(&state).await;
    Json(json!({ "object": "list", "first_id": entry["id"], "last_id": entry["id"], "has_more": false, "data": [entry] }))
}

pub async fn v1_model(State(state): State<Arc<AppState>>, AxumPath(id): AxumPath<String>) -> Response {
    let entry = active_model_entry(&state).await;
    if entry["id"] == id.as_str() {
        return Json(entry).into_response();
    }
    let error = ProxyError::new(404, format!("Model bulunamadı: {id}"));
    error_response(&error, error.openai_body())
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

pub async fn v1_chat_completions(State(state): State<Arc<AppState>>, headers: HeaderMap, body: Result<Json<Value>, JsonRejection>) -> Response {
    let lean = header_requests_lean(&headers);
    chat_completions(state, headers, body, lean).await
}

pub async fn v1_chat_completions_lean(State(state): State<Arc<AppState>>, headers: HeaderMap, body: Result<Json<Value>, JsonRejection>) -> Response {
    chat_completions(state, headers, body, true).await
}

async fn chat_completions(state: Arc<AppState>, headers: HeaderMap, body: Result<Json<Value>, JsonRejection>, lean: bool) -> Response {
    let wants_stream = body.as_ref().is_ok_and(|b| b.0.get("stream").and_then(Value::as_bool) == Some(true));
    let label = format!("openai_chat{}{}", if wants_stream { "_sse" } else { "" }, if lean { "_lean" } else { "" });
    let mut exchange = Exchange::new(&state, &label, if lean { "/lean/v1/chat/completions" } else { "/v1/chat/completions" }, &headers);
    let fail = |exchange: Exchange, error: ProxyError| {
        exchange.record_failure(&error);
        error_response(&error, error.openai_body())
    };
    let mut body = match body {
        Ok(Json(body)) if body.is_object() => body,
        Ok(_) => return fail(exchange, ProxyError::bad_request("Gövde bir JSON nesnesi olmalı.")),
        Err(e) => return fail(exchange, ProxyError::new(e.status().as_u16(), e.body_text())),
    };
    let yaml = state.paths.qwen_yaml.clone();
    let prepared = tokio::task::spawn_blocking(move || {
        let context = request_context(&yaml, body.get("model").and_then(Value::as_str))?;
        prepare(&mut body, &context, lean);
        Ok((body, context))
    });
    let (body, context) = match prepared.await.unwrap_or_else(|e| Err(ProxyError::new(500, format!("İstek hazırlanamadı: {e}")))) {
        Ok(prepared) => prepared,
        Err(error) => return fail(exchange, error),
    };
    let engine = Engine::active(&state).await;
    exchange.model = context.model;
    exchange.backend = engine.name.clone();
    let call = engine.post("/v1/chat/completions", &body);
    exchange.request = Some(body);
    if wants_stream {
        return match stream(call, Reply::same(), exchange).await {
            Ok(response) => response,
            Err(failed) => fail(failed.1, failed.0),
        };
    }
    match fetch(call).await {
        Ok(value) => {
            let mut usage = UsageTelemetry::default();
            usage.ingest_chunk(&value);
            let tool_calls = value.pointer("/choices/0/message/tool_calls").and_then(Value::as_array).map_or(0, |c| c.len() as u32);
            exchange.record(Outcome { usage, tool_calls, ..Default::default() });
            Json(value).into_response()
        }
        Err(error) => fail(exchange, error),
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
    let (active_model, _, context) = tokio::task::spawn_blocking(move || read_active_model_from_yaml(&qwen_yaml))
        .await
        .unwrap_or_else(|_| (String::new(), String::new(), 0));
    let agent = body.get("agent").and_then(|v| v.as_str()).unwrap_or("claude");
    let model = body.get("model").and_then(|v| v.as_str()).filter(|s| !s.is_empty()).unwrap_or(&active_model);
    let lean = body.get("lean").and_then(|v| v.as_bool()).unwrap_or(false);
    let active_port = crate::server::actual_web_port().unwrap_or(state.paths.web_port);
    match build_agent_launch_profile(agent, active_port, model, lean, Some(context)) {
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

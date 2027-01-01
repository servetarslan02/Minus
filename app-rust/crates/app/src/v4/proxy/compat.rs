//! Başka protokol konuşan istemciler: Anthropic Messages (Claude Code), OpenAI Responses (Codex) ve gömme vektörleri.

use super::{
    header_requests_lean, prepare,
    relay::{error_response, fetch, stream, Engine, Exchange, Outcome, Reply},
    request_context, RequestContext,
};
use axum::{
    extract::{rejection::JsonRejection, State},
    http::HeaderMap,
    response::{IntoResponse, Response},
    Json,
};
use base64::Engine as _;
use minus_agent::{estimate_messages_tokens, AppState};
use minus_core::port_open;
use minus_engine::UsageTelemetry;
use minus_proxy::{
    anthropic_to_chat, chat_to_anthropic, chat_to_responses, offered_tools, responses_to_chat, AnthropicReply, EngineStream, ProxyError, ReplyWriter, ResponsesReply,
    ToolMap,
};
use serde_json::{json, Value};
use std::sync::Arc;

type Body = Result<Json<Value>, JsonRejection>;

#[derive(Clone, Copy, PartialEq)]
enum Protocol {
    Messages,
    Responses,
}

impl Protocol {
    fn error(self, error: &ProxyError) -> Response {
        error_response(error, if self == Self::Messages { error.anthropic_body() } else { error.openai_body() })
    }
}

pub async fn v1_messages(State(state): State<Arc<AppState>>, headers: HeaderMap, body: Body) -> Response {
    let lean = header_requests_lean(&headers);
    translated(Protocol::Messages, state, headers, body, lean).await
}

pub async fn v1_messages_lean(State(state): State<Arc<AppState>>, headers: HeaderMap, body: Body) -> Response {
    translated(Protocol::Messages, state, headers, body, true).await
}

pub async fn v1_responses(State(state): State<Arc<AppState>>, headers: HeaderMap, body: Body) -> Response {
    let lean = header_requests_lean(&headers);
    translated(Protocol::Responses, state, headers, body, lean).await
}

pub async fn v1_responses_lean(State(state): State<Arc<AppState>>, headers: HeaderMap, body: Body) -> Response {
    translated(Protocol::Responses, state, headers, body, true).await
}

/// İstemcinin gönderdiği belge (PDF, metin) yerel olarak okunur. Dosya okuyucular yol ister; içerik geçici dosyadan geçer.
fn read_document(media: &str, data: &str) -> Option<String> {
    let bytes = base64::engine::general_purpose::STANDARD.decode(data.trim()).ok()?;
    if media.starts_with("text/") || media == "application/json" {
        return String::from_utf8(bytes).ok();
    }
    if media != "application/pdf" {
        return None;
    }
    let path = std::env::temp_dir().join(format!("{}.pdf", minus_proxy::ApiMonitor::next_id("minus-belge")));
    let text = std::fs::write(&path, bytes).ok().and_then(|()| minus_rag::extract_pdf_text_basic(&path).ok());
    let _ = std::fs::remove_file(&path);
    text.filter(|t| !t.trim().is_empty())
}

struct Translated {
    chat: Value,
    tools: ToolMap,
    request: Value,
    context: RequestContext,
}

/// Çeviri belge açabilir ve modelin ayar dosyasını okur; bu yüzden ayrı iş parçacığında yapılır.
async fn translate(protocol: Protocol, state: &Arc<AppState>, request: Value, lean: bool) -> Result<Translated, ProxyError> {
    let yaml = state.paths.qwen_yaml.clone();
    tokio::task::spawn_blocking(move || {
        let context = request_context(&yaml, request.get("model").and_then(Value::as_str))?;
        let (mut chat, tools) = match protocol {
            Protocol::Messages => (anthropic_to_chat(&request, &context.model, &read_document)?, ToolMap::default()),
            Protocol::Responses => responses_to_chat(&request, &context.model, &read_document)?,
        };
        prepare(&mut chat, &context, lean);
        Ok(Translated { chat, tools, request, context })
    })
    .await
    .unwrap_or_else(|e| Err(ProxyError::new(500, format!("İstek çevrilemedi: {e}"))))
}

async fn translated(protocol: Protocol, state: Arc<AppState>, headers: HeaderMap, body: Body, lean: bool) -> Response {
    let (name, path) = if protocol == Protocol::Messages { ("anthropic_messages", "/v1/messages") } else { ("openai_responses", "/v1/responses") };
    let wants_stream = body.as_ref().is_ok_and(|b| b.0.get("stream").and_then(Value::as_bool) == Some(true));
    let label = format!("{name}{}{}", if wants_stream { "_sse" } else { "" }, if lean { "_lean" } else { "" });
    let mut exchange = Exchange::new(&state, &label, &format!("{}{path}", if lean { "/lean" } else { "" }), &headers);
    let fail = |exchange: Exchange, error: ProxyError| {
        exchange.record_failure(&error);
        protocol.error(&error)
    };
    let request = match body {
        Ok(Json(request)) => request,
        Err(e) => return fail(exchange, ProxyError::new(e.status().as_u16(), e.body_text())),
    };
    let Translated { chat, tools, request, context } = match translate(protocol, &state, request, lean).await {
        Ok(done) => done,
        Err(error) => return fail(exchange, error),
    };
    let engine = Engine::active(&state).await;
    exchange.model = context.model;
    exchange.backend = engine.name.clone();
    let offered = offered_tools(&chat);
    let call = engine.post("/v1/chat/completions", &chat);

    if wants_stream {
        let writer: Box<dyn ReplyWriter> = match protocol {
            Protocol::Messages => {
                let mut writer = AnthropicReply::new(&context.shown);
                writer.expected_input = estimated_tokens(&chat);
                Box::new(writer)
            }
            Protocol::Responses => Box::new(ResponsesReply::new(&context.shown, &request, tools)),
        };
        exchange.request = Some(request);
        let reply = Reply::Translated { engine: Box::new(EngineStream::new(offered)), writer };
        return match stream(call, reply, exchange).await {
            Ok(response) => response,
            Err(failed) => fail(failed.1, failed.0),
        };
    }

    let value = match fetch(call).await {
        Ok(value) => value,
        Err(error) => {
            exchange.request = Some(request);
            return fail(exchange, error);
        }
    };
    let (out, healed) = match protocol {
        Protocol::Messages => chat_to_anthropic(&value, &context.shown, offered),
        Protocol::Responses => chat_to_responses(&value, &context.shown, &request, tools, offered),
    };
    exchange.request = Some(request);
    let mut usage = UsageTelemetry::default();
    usage.ingest_chunk(&value);
    let items = out.get(if protocol == Protocol::Messages { "content" } else { "output" }).and_then(Value::as_array);
    let tool_calls = items.map_or(0, |i| i.iter().filter(|b| matches!(b["type"].as_str(), Some("tool_use" | "function_call" | "custom_tool_call"))).count() as u32);
    exchange.record(Outcome { usage, tool_calls, healed, failure: None });
    Json(out).into_response()
}

/// İletilerin ve araç şemalarının tahmini boyu; motor gerçek sayıyı yanıtın sonunda verir.
fn estimated_tokens(chat: &Value) -> u64 {
    let messages = chat["messages"].as_array().map_or(0, |m| estimate_messages_tokens(m));
    let tools = chat.get("tools").map_or(0, |t| estimate_messages_tokens(&[json!({ "role": "system", "content": t.to_string() })]));
    messages + tools
}

/// Claude Code sohbeti ne zaman sıkıştıracağına bu sayıyla karar verir.
pub async fn v1_messages_count_tokens(State(state): State<Arc<AppState>>, body: Body) -> Response {
    let request = match body {
        Ok(Json(request)) => request,
        Err(e) => return Protocol::Messages.error(&ProxyError::new(e.status().as_u16(), e.body_text())),
    };
    match translate(Protocol::Messages, &state, request, false).await {
        Ok(done) => Json(json!({ "input_tokens": estimated_tokens(&done.chat) })).into_response(),
        Err(error) => Protocol::Messages.error(&error),
    }
}

pub async fn v1_embeddings(State(state): State<Arc<AppState>>, headers: HeaderMap, body: Body) -> Response {
    let mut exchange = Exchange::new(&state, "embeddings", "/v1/embeddings", &headers);
    let fail = |exchange: Exchange, error: ProxyError| {
        exchange.record_failure(&error);
        error_response(&error, error.openai_body())
    };
    let body = match body {
        Ok(Json(body)) => body,
        Err(e) => return fail(exchange, ProxyError::new(e.status().as_u16(), e.body_text())),
    };
    let model = body.get("model").and_then(Value::as_str).filter(|s| !s.trim().is_empty()).unwrap_or("auto").to_string();
    exchange.model = model.clone();
    // Sayı dizisi (jeton kimlikleri) yerel gömme modelinde çözülemez; eksik sonuç yerine motora bırakılır.
    let inputs: Option<Vec<String>> = match body.get("input") {
        Some(Value::String(text)) => Some(vec![text.clone()]),
        Some(Value::Array(items)) => items.iter().map(|x| x.as_str().map(String::from)).collect(),
        _ => None,
    };
    if inputs.as_ref().is_none_or(Vec::is_empty) && !body.get("input").is_some_and(Value::is_array) {
        return fail(exchange, ProxyError::bad_request("input: metin ya da metin dizisi olmalı"));
    }
    let as_base64 = match body.get("encoding_format").and_then(Value::as_str) {
        Some("base64") => true,
        Some("float") | None => false,
        Some(other) => return fail(exchange, ProxyError::bad_request(format!("encoding_format desteklenmiyor: {other}"))),
    };
    let allow_cloud = {
        let config = crate::v4::auth_mw::global_auth_config().read().unwrap_or_else(|e| e.into_inner());
        !(config.enabled && config.disable_tools_remote)
    };
    if let Some(inputs) = inputs.filter(|i| allow_cloud && !i.is_empty())
        && let Some(embedded) = minus_rag::embed_texts(&state.paths.data_dir, minus_rag::EmbedRole::Document, &inputs).await
        && embedded.vectors.len() == inputs.len()
    {
        let mode = embedded.source.label();
        let data: Vec<Value> = embedded.vectors.into_iter().enumerate().map(|(index, vector)| {
            let vector = if as_base64 {
                json!(base64::engine::general_purpose::STANDARD.encode(vector.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>()))
            } else {
                json!(vector)
            };
            json!({ "object": "embedding", "index": index, "embedding": vector })
        }).collect();
        let tokens = estimate_messages_tokens(&[json!({ "role": "user", "content": inputs.join("\n") })]);
        exchange.protocol = format!("embeddings_{mode}");
        exchange.record(Outcome::default());
        return Json(json!({ "object": "list", "data": data, "model": model, "provider_mode": mode, "usage": { "prompt_tokens": tokens, "total_tokens": tokens } })).into_response();
    }

    exchange.protocol = "embeddings_proxy".into();
    let local = tokio::task::spawn_blocking(|| port_open(minus_rag::DEFAULT_EMBED_PORT)).await.unwrap_or(false);
    let engine = if local { Engine { name: "embed".into(), base_url: minus_rag::embed_base_url(), api_key: None } } else { Engine::active(&state).await };
    exchange.backend = engine.name.clone();
    match fetch(engine.post("/v1/embeddings", &body)).await {
        Ok(value) => {
            exchange.record(Outcome::default());
            Json(value).into_response()
        }
        Err(error) => fail(exchange, error),
    }
}

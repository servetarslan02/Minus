//! Üç protokolün ortak akış yolu: motora istek, sessizlikte bağlantıyı ayakta tutma, istemci koparsa motoru durdurma, kayıt.

use super::global_api_monitor;
use axum::{
    body::Body,
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use bytes::Bytes;
use futures_util::StreamExt;
use minus_agent::{get_strata_api_key, AppState};
use minus_core::{now_ms, port_open, read_active_model_from_yaml};
use minus_engine::{EngineRouter, ProfileStatsStore, TurnStatRecord, UsageTelemetry};
use minus_proxy::{ApiMonitor, ApiTraceEntry, EngineStream, ProxyError, ReplyWriter, SseReader};
use serde_json::{json, Value};
use std::{
    convert::Infallible,
    sync::{Arc, OnceLock},
    time::{Duration, Instant},
};
use tokio::{sync::mpsc, time::timeout};

/// Motorun ilk yanıtı bu süre içinde gelirse hata gerçek durum koduyla döner; gelmezse akış açılıp beklenir.
const HEADER_WAIT: Duration = Duration::from_secs(10);
/// Sessizlikte canlı tutma aralığı. Ara sunucular ve istemciler 60 saniye civarında bağlantıyı keser.
#[cfg(not(test))]
const KEEP_ALIVE: Duration = Duration::from_secs(10);
#[cfg(test)]
const KEEP_ALIVE: Duration = Duration::from_millis(60);
/// Motor bu kadar süre hiç bayt göndermezse takılmış sayılır. Uzun bağlamın okunması dakikalar sürebilir.
const IDLE_LIMIT: Duration = Duration::from_secs(1800);
const MAX_BODY_BYTES: usize = 32 * 1024 * 1024;

/// Uygulamanın ortak istemcisi 5 dakika sessizlikte bağlantıyı keser; yerel model uzun bir bağlamı daha uzun okuyabilir.
fn engine_client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| reqwest::Client::builder().connect_timeout(Duration::from_secs(10)).build().unwrap_or_default())
}

pub(super) struct Engine {
    pub(super) name: String,
    pub(super) base_url: String,
    pub(super) api_key: Option<String>,
}

impl Engine {
    pub(super) async fn active(state: &Arc<AppState>) -> Self {
        let paths = state.paths.clone();
        let fallback = || Self { name: "llama.cpp".into(), base_url: state.paths.llama_base(), api_key: None };
        let router = tokio::task::spawn_blocking(move || {
            let (active_model, _, _) = read_active_model_from_yaml(&paths.qwen_yaml);
            EngineRouter::from_paths(&paths, active_model, get_strata_api_key())
        });
        let Ok(router) = router.await else { return fallback() };
        if let Some(found) = router.select_active_endpoint(&state.paths).await {
            return Self { name: found.name, base_url: found.base_url, api_key: found.api_key };
        }
        let (port, strata) = (state.paths.strata_port, state.paths.strata_base());
        let open = tokio::task::spawn_blocking(move || port_open(port).then(get_strata_api_key)).await.ok().flatten();
        open.map_or_else(fallback, |api_key| Self { name: "strata".into(), base_url: strata, api_key })
    }

    pub(super) fn post(&self, path: &str, body: &Value) -> reqwest::RequestBuilder {
        let request = engine_client().post(format!("{}{path}", self.base_url.trim_end_matches('/'))).json(body);
        match &self.api_key {
            Some(key) => request.bearer_auth(key),
            None => request,
        }
    }
}

/// Bir isteğin başından sonuna kadar kaydı.
pub(super) struct Exchange {
    started: Instant,
    state: Arc<AppState>,
    pub(super) protocol: String,
    pub(super) endpoint: String,
    pub(super) client: String,
    pub(super) model: String,
    pub(super) backend: String,
    pub(super) request: Option<Value>,
}

/// İsteğin nasıl bittiği.
#[derive(Default)]
pub(super) struct Outcome {
    pub(super) usage: UsageTelemetry,
    pub(super) tool_calls: u32,
    pub(super) healed: u32,
    pub(super) failure: Option<(u16, String)>,
}

impl Exchange {
    pub(super) fn new(state: &Arc<AppState>, protocol: &str, endpoint: &str, headers: &HeaderMap) -> Self {
        let client = headers.get(header::USER_AGENT).and_then(|v| v.to_str().ok()).unwrap_or("bilinmeyen istemci").chars().take(200).collect();
        Self {
            started: Instant::now(),
            state: state.clone(),
            protocol: protocol.into(),
            endpoint: endpoint.into(),
            client,
            model: String::new(),
            backend: String::new(),
            request: None,
        }
    }

    /// Kişisel veri ve sır maskeleme ile veritabanı yazımı isteği bekletmez.
    pub(super) fn record(self, outcome: Outcome) {
        let duration_ms = self.started.elapsed().as_millis() as u64;
        tokio::task::spawn_blocking(move || {
            let Outcome { usage, tool_calls, healed, failure } = outcome;
            if usage.prompt_tokens + usage.completion_tokens > 0 {
                let record = TurnStatRecord {
                    session_id: format!("proxy-{}", self.protocol),
                    model: self.model.clone(),
                    backend: self.backend,
                    prompt_tokens: usage.prompt_tokens,
                    cached_tokens: usage.cached_tokens,
                    completion_tokens: usage.completion_tokens,
                    ttft_ms: usage.ttft_ms,
                    decode_tps: usage.decode_tps,
                    cache_hit_pct: usage.cache_hit_pct(),
                    tool_calls,
                    tool_healed: healed,
                    tool_errors: 0,
                    client: self.client.clone(),
                };
                if let Err(e) = ProfileStatsStore::new(&self.state.paths.data_dir).record(&record) {
                    eprintln!("[minus] profile_stats kayıt hatası ({}): {e}", self.protocol);
                }
            }
            let (status, error) = failure.map_or((200, None), |(status, error)| (status, Some(error)));
            global_api_monitor().record(ApiTraceEntry {
                id: ApiMonitor::next_id("req"),
                ts_ms: now_ms(),
                protocol: self.protocol,
                endpoint: self.endpoint,
                client: self.client,
                model: self.model,
                status,
                prompt_tokens: usage.prompt_tokens,
                cached_tokens: usage.cached_tokens,
                completion_tokens: usage.completion_tokens,
                cache_hit_pct: usage.cache_hit_pct(),
                ttft_ms: usage.ttft_ms,
                duration_ms,
                healed_tools: healed,
                error: error.map(|e| e.chars().take(200).collect()),
                replay_payload: self.request.as_ref().map(mask_personal_data),
            });
        });
    }

    pub(super) fn record_failure(self, error: &ProxyError) {
        self.record(Outcome { failure: Some((error.status, error.message.clone())), ..Default::default() });
    }
}

/// Sırları `ApiMonitor` maskeler; burada e-posta, telefon gibi kişisel veriler.
fn mask_personal_data(value: &Value) -> Value {
    match value {
        Value::String(text) => json!(minus_browser::redact_sensitive_text(text)),
        Value::Array(items) => items.iter().map(mask_personal_data).collect(),
        Value::Object(map) => map.iter().map(|(k, v)| (k.clone(), mask_personal_data(v))).collect::<serde_json::Map<_, _>>().into(),
        _ => value.clone(),
    }
}

/// Hata gövdesini istemcinin protokolünde yazar.
pub(super) fn error_response(error: &ProxyError, body: Value) -> Response {
    let status = StatusCode::from_u16(error.status).unwrap_or(StatusCode::BAD_GATEWAY);
    let mut response = (status, Json(body)).into_response();
    if let Some(wait) = error.retry_after.or((error.status == 503).then_some(3)) {
        response.headers_mut().insert(header::RETRY_AFTER, wait.into());
    }
    response
}

async fn engine_error(response: reqwest::Response) -> ProxyError {
    let status = response.status().as_u16();
    let retry_after = response.headers().get(header::RETRY_AFTER).and_then(|v| v.to_str().ok()?.trim().parse().ok());
    ProxyError::from_engine(status, &read_body(response).await.unwrap_or_default(), retry_after)
}

/// Motorun yanıtını okur; durum başarısızsa hataya çevirir.
async fn engine_reply(sent: Result<reqwest::Response, reqwest::Error>) -> Result<reqwest::Response, ProxyError> {
    match sent {
        Ok(response) if response.status().is_success() => Ok(response),
        Ok(response) => Err(engine_error(response).await),
        Err(e) if e.is_connect() => Err(ProxyError { retry_after: Some(5), ..ProxyError::new(503, "Model çalışmıyor: motora bağlanılamadı. Minus'ta modeli başlatın.") }),
        Err(e) => Err(ProxyError::new(502, format!("Motor isteği başarısız: {}", e.without_url()))),
    }
}

pub(super) async fn read_body(mut response: reqwest::Response) -> Result<String, ProxyError> {
    let mut body: Vec<u8> = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|e| ProxyError::new(502, format!("Motor yanıtı yarıda kesildi: {}", e.without_url())))? {
        if body.len() + chunk.len() > MAX_BODY_BYTES {
            return Err(ProxyError::new(502, "Motorun yanıtı boyut sınırını aştı."));
        }
        body.extend_from_slice(&chunk);
    }
    Ok(String::from_utf8_lossy(&body).into_owned())
}

/// Akışsız yanıtı JSON olarak okur.
pub(super) async fn fetch(request: reqwest::RequestBuilder) -> Result<Value, ProxyError> {
    let response = timeout(IDLE_LIMIT, request.send()).await.map_err(|_| ProxyError::new(504, "Motor zamanında yanıt vermedi."))?;
    let body = read_body(engine_reply(response).await?).await?;
    let value: Value = serde_json::from_str(&body).map_err(|e| ProxyError::new(502, format!("Motorun yanıtı okunamadı: {e}")))?;
    match ProxyError::from_event(None, &value) {
        Some(error) => Err(error),
        None => Ok(value),
    }
}

/// Motor akışının istemciye nasıl yazılacağı.
pub(super) enum Reply {
    /// Başka protokole çevrilir.
    Translated { engine: Box<EngineStream>, writer: Box<dyn ReplyWriter> },
    /// Aynı protokol: baytlar olduğu gibi geçer, yalnızca ölçüm için okunur.
    Same { reader: SseReader, whole_event: bool, ended: bool, tool_calls: u32 },
}

impl Reply {
    pub(super) fn same() -> Self {
        Self::Same { reader: SseReader::default(), whole_event: true, ended: false, tool_calls: 0 }
    }

    fn feed(&mut self, chunk: Bytes, usage: &mut UsageTelemetry) -> Result<Bytes, ProxyError> {
        match self {
            Self::Translated { engine, writer } => {
                let deltas = engine.push(&chunk, &mut |v| usage.ingest_chunk(v))?;
                Ok(deltas.into_iter().map(|d| writer.delta(d)).collect::<String>().into())
            }
            Self::Same { reader, whole_event, ended, tool_calls } => {
                for event in reader.push(&chunk)? {
                    inspect(&event.data, usage, ended, tool_calls);
                }
                *whole_event = chunk.ends_with(b"\n\n") || chunk.ends_with(b"\r\n\r\n");
                Ok(chunk)
            }
        }
    }

    fn keep_alive(&mut self) -> Bytes {
        match self {
            Self::Translated { writer, .. } => writer.keep_alive().into(),
            // Yorum satırı yalnızca olay sınırına konabilir.
            Self::Same { whole_event: true, .. } => Bytes::from_static(b": keep-alive\n\n"),
            Self::Same { .. } => Bytes::new(),
        }
    }

    /// Son olaylar ve varsa hata. Yarım kalan akış başarılı gibi kapatılmaz.
    fn end(&mut self, failure: Option<ProxyError>, usage: &mut UsageTelemetry) -> (Bytes, Option<ProxyError>) {
        match self {
            Self::Translated { engine, writer } => {
                let (deltas, mut finish) = engine.end(&mut |v| usage.ingest_chunk(v));
                let mut out: String = deltas.into_iter().map(|d| writer.delta(d)).collect();
                if let Some(error) = failure {
                    finish = minus_proxy::Finish::Failed(error);
                }
                out += &writer.finish(&finish, engine.usage());
                (out.into(), if let minus_proxy::Finish::Failed(error) = finish { Some(error) } else { None })
            }
            Self::Same { reader, ended, tool_calls, .. } => {
                for event in reader.finish() {
                    inspect(&event.data, usage, ended, tool_calls);
                }
                let failure = failure.or_else(|| (!*ended).then(|| ProxyError::new(502, "Motor yanıtı bitirmeden bağlantıyı kapattı.")));
                match failure {
                    Some(error) => (format!("\n\ndata: {}\n\n", error.openai_body()).into(), Some(error)),
                    None => (Bytes::new(), None),
                }
            }
        }
    }

    fn counts(&self) -> (u32, u32) {
        match self {
            Self::Translated { writer, .. } => (writer.tool_calls(), writer.healed()),
            Self::Same { tool_calls, .. } => (*tool_calls, 0),
        }
    }
}

fn inspect(data: &str, usage: &mut UsageTelemetry, ended: &mut bool, tool_calls: &mut u32) {
    if data.trim() == "[DONE]" {
        *ended = true;
        return;
    }
    let Ok(value) = serde_json::from_str::<Value>(data) else { return };
    usage.ingest_chunk(&value);
    // Motorun kendi hata olayı istemciye aynen geçti; ikincisi eklenmez.
    *ended |= value.get("error").is_some_and(|e| !e.is_null()) || value.pointer("/choices/0/finish_reason").is_some_and(|f| !f.is_null());
    let calls = value.pointer("/choices/0/delta/tool_calls").and_then(Value::as_array);
    *tool_calls += calls.map_or(0, |c| c.iter().filter(|c| c["id"].as_str().is_some_and(|i| !i.is_empty())).count() as u32);
}

/// Motora isteği gönderir ve yanıtını istemciye akıtır. Hata akış başlamadan belli olursa `Err` döner.
pub(super) async fn stream(request: reqwest::RequestBuilder, mut reply: Reply, exchange: Exchange) -> Result<Response, Box<(ProxyError, Exchange)>> {
    let mut pending = Box::pin(request.send());
    let ready = match timeout(HEADER_WAIT, &mut pending).await {
        Ok(sent) => match engine_reply(sent).await {
            Ok(response) => Some(response),
            Err(error) => return Err(Box::new((error, exchange))),
        },
        Err(_) => None,
    };
    let (tx, rx) = mpsc::channel::<Result<Bytes, Infallible>>(64);
    tokio::spawn(async move {
        let mut usage = UsageTelemetry::default();
        let first = match ready {
            Some(response) => Ok(response),
            None => match wait(&mut pending, &tx, &mut reply).await {
                Waited::Ready(sent) => engine_reply(sent).await,
                Waited::Idle => Err(ProxyError::new(504, "Motor zamanında yanıt vermedi.")),
                // Gönderim bırakılınca motora giden bağlantı da kapanır ve üretim durur.
                Waited::ClientLeft => return exchange.record(left(usage, &reply)),
            },
        };
        let failure = match first {
            Err(error) => Some(error),
            Ok(response) => {
                let mut body = Box::pin(response.bytes_stream());
                loop {
                    let sent = match wait(&mut body.next(), &tx, &mut reply).await {
                        Waited::Ready(Some(Ok(chunk))) => match reply.feed(chunk, &mut usage) {
                            Ok(out) => out.is_empty() || tx.send(Ok(out)).await.is_ok(),
                            Err(error) => break Some(error),
                        },
                        Waited::Ready(Some(Err(e))) => break Some(ProxyError::new(502, format!("Motor bağlantısı yanıt sürerken koptu: {}", e.without_url()))),
                        Waited::Ready(None) => break None,
                        Waited::Idle => break Some(ProxyError::new(504, "Motor uzun süre hiç çıktı üretmedi.")),
                        Waited::ClientLeft => false,
                    };
                    if !sent {
                        return exchange.record(left(usage, &reply));
                    }
                }
            }
        };
        let (out, failure) = reply.end(failure, &mut usage);
        if !out.is_empty() {
            let _ = tx.send(Ok(out)).await;
        }
        let (tool_calls, healed) = reply.counts();
        exchange.record(Outcome { usage, tool_calls, healed, failure: failure.map(|e| (e.status, e.message)) });
    });
    let body = futures_util::stream::unfold(rx, |mut rx| async { rx.recv().await.map(|item| (item, rx)) });
    Ok((
        [(header::CONTENT_TYPE, "text/event-stream; charset=utf-8"), (header::CACHE_CONTROL, "no-cache"), (header::HeaderName::from_static("x-accel-buffering"), "no")],
        Body::from_stream(body),
    )
        .into_response())
}

fn left(usage: UsageTelemetry, reply: &Reply) -> Outcome {
    let (tool_calls, healed) = reply.counts();
    Outcome { usage, tool_calls, healed, failure: Some((499, "client_disconnected".into())) }
}

enum Waited<T> {
    Ready(T),
    Idle,
    ClientLeft,
}

/// İşi beklerken sessizlikte canlı tutma olayı gönderir; istemci koparsa hemen döner.
async fn wait<F: Future + Unpin>(work: &mut F, tx: &mpsc::Sender<Result<Bytes, Infallible>>, reply: &mut Reply) -> Waited<F::Output> {
    let since = Instant::now();
    loop {
        tokio::select! {
            biased;
            done = &mut *work => return Waited::Ready(done),
            () = tx.closed() => return Waited::ClientLeft,
            () = tokio::time::sleep(KEEP_ALIVE) => {}
        }
        if since.elapsed() >= IDLE_LIMIT {
            return Waited::Idle;
        }
        let beat = reply.keep_alive();
        // Kanal doluysa istemci zaten okumakta geride; beklemenin anlamı yok.
        if !beat.is_empty() && matches!(tx.try_send(Ok(beat)), Err(mpsc::error::TrySendError::Closed(_))) {
            return Waited::ClientLeft;
        }
    }
}

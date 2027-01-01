//! Vekil uçları gerçek HTTP üzerinden, betiği testin yazdığı bir motora karşı.

use super::global_api_monitor;
use crate::v4::attach_v4_routes;
use axum::{
    body::Body,
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use bytes::Bytes;
use minus_agent::{AppState, LiveMetrics};
use minus_core::{AppPaths, ProcessSupervisor};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};

enum Step {
    Send(Bytes),
    Wait(u64),
    /// Bağlantı yarıda kopar.
    Reset,
    /// Uzun bekleyiş; istemci koparsa motorun isteği de düşmeli.
    Hang,
}

/// Motorun tek yanıtı: durum, başlık ve akış adımları.
struct Script {
    status: u16,
    steps: Mutex<Option<Vec<Step>>>,
    seen: Mutex<Option<Value>>,
    dropped: Arc<AtomicBool>,
}

struct Dropped(Arc<AtomicBool>);

impl Drop for Dropped {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

async fn answer(State(script): State<Arc<Script>>, Json(body): Json<Value>) -> Response {
    *script.seen.lock().unwrap() = Some(body);
    let steps = script.steps.lock().unwrap().take().unwrap_or_default();
    let guard = Dropped(script.dropped.clone());
    let stream = futures_util::stream::unfold((steps.into_iter(), guard), |(mut steps, guard)| async move {
        loop {
            let item = match steps.next()? {
                Step::Send(bytes) => Ok(bytes),
                Step::Wait(ms) => {
                    tokio::time::sleep(Duration::from_millis(ms)).await;
                    continue;
                }
                Step::Reset => Err(std::io::Error::other("koptu")),
                Step::Hang => {
                    tokio::time::sleep(Duration::from_secs(600)).await;
                    continue;
                }
            };
            return Some((item, (steps, guard)));
        }
    });
    (StatusCode::from_u16(script.status).unwrap(), Body::from_stream(stream)).into_response()
}

struct World {
    base: String,
    script: Arc<Script>,
    dir: std::path::PathBuf,
    servers: Vec<tokio::task::JoinHandle<()>>,
}

impl Drop for World {
    fn drop(&mut self) {
        self.servers.iter().for_each(|s| s.abort());
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

async fn serve(router: Router) -> (u16, tokio::task::JoinHandle<()>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    (port, tokio::spawn(async move { axum::serve(listener, router).await.unwrap() }))
}

async fn world(status: u16, steps: Vec<Step>) -> World {
    let script = Arc::new(Script { status, steps: Mutex::new(Some(steps)), seen: Mutex::default(), dropped: Arc::default() });
    let engine = Router::new().route("/health", get(|| async { "ok" })).route("/v1/chat/completions", post(answer)).with_state(script.clone());
    let (engine_port, engine_task) = serve(engine).await;
    let dir = std::env::temp_dir().join(minus_proxy::ApiMonitor::next_id("minus_relay_test"));
    std::fs::create_dir_all(dir.join("veri")).unwrap();
    let mut paths = AppPaths::from_env();
    paths.root = dir.clone();
    paths.data_dir = dir.clone();
    paths.qwen_yaml = dir.join("qwen4.yaml");
    paths.modeller_ini = dir.join("modeller.ini");
    paths.strata_port = 1;
    paths.llama_port = engine_port;
    paths.llama_server_exe = paths.root.join("motor-yok.exe");
    std::fs::write(&paths.qwen_yaml, "models:\n  Yerel:\n    provider: llama\n    provider_opts:\n      context_size: 65536\nagents:\n  minus:\n    model: Yerel\n").unwrap();
    let state = Arc::new(AppState {
        paths,
        http: reqwest::Client::new(),
        metrics_lock: Mutex::new(()),
        supervisor: ProcessSupervisor::new(),
        active_streams: Mutex::new(HashMap::new()),
        live_metrics: Mutex::new(LiveMetrics::default()),
    });
    let (port, app_task) = serve(attach_v4_routes(Router::new()).with_state(state)).await;
    World { base: format!("http://127.0.0.1:{port}"), script, dir, servers: vec![engine_task, app_task] }
}

impl World {
    async fn post(&self, path: &str, client: &str, body: &Value) -> reqwest::Response {
        reqwest::Client::new().post(format!("{}{path}", self.base)).header("user-agent", client).json(body).send().await.unwrap()
    }

    /// Kayıt arka planda yazılır.
    async fn trace(&self, client: &str) -> minus_proxy::ApiTraceEntry {
        for _ in 0..100 {
            if let Some(found) = global_api_monitor().list(200).into_iter().find(|e| e.client == client) {
                return found;
            }
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
        panic!("{client} kaydı yok");
    }
}

fn chunk(delta: Value, finish: Option<&str>) -> Step {
    Step::Send(format!("data: {}\n\n", json!({ "choices": [{ "index": 0, "delta": delta, "finish_reason": finish }] })).into())
}

fn messages(stream: bool) -> Value {
    json!({
        "model": "claude-haiku-4-5", "max_tokens": 100, "stream": stream, "messages": [{ "role": "user", "content": "selam" }],
        "tools": [{ "name": "read", "input_schema": { "type": "object" } }]
    })
}

#[tokio::test]
async fn a_slow_engine_is_kept_alive_and_split_bytes_survive() {
    let text = "data: {\"choices\":[{\"delta\":{\"content\":\"ğüşıöç İ\"}}]}\n\n";
    let cut = text.find('ş').unwrap() + 1;
    let (first, second) = text.as_bytes().split_at(cut);
    let script = vec![
        Step::Wait(250),
        Step::Send(Bytes::copy_from_slice(first)),
        Step::Wait(20),
        Step::Send(Bytes::copy_from_slice(second)),
        chunk(json!({}), Some("stop")),
        Step::Send("data: [DONE]\n\n".into()),
    ];
    let world = world(200, script).await;
    let raw = world.post("/v1/messages", "t-slow", &messages(true)).await.text().await.unwrap();
    assert!(raw.starts_with("event: message_start"), "{raw}");
    assert!(raw.contains("event: ping"), "sessizlikte canlı tutma olayı gelmeli");
    assert!(raw.contains("ğüşıöç İ") && raw.trim_end().ends_with("{\"type\":\"message_stop\"}"), "{raw}");
    assert!(raw.contains("\"model\":\"claude-haiku-4-5\""), "istemci sorduğu adı görmeli");
    let seen = world.script.seen.lock().unwrap().clone().unwrap();
    assert_eq!(seen["model"], "Yerel", "motora gerçek model adı gitmeli");
    assert_eq!(world.trace("t-slow").await.status, 200);
}

#[tokio::test]
async fn a_connection_lost_inside_a_tool_call_is_reported_not_run() {
    let call = json!({ "tool_calls": [{ "index": 0, "id": "c0", "function": { "name": "read", "arguments": "{\"path\":\"C:/onem" } }] });
    for (path, client, body) in [
        ("/v1/messages", "t-reset-a", messages(true)),
        ("/v1/responses", "t-reset-r", json!({ "model": "Yerel", "stream": true, "input": "selam", "tools": [{ "type": "function", "name": "read" }] })),
        ("/v1/chat/completions", "t-reset-c", json!({ "model": "Yerel", "stream": true, "messages": [] })),
    ] {
        let world = world(200, vec![chunk(call.clone(), None), Step::Wait(50), Step::Reset]).await;
        let raw = world.post(path, client, &body).await.text().await.unwrap();
        match path {
            "/v1/messages" => assert!(raw.contains("event: error") && !raw.contains("tool_use") && !raw.contains("message_stop"), "{raw}"),
            "/v1/responses" => assert!(raw.contains("response.failed") && !raw.contains("response.completed") && !raw.contains("output_item.done"), "{raw}"),
            _ => assert!(raw.contains("\"error\":{") && !raw.contains("[DONE]"), "{raw}"),
        }
        assert_eq!(world.trace(client).await.status, 502);
    }
}

#[tokio::test]
async fn engine_errors_keep_their_status_and_take_the_client_shape() {
    let overflow = r#"{"error":{"code":400,"message":"the request exceeds the available context size (40210 tokens, limit 32768)"}}"#;
    let engine = world(400, vec![Step::Send(overflow.into())]).await;
    let reply = engine.post("/v1/messages", "t-overflow", &messages(true)).await;
    assert_eq!(reply.status(), 400);
    let body: Value = reply.json().await.unwrap();
    assert_eq!(body["type"], "error");
    assert!(body["error"]["message"].as_str().unwrap().starts_with("prompt is too long"), "{body}");

    let engine = world(503, vec![Step::Send(r#"{"error":{"message":"Loading model"}}"#.into())]).await;
    let reply = engine.post("/v1/responses", "t-loading", &json!({ "input": "x" })).await;
    assert_eq!(reply.status(), 503);
    assert!(reply.headers().contains_key("retry-after"), "istemci bekleyip yeniden denemeli");
    assert_eq!(reply.json::<Value>().await.unwrap()["error"]["code"], "server_is_overloaded");

    // Motor 200 verip hatayı akışın içinde yazarsa da hata olarak ulaşmalı.
    let engine = world(200, vec![Step::Send("data: {\"error\":{\"code\":500,\"message\":\"bellek yetmedi\"}}\n\n".into())]).await;
    let raw = engine.post("/v1/messages", "t-inline", &messages(true)).await.text().await.unwrap();
    assert!(raw.contains("event: error") && raw.contains("bellek yetmedi"), "{raw}");

    let reply = engine.post("/v1/messages", "t-empty", &json!({})).await;
    assert_eq!((reply.status().as_u16(), reply.json::<Value>().await.unwrap()["error"]["type"].clone()), (400, json!("invalid_request_error")));
}

#[tokio::test]
async fn the_engine_stops_when_the_client_leaves() {
    let world = world(200, vec![chunk(json!({ "content": "a" }), None), Step::Hang]).await;
    let mut reply = world.post("/v1/messages", "t-left", &messages(true)).await;
    assert!(reply.chunk().await.unwrap().is_some());
    drop(reply);
    for _ in 0..100 {
        if world.script.dropped.load(Ordering::SeqCst) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    assert!(world.script.dropped.load(Ordering::SeqCst), "istemci gidince motor üretmeye devam etmemeli");
    assert_eq!(world.trace("t-left").await.status, 499);
}

#[tokio::test]
async fn plain_replies_models_and_token_counts() {
    let whole = json!({
        "choices": [{ "message": { "content": null, "tool_calls": [{ "id": "c0", "function": { "name": "read", "arguments": "{\"path\":\"a\"}" } }] }, "finish_reason": "tool_calls" }],
        "usage": { "prompt_tokens": 20, "completion_tokens": 5 }
    });
    let world = world(200, vec![Step::Send(whole.to_string().into())]).await;
    let message: Value = world.post("/v1/messages", "t-plain", &messages(false)).await.json().await.unwrap();
    assert_eq!((&message["stop_reason"], &message["content"][0]["input"]), (&json!("tool_use"), &json!({ "path": "a" })));
    assert_eq!(world.trace("t-plain").await.prompt_tokens, 20);

    let count: Value = world.post("/v1/messages/count_tokens", "t-count", &messages(false)).await.json().await.unwrap();
    assert!(count["input_tokens"].as_u64().unwrap() > 5, "{count}");

    let get = |path: &str| reqwest::get(format!("{}{path}", world.base));
    let (first, second): (Value, Value) = (get("/v1/models").await.unwrap().json().await.unwrap(), get("/lean/v1/models").await.unwrap().json().await.unwrap());
    assert_eq!(first, second, "model kaydı her istekte değişmemeli");
    assert_eq!((&first["data"][0]["id"], &first["data"][0]["context_length"]), (&json!("Yerel"), &json!(65536)));
    assert_eq!(get("/v1/models/Yerel").await.unwrap().status(), 200);
    assert_eq!(get("/v1/models/yok").await.unwrap().status(), 404);
}

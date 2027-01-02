//! Ayarın gerçekten işe yaradığı sınamaları: değer değişince motora giden istek de değişmeli.

use super::context_prep::{resolve_backend, resolve_ctx_size};
use super::*;
use crate::server::tests::make_test_state;

type Requests = Arc<Mutex<Vec<Value>>>;

/// Gelen istekleri saklayan sohbet sunucusu; `/v1/models` yanıtını test verir.
async fn engine(models: Value) -> (u16, Requests, tokio::task::JoinHandle<()>) {
    let requests = Requests::default();
    let seen = requests.clone();
    let chat = move |Json(body): Json<Value>| {
        seen.lock().unwrap().push(body);
        let answer = "data: {\"choices\":[{\"delta\":{\"content\":\"Tamam.\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n";
        std::future::ready(([(axum::http::header::CONTENT_TYPE, "text/event-stream")], answer))
    };
    let list = move || std::future::ready(Json(models.clone()));
    let app = Router::new().route("/v1/chat/completions", post(chat)).route("/v1/models", get(list));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    (port, requests, tokio::spawn(async move { let _ = axum::serve(listener, app).await; }))
}

fn state_with(tag: &str, llama_port: u16, ini: &str, yaml: &str) -> (Arc<AppState>, PathBuf) {
    let (base, dir) = make_test_state(tag);
    let mut paths = base.paths.clone();
    paths.llama_port = llama_port;
    fs::write(&paths.modeller_ini, ini).unwrap();
    fs::write(&paths.qwen_yaml, yaml).unwrap();
    let state = AppState {
        paths,
        http: Client::new(),
        metrics_lock: Mutex::new(()),
        supervisor: ProcessSupervisor::new(),
        active_streams: Mutex::new(HashMap::new()),
        live_metrics: Mutex::new(LiveMetrics::default()),
    };
    (Arc::new(state), dir)
}

async fn send(state: &Arc<AppState>, body: Value) -> String {
    let sid = "ayar-sohbeti";
    with_db_write(&state.paths.session_db, |c| c.execute("INSERT OR IGNORE INTO sessions (id, title) VALUES (?1, 'x')", params![sid])).unwrap();
    let answer = api_send_message(State(state.clone()), AxumPath(sid.to_string()), Json(body)).await;
    let bytes = axum::body::to_bytes(answer.into_body(), usize::MAX).await.unwrap();
    String::from_utf8_lossy(&bytes).into_owned()
}

const YAML: &str = "models:\n  yerel:\n    max_tokens: 3000\nagents:\n  minus:\n    model: yerel\n";

#[tokio::test]
async fn a_turn_without_a_level_uses_the_level_set_on_the_model() {
    let (port, requests, server) = engine(json!({ "data": [] })).await;
    let (state, dir) = state_with("ayar_duzey", port, "[yerel]\nmodel = a.gguf\nreasoning-effort = low\n", YAML);
    send(&state, json!({ "content": "selam" })).await;
    send(&state, json!({ "content": "selam", "reasoning_effort": "xhigh" })).await;
    fs::write(&state.paths.modeller_ini, "[yerel]\nmodel = a.gguf\nreasoning-effort = off\n").unwrap();
    send(&state, json!({ "content": "selam" })).await;
    let levels: Vec<Value> = requests.lock().unwrap().iter().map(|r| r["reasoning_effort"].clone()).collect();
    assert_eq!(levels, ["low", "xhigh", "none"]);
    server.abort();
    let _ = fs::remove_dir_all(dir);
}

#[tokio::test]
async fn the_local_answer_limit_is_not_sent_to_a_cloud_model() {
    let (port, requests, server) = engine(json!({ "data": [] })).await;
    let (state, dir) = state_with("ayar_bulut", port, "[yerel]\nmodel = a.gguf\n", YAML);
    send(&state, json!({ "content": "selam" })).await;
    let save = |limit: u64| {
        let provider = json!([{ "id": "b", "provider": "custom", "name": "B", "base_url": format!("{}/v1", minus_core::local_url(port)), "api_key": "k",
            "model": "bulut", "context_size": 64000, "max_tokens": limit, "enabled": true, "active": true }]);
        fs::write(state.paths.data_dir.join("cloud-providers.json"), provider.to_string()).unwrap();
    };
    save(0);
    send(&state, json!({ "content": "selam" })).await;
    save(7000);
    send(&state, json!({ "content": "selam" })).await;
    let sent: Vec<(Value, Value)> = requests.lock().unwrap().iter().map(|r| (r["model"].clone(), r["max_tokens"].clone())).collect();
    assert_eq!(sent, [(json!("yerel"), json!(3000)), (json!("bulut"), Value::Null), (json!("bulut"), json!(7000))]);
    server.abort();
    let _ = fs::remove_dir_all(dir);
}

#[tokio::test]
async fn parallel_requests_share_the_llama_context() {
    let ini = "[yerel]\nmodel = a.gguf\nctx-size = 32768\nparallel = 2\n";
    let (port, _, server) = engine(json!({ "data": [{ "id": "yerel", "context_length": 15000 }] })).await;
    let (state, dir) = state_with("ayar_paralel", port, ini, YAML);
    let backend = resolve_backend(&state, "yerel").await;
    assert_eq!(resolve_ctx_size(&state, &backend, 32768).await, 15000, "sunucunun bildirdiği pay");
    server.abort();
    let _ = fs::remove_dir_all(dir);

    let (port, _, server) = engine(json!({ "data": [] })).await;
    let (state, dir) = state_with("ayar_paralel", port, ini, YAML);
    let backend = resolve_backend(&state, "yerel").await;
    assert_eq!(resolve_ctx_size(&state, &backend, 32768).await, 16384, "eski sunucuda paylaşım ayardan hesaplanır");
    server.abort();
    let _ = fs::remove_dir_all(dir);
}

/// Ekran, modelde düzey yoksa `[*]` bölümündekini gösterir (useStudioCore.js:96); düzeysiz tur da onu kullanmalı.
#[tokio::test]
async fn genel_duzey_modelde_duzey_yokken_kullanilir() {
    let (port, requests, server) = engine(json!({ "data": [] })).await;
    let (state, dir) = state_with("denetim_genel", port, "[*]\nreasoning-effort = low\n[yerel]\nmodel = a.gguf\n", YAML);
    send(&state, json!({ "content": "selam" })).await;
    assert_eq!(requests.lock().unwrap()[0]["reasoning_effort"], "low");
    server.abort();
    let _ = fs::remove_dir_all(dir);
}

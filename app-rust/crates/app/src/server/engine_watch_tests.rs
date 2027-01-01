use super::*;
use crate::server::tests::make_test_state;

/// llama-server yerine geçen, kapısını testin açtığı motor.
struct FakeEngine {
    state: Arc<AppState>,
    dir: PathBuf,
}

impl FakeEngine {
    fn new(tag: &str) -> Self {
        let (base, dir) = make_test_state(tag);
        let mut paths = base.paths.clone();
        paths.llama_port = free_port();
        paths.strata_port = free_port();
        paths.logs_dir = dir.join("logs");
        paths.llama_server_exe = dir.join("motor.bat");
        paths.modeller_ini = dir.join("modeller.ini");
        paths.qwen_yaml = dir.join("qwen4.yaml");
        fs::write(&paths.llama_server_exe, "@ping -n 60 127.0.0.1 >NUL\r\n").unwrap();
        fs::write(&paths.modeller_ini, "[Yerel]\nmodel = C:\\m\\a.gguf\n").unwrap();
        fs::write(&paths.qwen_yaml, "models:\n  Yerel:\n    provider: llama\nagents:\n  minus:\n    model: Yerel\n").unwrap();
        let state = Arc::new(AppState {
            paths,
            http: Client::new(),
            metrics_lock: Mutex::new(()),
            supervisor: ProcessSupervisor::new(),
            active_streams: Mutex::new(HashMap::new()),
            live_metrics: Mutex::new(LiveMetrics::default()),
        });
        Self { state, dir }
    }

    /// Bir kez çalışmış, sonra `code` ile kapanmış motor.
    fn ended(&self, code: i32) {
        let child = std::process::Command::new("cmd").args(["/C", &format!("exit {code}")]).spawn().unwrap();
        self.state.supervisor.register_child(LLAMA, child, true);
        self.state.supervisor.mark_ready(LLAMA);
        while self.state.supervisor.exit_status(LLAMA).is_none() {
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn is_running(&self) -> bool {
        self.state.supervisor.snapshot().iter().any(|p| p.name == LLAMA && p.alive)
    }

    /// Yeni motor süreci başlayınca kapıyı açar; sohbete yanıt verir, yüklenen modelleri yazar.
    fn open_port_when_started(&self) -> (Arc<Mutex<Vec<Value>>>, tokio::task::JoinHandle<()>) {
        let state = self.state.clone();
        let loaded: Arc<Mutex<Vec<Value>>> = Arc::default();
        let seen = loaded.clone();
        let load = move |Json(body): Json<Value>| {
            seen.lock().unwrap().push(body);
            async { Json(json!({ "success": true })) }
        };
        let chat = || async {
            let body = "data: {\"choices\":[{\"delta\":{\"content\":\"Buradayım.\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n";
            ([(header::CONTENT_TYPE, "text/event-stream")], body)
        };
        let app = Router::new().route("/models/load", post(load)).route("/v1/chat/completions", post(chat));
        let server = tokio::spawn(async move {
            while !state.supervisor.snapshot().iter().any(|p| p.name == LLAMA && p.alive) {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            let listener = tokio::net::TcpListener::bind(("127.0.0.1", state.paths.llama_port)).await.unwrap();
            let _ = axum::serve(listener, app).await;
        });
        (loaded, server)
    }
}

impl Drop for FakeEngine {
    fn drop(&mut self) {
        self.state.supervisor.shutdown_all();
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

#[tokio::test]
async fn idle_crash_is_noticed_and_the_model_comes_back() {
    let engine = FakeEngine::new("watch_crash");
    let (loaded, server) = engine.open_port_when_started();
    engine.ended(3);
    let mut watch = Watch::default();
    watch.tick(&engine.state).await;
    assert!(engine.is_running() && port_open(engine.state.paths.llama_port));
    for _ in 0..200 {
        if !loaded.lock().unwrap().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(*loaded.lock().unwrap(), [json!({ "model": "Yerel" })]);

    // Çalışan motora dokunulmaz.
    let pid = engine.state.supervisor.snapshot()[0].pid;
    watch.tick(&engine.state).await;
    let now = engine.state.supervisor.snapshot();
    assert_eq!((now[0].pid, now[0].ready, watch.restarts.len()), (pid, true, 1));
    server.abort();
}

#[tokio::test]
async fn an_engine_that_was_stopped_or_is_in_use_is_left_alone() {
    let engine = FakeEngine::new("watch_leave");
    let mut watch = Watch::default();

    engine.ended(3);
    let turn = chat::local_backend_turn_lock(&format!("http://127.0.0.1:{}", engine.state.paths.llama_port)).lock_owned().await;
    watch.tick(&engine.state).await;
    assert!(!engine.is_running(), "süren yanıtın motorunu yanıt kendisi açar");
    drop(turn);

    stop_llama_server(&engine.state);
    watch.tick(&engine.state).await;
    assert!(!engine.is_running(), "kullanıcının durdurduğu motor açılmaz");

    engine.ended(0);
    watch.tick(&engine.state).await;
    assert!(!engine.is_running(), "kendi isteğiyle kapanan motor açılmaz");
    assert!(watch.restarts.is_empty());
}

#[tokio::test]
async fn a_crash_loop_stops_until_the_engine_works_again() {
    let engine = FakeEngine::new("watch_loop");
    let mut watch = Watch { restarts: vec![Instant::now(); MAX_RESTARTS].into(), gave_up: false };
    engine.ended(3);
    watch.tick(&engine.state).await;
    assert!(watch.gave_up && !engine.is_running());

    stop_llama_server(&engine.state);
    watch.tick(&engine.state).await;
    assert!(!watch.gave_up);
    let later = Instant::now() + RESTART_WINDOW;
    assert!(watch.may_restart(later) && watch.may_restart(later) && watch.may_restart(later) && !watch.may_restart(later));
}

/// Çöken motorun kapısı kapalıdır; mesaj "çalışan model yok" diye geri çevrilmemeli, motor açılıp yanıtlamalı.
#[tokio::test]
async fn a_message_after_an_idle_crash_reopens_the_engine_and_is_answered() {
    let engine = FakeEngine::new("watch_message");
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let app = build_api_router(engine.state.clone());
    let web = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let client = Client::new();
    let session: Value = client.post(format!("{base}/api/sessions")).json(&json!({})).send().await.unwrap().json().await.unwrap();
    let send = || client.post(format!("{base}/api/sessions/{}/send", session["id"].as_str().unwrap())).json(&json!({ "content": "Orada mısın?" })).send();

    let refused = send().await.unwrap();
    assert_eq!(refused.status(), StatusCode::SERVICE_UNAVAILABLE, "açılmamış motor mesajla açılmaz");

    let (_, server) = engine.open_port_when_started();
    engine.ended(3);
    let answered = send().await.unwrap();
    assert_eq!(answered.status(), StatusCode::OK);
    let events = answered.text().await.unwrap();
    assert!(events.contains("Buradayım."), "{events}");
    server.abort();
    web.abort();
}

#[tokio::test]
async fn updating_now_stops_the_local_answer_and_leaves_cloud_chats_alone() {
    let (state, dir) = super::tests::make_test_state("hemen_guncelle");
    let job = |local| {
        Arc::new(StreamJob {
            inner: std::sync::Mutex::new(StreamJobInner { events: vec![], done: false, cancelled: false, local, start_ts: 0, user_text: String::new() }),
            notify: tokio::sync::Notify::new(),
        })
    };
    let (own, cloud) = (job(true), job(false));
    state.active_streams.lock().unwrap().extend([("yerel".to_string(), own.clone()), ("bulut".to_string(), cloud.clone())]);
    let turn = Arc::new(tokio::sync::Mutex::new(()));
    let (held, answer) = (turn.clone().lock_owned().await, own.clone());
    tokio::spawn(async move {
        while !answer.inner.lock().unwrap().cancelled {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        drop(held);
    });
    models_cfg::stop_local_turns(&state, &turn).await;
    assert!(turn.try_lock().is_ok(), "yanıt durunca güncelleme başlayabilir");
    assert!(!cloud.inner.lock().unwrap().cancelled);
    let _ = std::fs::remove_dir_all(&dir);
}

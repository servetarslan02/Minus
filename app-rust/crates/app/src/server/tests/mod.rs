use super::*;

use std::collections::HashSet;

use std::sync::atomic::{AtomicU64, Ordering as TestAtomicOrdering};

mod agent_files;
mod background_jobs;
mod memory_rag;
mod mcp_tools;
mod model_engine;
mod hardening;
mod chat_flow;

static TEST_DIR_SEQ: AtomicU64 = AtomicU64::new(1);

struct TestDirGuard(PathBuf);

impl Drop for TestDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct TestServer {
    addr: std::net::SocketAddr,
    handle: tokio::task::JoinHandle<()>,
}

impl TestServer {
    async fn start(app: Router) -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        Self { addr, handle }
    }

    fn base_url(&self) -> String {
        format!("http://{}", self.addr)
    }

    fn port(&self) -> u16 {
        self.addr.port()
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.handle.abort();
    }
}

pub(super) fn make_test_state(tag: &str) -> (Arc<AppState>, PathBuf) {
    let seq = TEST_DIR_SEQ.fetch_add(1, TestAtomicOrdering::Relaxed);
    let dir = env::temp_dir().join(format!(
        "minus_app_test_{}_{}_{}_{}",
        tag,
        std::process::id(),
        now_ms(),
        seq
    ));
    let _ = fs::create_dir_all(&dir);
    let data_dir = dir.join("data");
    let _ = fs::create_dir_all(&data_dir);
    let session_db = data_dir.join("sessions.db");
    let memory_db = data_dir.join("memory.db");
    let _ = with_db_write(&session_db, |conn| {
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS sessions (
                id TEXT PRIMARY KEY,
                created_at TEXT,
                title TEXT,
                working_dir TEXT,
                input_tokens INTEGER DEFAULT 0,
                output_tokens INTEGER DEFAULT 0,
                cost REAL DEFAULT 0.0,
                starred INTEGER DEFAULT 0,
                safety_policy TEXT DEFAULT 'default',
                origin TEXT DEFAULT 'web'
            );
            CREATE TABLE IF NOT EXISTS session_items (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                session_id TEXT,
                position INTEGER,
                item_type TEXT,
                agent_name TEXT,
                message_json TEXT,
                summary_text TEXT,
                model TEXT,
                usage_json TEXT
            );",
        )
    });

    let mut paths = AppPaths::from_env();
    paths.root = dir.clone();
    paths.data_dir = data_dir.clone();
    paths.session_db = session_db;
    paths.memory_db = memory_db;
    paths.web_metrics_json = data_dir.join("web_metrics.json");
    paths.todos_json = data_dir.join("todos.json");
    paths.web_todos_json = data_dir.join("web_todos.json");
    paths.kurallar_md = data_dir.join("kurallar.md");
    paths.qwen_yaml = data_dir.join("qwen3.yaml");
    paths.modeller_ini = data_dir.join("modeller.ini");
    paths.notes_dir = data_dir.join("notlar");
    paths.skills_dir = data_dir.join("skills");
    paths.arac_index_db = data_dir.join("veri").join("arac-index.db");
    paths.logs_dir = dir.join("logs");
    // Makinede çalışan canlı strata/llama.cpp portlarına kazara bağlanmayı önle (kapalı port 1).
    paths.strata_port = 1;
    paths.llama_port = 1;
    paths.llama_server_exe = paths.root.join("motor-yok.exe");
    paths.web_port = 1;

    let state = Arc::new(AppState {
        paths,
        http: Client::new(),
        metrics_lock: Mutex::new(()),
        supervisor: ProcessSupervisor::new(),
        active_streams: Mutex::new(HashMap::new()),
        live_metrics: Mutex::new(LiveMetrics::default()),
    });
    (state, dir)
}

#[tokio::test]
async fn real_specialist_gateway_broken_json_healing_and_repetition_guard() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let round_counter = Arc::new(AtomicUsize::new(0));
    let rc = round_counter.clone();

    // Düşmanca LLM:
    // Tur 0: uzman_arac_cagir (stringified args ile not_yaz!) + bozuk/kapanmamış JSON ile dosya_yaz!
    // Tur 1..10: aynı dosya_oku çağrısını sonsuz döngüde tekrarlar -> RepetitionGuard döngüyü kesmeli!
    let hostile_llm = Router::new()
        .route(
            "/",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "text/html")],
                    "<html><head><meta name=\"strata-token\" content=\"tok_heal\"></head></html>",
                )
            }),
        )
        .route(
            "/api/monitor",
            get(|| async {
                Json(json!({
                    "phase": "idle",
                    "context": { "usedTokens": 600, "maxTokens": 32768 },
                    "requests": []
                }))
            }),
        )
        .route(
            "/v1/chat/completions",
            post(move |Json(_req): Json<Value>| {
                let rc = rc.clone();
                async move {
                    let r = rc.fetch_add(1, Ordering::SeqCst);
                    if r == 0 {
                        // uzman_arac_cagir: args alanını yerel modellerin sık yaptığı gibi JSON STRING olarak gönder
                        let uzman_args = serde_json::to_string(&json!({
                            "tool": "note_write",
                            "args": "{\"name\":\"uzman_test\",\"content\":\"Uzman ağ geçidi çalıştı\"}"
                        }))
                        .unwrap();
                        // Kasıtlı bozuk/kapanmamış JSON argümanı (son `}` eksik!)
                        let broken_json_args = r#"{"path":"healed_out.txt","content":"iyilestirildi""#;
                        let chunk = json!({
                            "choices": [{
                                "delta": {
                                    "tool_calls": [
                                        { "index": 0, "id": "c_uzm", "type": "function", "function": { "name": "call_expert_tool", "arguments": uzman_args } },
                                        { "index": 1, "id": "c_heal", "type": "function", "function": { "name": "write_file", "arguments": broken_json_args } }
                                    ]
                                },
                                "finish_reason": "tool_calls"
                            }]
                        });
                        let sse = format!("data: {chunk}\n\ndata: [DONE]\n\n");
                        return ([(header::CONTENT_TYPE, "text/event-stream")], sse).into_response();
                    }
                    // Tur 1..N: Sonsuz tekrar saldırısı (aynı dosya_oku çağrısı)
                    if r <= 6 {
                        let loop_args = r#"{"path":"healed_out.txt"}"#;
                        let chunk = json!({
                            "choices": [{
                                "delta": {
                                    "tool_calls": [
                                        { "index": 0, "id": format!("c_loop_{r}"), "type": "function", "function": { "name": "read_file", "arguments": loop_args } }
                                    ]
                                },
                                "finish_reason": "tool_calls"
                            }]
                        });
                        let sse = format!("data: {chunk}\n\ndata: [DONE]\n\n");
                        return ([(header::CONTENT_TYPE, "text/event-stream")], sse).into_response();
                    }
                    let sse = "data: {\"choices\":[{\"delta\":{\"content\":\"Döngü sonlandı.\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n";
                    ([(header::CONTENT_TYPE, "text/event-stream")], sse).into_response()
                }
            }),
        );

    let llm_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let llm_port = llm_listener.local_addr().unwrap().port();
    let llm_srv = tokio::spawn(async move {
        let _ = axum::serve(llm_listener, hostile_llm).await;
    });

    let (base_state, dir) = make_test_state("heal_loop");
    let mut paths = base_state.paths.clone();
    paths.strata_port = llm_port;
    paths.llama_port = 1;
    paths.llama_server_exe = paths.root.join("motor-yok.exe");
    let state = Arc::new(AppState {
        paths,
        http: Client::new(),
        metrics_lock: Mutex::new(()),
        supervisor: ProcessSupervisor::new(),
        active_streams: Mutex::new(HashMap::new()),
        live_metrics: Mutex::new(LiveMetrics::default()),
    });

    let app = build_api_router(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let client = Client::new();
    let base = format!("http://{addr}");
    let s: Value = client
        .post(format!("{base}/api/sessions"))
        .json(&json!({}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let sid = s["id"].as_str().unwrap().to_string();

    let sse = client
        .post(format!("{base}/api/sessions/{sid}/send"))
        .json(&json!({ "content": "Test et" }))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();

    // 1. Kapanmamış JSON iyileştirilip healed_out.txt aktif sohbetin sandbox/belgeler klasörüne yazılmış olmalı
    assert_eq!(
        fs::read_to_string(dir.join("calismalar").join("sohbetler").join(&sid).join("belgeler").join("healed_out.txt"))
            .expect("Bozuk JSON iyileştirilip dosya yazılmalı"),
        "iyilestirildi"
    );
    // 2. uzman_arac_cagir stringified args çözülüp not diske yazılmış olmalı
    let note_txt = read_note(&dir.join("data").join("notlar"), "uzman_test.md")
        .expect("uzman_arac_cagir not_yaz dosyayı oluşturmalı");
    assert_eq!(note_txt, "Uzman ağ geçidi çalıştı");
    // 3. RepetitionGuard sonsuz tekrar döngüsünü tespit edip engellemiş olmalı
    assert!(
        sse.contains("Tekrarlanan araç") || sse.contains("Tekrar koruması:"),
        "RepetitionGuard sonsuz döngüyü kesmeliydi, turlar={}, sse={sse}",
        round_counter.load(Ordering::SeqCst)
    );

    server.abort();
    llm_srv.abort();
    let _ = fs::remove_dir_all(&dir);
}

type Requests = Arc<Mutex<Vec<Value>>>;

/// Her sohbet isteğine sıradaki yanıtı veren sahte motor: `content` ya da `tool_calls` taşıyan bir `delta`.
/// Yanıtlar bitince sonuncusu yinelenir.
async fn scripted_engine(ctx: u64, answers: Vec<Value>) -> (u16, Requests, tokio::task::JoinHandle<()>) {
    let requests = Requests::default();
    let seen = requests.clone();
    let models = move || async move { Json(json!({ "data": [{ "id": "m", "meta": { "n_ctx": ctx } }] })) };
    let chat = move |Json(body): Json<Value>| {
        let mut seen = seen.lock().unwrap();
        let delta = answers[seen.len().min(answers.len() - 1)].clone();
        seen.push(body);
        let body = format!("data: {}\n\ndata: {{\"choices\":[{{\"delta\":{{}},\"finish_reason\":\"stop\"}}]}}\n\ndata: [DONE]\n\n", json!({ "choices": [{ "delta": delta }] }));
        std::future::ready(([(axum::http::header::CONTENT_TYPE, "text/event-stream")], body))
    };
    let app = Router::new().route("/v1/chat/completions", post(chat)).route("/v1/models", get(models));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (port, requests, server)
}

fn tool_call(id: &str, name: &str, args: Value) -> Value {
    json!({ "tool_calls": [{ "index": 0, "id": id, "type": "function", "function": { "name": name, "arguments": args.to_string() } }] })
}

/// Bağlam 32K; özet isteğine sabit bir özet, sohbet isteğine kısa bir yanıt döner. `overflow` doğruyken ilk sohbet
/// isteği "bağlam taştı" hatası alır.
async fn compaction_engine(overflow: bool, summary_delay: Duration) -> (u16, Requests, tokio::task::JoinHandle<()>) {
    let requests = Requests::default();
    let seen = requests.clone();
    let models = || async { Json(json!({ "data": [{ "id": "m", "meta": { "n_ctx": 32768 } }] })) };
    let chat = move |Json(body): Json<Value>| {
        let seen = seen.clone();
        async move {
            let is_summary = body["tool_choice"] == json!("none");
            let first_chat = !is_summary && !seen.lock().unwrap().iter().any(|r| r["tool_choice"] == json!("auto"));
            let first_summary = is_summary && !seen.lock().unwrap().iter().any(|r| r["tool_choice"] == json!("none"));
            seen.lock().unwrap().push(body);
            if is_summary {
                tokio::time::sleep(summary_delay).await;
            }
            if overflow && (first_chat || first_summary) {
                return (StatusCode::BAD_REQUEST, "request exceeds the available context size (32768 tokens)".to_string()).into_response();
            }
            let answer = if is_summary { "<think>iç ses</think>## Done\nMODEL_ÖZETİ hazır" } else { "Devam ediyorum." };
            let chunk = json!({ "choices": [{ "delta": { "content": answer } }] });
            let body = format!("data: {chunk}\n\ndata: {{\"choices\":[{{\"delta\":{{}},\"finish_reason\":\"stop\"}}]}}\n\ndata: [DONE]\n\n");
            ([(axum::http::header::CONTENT_TYPE, "text/event-stream")], body).into_response()
        }
    };
    let app = Router::new().route("/v1/chat/completions", post(chat)).route("/v1/models", get(models));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (port, requests, server)
}

/// Tur sayısını sınayan testlerde biten işten sonraki denetim turu kapalıdır; onun testleri `elestiri_testleri` içinde.
fn review_off(state: &AppState) {
    fs::write(state.paths.data_dir.join("self-review-config.json"), r#"{"enabled":false}"#).unwrap();
}

struct LongChat {
    state: Arc<AppState>,
    dir: PathBuf,
    client: Client,
    url: String,
    sid: String,
    requests: Requests,
    servers: [tokio::task::JoinHandle<()>; 2],
}

impl LongChat {
    /// `turns` turluk hazır bir sohbet; motor sahte, bağlamı 32K.
    async fn open(tag: &str, turns: usize, overflow: bool, summary_delay: Duration) -> Self {
        Self::with_engine(tag, turns, compaction_engine(overflow, summary_delay).await).await
    }

    async fn with_engine(tag: &str, turns: usize, (port, requests, engine): (u16, Requests, tokio::task::JoinHandle<()>)) -> Self {
        let (base_state, dir) = make_test_state(tag);
        let mut paths = base_state.paths.clone();
        paths.strata_port = port;
        paths.llama_port = 1;
        paths.llama_server_exe = paths.root.join("motor-yok.exe");
        let state = Arc::new(AppState {
            paths,
            http: Client::new(),
            metrics_lock: Mutex::new(()),
            supervisor: ProcessSupervisor::new(),
            active_streams: Mutex::new(HashMap::new()),
            live_metrics: Mutex::new(LiveMetrics::default()),
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let app = build_api_router(state.clone());
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        let client = Client::new();
        let created: Value = client.post(format!("{base}/api/sessions")).json(&json!({})).send().await.unwrap().json().await.unwrap();
        let sid = created["id"].as_str().unwrap().to_string();
        for i in 0..turns {
            let id = format!("c{i}");
            let tools = [
                json!({ "role": "assistant", "content": null, "tool_calls": [{ "id": id, "type": "function", "function": { "name": "read_file", "arguments": "{}" } }] }),
                json!({ "role": "tool", "tool_call_id": id, "name": "read_file", "content": format!("satır {i}") }),
            ];
            // Yer kaplayan, modelin kendi sözleridir; budama işe yaramaz ve sıra özete gelir.
            let answer = format!("YANIT_{i} {}", format!("satır {i} ").repeat(600));
            save_direct_turn_to_session_db(&state.paths.session_db, &sid, "minus", "m", &format!("İSTEK_{i} yap"), &tools, &answer, "", 1, 1);
        }
        let url = format!("{base}/api/sessions/{sid}");
        Self { state, dir, client, url, sid, requests, servers: [server, engine] }
    }

    async fn send(&self, content: &str) -> String {
        self.client.post(format!("{}/send", self.url)).json(&json!({ "content": content })).send().await.unwrap().text().await.unwrap()
    }

    fn requests(&self) -> Vec<Value> {
        self.requests.lock().unwrap().clone()
    }
}

impl Drop for LongChat {
    fn drop(&mut self) {
        self.servers.iter().for_each(|s| s.abort());
        let _ = fs::remove_dir_all(&self.dir);
    }
}

/// Uzun bir sohbeti sıkıştırtır; olayları, motora giden istekleri ve sonraki turda yüklenecek geçmişi döner.
async fn send_into_long_chat(tag: &str, turns: usize, overflow: bool) -> (String, Vec<Value>, Vec<Value>) {
    let chat = LongChat::open(tag, turns, overflow, Duration::ZERO).await;
    let events = chat.send("SON_İSTEK").await;
    let db = &chat.state.paths.session_db;
    let rows = load_session_messages(db, &chat.sid, None, HistoryRange::All);
    assert_eq!(rows.len(), turns * 4 + 2, "sıkıştırma mesaj silmez");
    let history = chat::compaction::load_compacted_history(db, &chat.sid);
    (events, chat.requests(), history)
}

fn assert_compacted(events: &str, requests: &[Value], history: &[Value], reason: &str) {
    assert!(events.contains("\"type\":\"context_compacting\""), "{events}");
    assert!(events.contains(&format!("\"reason\":\"{reason}\"")) && events.contains("\"persisted\":true"), "{events}");
    assert!(events.contains("\"source\":\"llm\"") && events.contains("Devam ediyorum."), "{events}");
    let summary = requests.iter().find(|r| r["tool_choice"] == json!("none")).unwrap();
    let chat = requests.last().unwrap();
    assert_eq!(chat["tool_choice"], json!("auto"));
    // Özet isteği sohbetle aynı istemi taşır; motor önbelleğindeki metni yeniden kullanır.
    for key in ["tools", "reasoning_effort", "chat_template_kwargs"] {
        assert_eq!(summary[key], chat[key], "{key}");
    }
    assert_eq!(summary["messages"][0], chat["messages"][0]);
    assert!(summary["tools"].as_array().is_some_and(|t| !t.is_empty()));
    let sent = chat["messages"][1]["content"].as_str().unwrap();
    assert!(sent.starts_with(minus_agent::SUMMARY_HEADER) && sent.contains("MODEL_ÖZETİ") && sent.contains("İSTEK_0"), "{sent}");
    assert!(!sent.contains("iç ses"));
    // Uygulama yeniden açılınca da model aynı metni görür.
    assert_eq!(history[0]["content"], chat["messages"][1]["content"]);
    assert_eq!(history.last().unwrap()["content"], json!("Devam ediyorum."));
}

fn path_in(messages: &str) -> String {
    let end = messages.find("resim.png").map_or(0, |i| i + "resim.png".len());
    let start = messages[..end].rfind("YOL=").map_or(end, |i| i + "YOL=".len());
    messages[start..end].replace("\\\\", "/")
}

/// Görsel okuyamayan motor: içinde resim olan isteği geri çevirir.
async fn blind_engine() -> (u16, Requests, tokio::task::JoinHandle<()>) {
    let requests = Requests::default();
    let seen = requests.clone();
    let models = || async { Json(json!({ "data": [{ "id": "m", "meta": { "n_ctx": 32768 } }] })) };
    let chat = move |Json(body): Json<Value>| {
        let text = body["messages"].to_string();
        seen.lock().unwrap().push(body);
        let delta = if text.contains("image_url") {
            return std::future::ready((StatusCode::BAD_REQUEST, "this server was started without the vision encoder").into_response());
        } else if text.contains("resim göremiyor") {
            json!({ "content": "Resmi göremedim, yazıyla sürdürdüm." })
        } else {
            tool_call("c1", "read_file", json!({ "path": path_in(&text) }))
        };
        let body = format!("data: {}\n\ndata: {{\"choices\":[{{\"delta\":{{}},\"finish_reason\":\"stop\"}}]}}\n\ndata: [DONE]\n\n", json!({ "choices": [{ "delta": delta }] }));
        std::future::ready(([(axum::http::header::CONTENT_TYPE, "text/event-stream")], body).into_response())
    };
    let app = Router::new().route("/v1/chat/completions", post(chat)).route("/v1/models", get(models));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (port, requests, server)
}

pub(super) fn bg_job_test_lock() -> &'static Mutex<()> {
    static LOCK: std::sync::OnceLock<Mutex<()>> = std::sync::OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

#[tokio::test]
async fn an_interrupted_run_is_offered_until_the_next_one_ends() {
    let (state, _dir) = make_test_state("ckpt_resume_e2e");
    let app = build_api_router(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("loopback bind");
    let addr = listener.local_addr().expect("local_addr");
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let base = format!("http://{addr}");
    let client = Client::new();

    let created: Value = client
        .post(format!("{base}/api/sessions"))
        .json(&json!({}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let sid = created["id"].as_str().unwrap().to_string();

    // 1. Kesintili checkpoint kaydet
    let store = GenerationRunStore::new(&state.paths.data_dir);
    store
        .save_checkpoint(
            "run_live_1",
            &sid,
            2,
            "interrupted",
            &json!({
                "request": "Ödeme modülünü tamamla",
                "completed_rounds": 2,
                "last_tool": "write_file",
                "mutated_paths": ["src/pay.rs"]
            }),
        )
        .unwrap();

    // 2. GET /api/sessions/{id}/checkpoint üzerinden görünür olmalı
    let got: Value = client
        .get(format!("{base}/api/sessions/{sid}/checkpoint"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(got["checkpoint"]["status"], json!("interrupted"));

    server.abort();
}

mod kayip_testleri;

mod dosya_testleri;

mod ek_dosya_testleri;

mod motor_testleri;

mod yukleme_testleri;

mod ofis_testleri;

mod elestiri_testleri;

mod medya_testleri;

mod gosterim_testleri;

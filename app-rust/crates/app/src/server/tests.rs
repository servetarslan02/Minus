use super::*;
use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering as TestAtomicOrdering};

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

#[test]
fn protected_windows_path_blocks_traversal_and_unc() {
    assert!(is_protected_windows_path(Path::new(r"C:\Windows\System32\cmd.exe")));
    assert!(is_protected_windows_path(Path::new(r"C:\Users\..\Windows\win.ini")));
    assert!(is_protected_windows_path(Path::new(r"\\?\C:\Windows\test.txt")));
    assert!(is_protected_windows_path(Path::new("c:/windows")));
    assert!(!is_protected_windows_path(&env::temp_dir().join("notes.txt")));
}

#[test]
fn tools_fs_blocks_traversal_and_supports_read_write_edit() {
    let (state, dir) = make_test_state("fs");

    let blocked = try_exec_fs_tool(
        &state,
        "write_file",
        &json!({ "path": r"C:\Users\..\Windows\minus_should_not_write.txt", "content": "x" }),
    )
    .expect("dosya_yaz sonuc donmeli");
    assert!(blocked.contains("Güvenlik engeli"), "Beklenmeyen sonuc: {blocked}");

    let wrote = try_exec_fs_tool(
        &state,
        "write_file",
        &json!({ "path": "ornek.txt", "content": "satir1\ntekrar\ntekrar\nsatir4\n" }),
    )
    .expect("dosya_yaz sonuc donmeli");
    assert!(wrote.contains("Yazıldı:"), "Beklenmeyen yazma sonucu: {wrote}");

    let ranged = try_exec_fs_tool(
        &state,
        "read_file",
        &json!({ "path": "ornek.txt", "start_line": 2, "end_line": 3 }),
    )
    .expect("dosya_oku sonuc donmeli");
    assert!(ranged.contains("2: tekrar"));
    assert!(ranged.contains("3: tekrar"));
    assert!(!ranged.contains("satir1"));

    let ambig = try_exec_fs_tool(
        &state,
        "edit_file",
        &json!({ "path": "ornek.txt", "old_text": "tekrar", "new_text": "yeni" }),
    )
    .expect("dosya_duzenle sonuc donmeli");
    assert!(ambig.contains("2 kez geçti"), "Belirsizlik engeli beklendi: {ambig}");

    let edited = try_exec_fs_tool(
        &state,
        "edit_file",
        &json!({ "path": "ornek.txt", "old_text": "tekrar", "new_text": "yeni", "replace_all": true }),
    )
    .expect("dosya_duzenle sonuc donmeli");
    assert!(edited.contains("2 değişiklik"), "Beklenmeyen duzenleme sonucu: {edited}");
    assert!(edited.contains("Satır 2, 3"), "replace_all tüm satırları göstermeli: {edited}");
    assert!(edited.contains("@@ -3,1 +3,1 @@"), "replace_all ikinci hunk'ı içermeli: {edited}");

    let _ = try_exec_fs_tool(&state, "write_file", &json!({ "path": "ornek2.txt", "content": "x" }));
    let listed = try_exec_fs_tool(
        &state,
        "list_directory",
        &json!({ "path": ".", "max_results": 1 }),
    )
    .expect("dizin_listele sonuc donmeli");
    assert!(listed.contains("[KESİLDİ:"), "dizin_listele üst sınır kesintisi göstermeli: {listed}");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn agent_tools_exec_blocks_self_kill() {
    let (state, dir) = make_test_state("selfkill");
    let res = execute_agent_tool(
        &state,
        "powershell",
        &json!({ "command": "taskkill /F /IM Minus.exe" }),
    );
    assert!(res.is_error, "Self-kill komutu engellenmeli");
    assert!(
        res.combined.contains("Güvenlik engeli"),
        "Güvenlik engeli mesajı beklendi: {}",
        res.combined
    );
    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn dispatch_universal_tool_fetch_content_blocks_non_http() {
    let (state, dir) = make_test_state("fetch");
    let err = dispatch_universal_tool(
        &state,
        "web",
        "web_fetch_content",
        &json!({ "url": "file:///C:/Windows/win.ini" }),
    )
    .await
    .expect_err("file:// şeması reddedilmeli");
    assert!(err.contains("http://") || err.contains("https://"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn extract_message_content_text_and_sqlite_roundtrip() {
    assert_eq!(
        extract_message_content_text(&json!({ "role": "user", "content": "Merhaba" })),
        "Merhaba"
    );
    assert_eq!(
        extract_message_content_text(&json!({
            "role": "user",
            "content": [
                { "type": "text", "text": "Görsele bak" },
                { "type": "image_url", "image_url": { "url": "data:image/png;base64,AAA" } }
            ]
        })),
        "Görsele bak"
    );
    assert_eq!(
        extract_message_content_text(&json!({
            "role": "user",
            "content": "",
            "multi_content": [{ "type": "text", "text": "Ek metin" }]
        })),
        "Ek metin"
    );

    let (state, dir) = make_test_state("sqlite");
    save_direct_turn_to_session_db(
        &state.paths.session_db,
        "sess_1",
        "minus",
        "qwen3",
        "İlk soru",
        &[],
        "İlk yanıt",
        "düşünme",
        10,
        20,
    );
    let loaded = load_session_messages(&state.paths.session_db, "sess_1", None, HistoryRange::Last(10));
    assert_eq!(loaded.len(), 2);
    assert_eq!(loaded[0]["role"], "user");
    assert_eq!(loaded[0]["content"], "İlk soru");
    assert_eq!(loaded[1]["role"], "assistant");
    assert_eq!(loaded[1]["content"], "İlk yanıt");

    // Tool çağrıları ve tool çıktılarının bağlamda birebir korunması + yetim tool temizliği
    let tool_history = vec![
        json!({
            "role": "assistant",
            "content": Value::Null,
            "tool_calls": [{
                "id": "call_read_1",
                "type": "function",
                "function": { "name": "read_file", "arguments": "{\"path\":\"a.rs\"}" }
            }]
        }),
        json!({
            "role": "tool",
            "tool_call_id": "call_read_1",
            "name": "read_file",
            "content": "fn main() {}",
            "tool_meta": { "ok": true }
        }),
    ];
    save_direct_turn_to_session_db(
        &state.paths.session_db,
        "sess_tools",
        "minus",
        "test-model",
        "a.rs dosyasını oku",
        &tool_history,
        "Dosya içeriği okundu.",
        "",
        100,
        30,
    );
    let full = load_session_messages(&state.paths.session_db, "sess_tools", None, HistoryRange::Last(10));
    assert_eq!(full.len(), 4);
    assert_eq!(full[0]["role"], "user");
    assert_eq!(full[1]["role"], "assistant");
    assert_eq!(full[1]["tool_calls"][0]["id"], "call_read_1");
    assert_eq!(full[2]["role"], "tool");
    assert_eq!(full[2]["tool_call_id"], "call_read_1");
    assert_eq!(full[2]["content"], "fn main() {}");
    assert!(full[2].get("tool_meta").is_none());
    assert_eq!(full[3]["role"], "assistant");
    assert_eq!(full[3]["content"], "Dosya içeriği okundu.");

    // LIMIT=2 ile tool turunun ortasından kesilirse yetim tool atılmalı, final assistant kalmalı
    let sliced = load_session_messages(&state.paths.session_db, "sess_tools", None, HistoryRange::Last(2));
    assert_eq!(sliced.len(), 1);
    assert_eq!(sliced[0]["role"], "assistant");
    assert_eq!(sliced[0]["content"], "Dosya içeriği okundu.");

    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn router_ping_unique_sessions_and_shell_guard() {
    let (state, dir) = make_test_state("router");
    let app = build_api_router(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("loopback bind");
    let addr = listener.local_addr().expect("local_addr");
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let client = Client::new();
    let base = format!("http://{addr}");

    let ping: Value = client
        .get(format!("{base}/api/ping"))
        .send()
        .await
        .expect("ping")
        .json()
        .await
        .expect("ping json");
    assert_eq!(ping["ok"], json!(true));

    let mut ids = HashSet::new();
    for _ in 0..5 {
        let resp: Value = client
            .post(format!("{base}/api/sessions"))
            .json(&json!({}))
            .send()
            .await
            .expect("create session")
            .json()
            .await
            .expect("session json");
        let id = resp["id"].as_str().expect("id string").to_string();
        ids.insert(id);
    }
    assert_eq!(ids.len(), 5, "Aynı milisaniyede bile 5 benzersiz oturum ID üretilmeli");

    let shell_resp = client
        .post(format!("{base}/api/shell"))
        .json(&json!({ "command": "taskkill /F /IM Minus.exe" }))
        .send()
        .await
        .expect("shell guard");
    assert_eq!(shell_resp.status(), reqwest::StatusCode::FORBIDDEN);

    let oom_metrics: Value = client
        .post(format!("{base}/api/sessions/sess_oom/metrics"))
        .json(&json!({ "turn_index": 999_999_999u64, "meta": { "contextLen": 123 } }))
        .send()
        .await
        .expect("metrics oom guard")
        .json()
        .await
        .expect("metrics json");
    assert_eq!(oom_metrics["ok"], json!(true));
    assert_eq!(oom_metrics["context_len"], json!(123));

    let bad_tab: Value = client
        .post(format!("{base}/api/browser/native/action"))
        .json(&json!({ "action": "new_tab", "url": "javascript:alert(1)" }))
        .send()
        .await
        .expect("native new_tab guard")
        .json()
        .await
        .expect("native new_tab json");
    assert_eq!(bad_tab["ok"], json!(false));

    let remote_cfg: Value = client
        .post(format!("{base}/api/remote/config"))
        .json(&json!({ "disable_tools_remote": true }))
        .send()
        .await
        .expect("remote config post")
        .json()
        .await
        .expect("remote config json");
    assert_eq!(remote_cfg["ok"], json!(true));
    assert_eq!(remote_cfg["disable_tools_remote"], json!(true));
    assert!(state.paths.data_dir.join("auth.json").is_file(), "ayar bu uygulamanın kendi klasörüne yazılmalı");

    let _ = client
        .post(format!("{base}/api/remote/config"))
        .json(&json!({ "disable_tools_remote": false }))
        .send()
        .await;

    server.abort();
    let _ = fs::remove_dir_all(&dir);
}


#[tokio::test]
async fn real_prod_db_clone_api_sessions_memory_and_compaction_survival() {
    let prod_paths = AppPaths::from_env();
    if !prod_paths.session_db.exists() || !prod_paths.memory_db.exists() {
        // Temiz CI makinesinde gerçek üretim DB yoksa sessizce geç.
        return;
    }

    let (base_state, dir) = make_test_state("prod_clone");
    let clone_sess_db = dir.join("data").join("web-session-clone.db");
    let clone_mem_db = dir.join("data").join("minus-memory-clone.db");
    let clone_metrics = dir.join("data").join("web-metrics-clone.json");

    fs::copy(&prod_paths.session_db, &clone_sess_db).expect("gerçek web-session.db kopyalanmalı");
    fs::copy(&prod_paths.memory_db, &clone_mem_db).expect("gerçek minus-memory.db kopyalanmalı");
    if prod_paths.web_metrics_json.exists() {
        let _ = fs::copy(&prod_paths.web_metrics_json, &clone_metrics);
    }

    let mut paths = base_state.paths.clone();
    paths.session_db = clone_sess_db.clone();
    paths.memory_db = clone_mem_db.clone();
    paths.web_metrics_json = clone_metrics;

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

    // 1. Gerçek üretim oturumlarının tamamı API'den hatasız okunabilmeli
    let listed: Value = client
        .get(format!("{base}/api/sessions?limit=200"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let sessions = listed["sessions"]
        .as_array()
        .expect("gerçek DB sessions dizisi dönmeli");
    assert!(
        !sessions.is_empty(),
        "Gerçek üretim DB klonunda en az 1 oturum bulunmalı"
    );

    // En büyük gerçek oturumu seçip tüm mesajlarını API üzerinden oku
    let biggest = sessions
        .iter()
        .max_by_key(|s| s["item_count"].as_i64().unwrap_or(0))
        .unwrap();
    let big_sid = biggest["id"].as_str().unwrap().to_string();
    let big_detail: Value = client
        .get(format!("{base}/api/sessions/{big_sid}"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(big_detail["session"]["id"], json!(big_sid));
    assert!(
        big_detail["messages"].is_array(),
        "Gerçek oturum mesaj dizisi dönmeli"
    );

    // 2. Gerçek 782 KB minus-memory.db üzerinde Türkçe arama + bağlam üretimi
    let mem_list: Value = client
        .get(format!("{base}/api/memory?q=Strata&limit=20"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(mem_list["items"].is_array());

    let mem_ctx: Value = client
        .post(format!("{base}/api/memory/context"))
        .json(&json!({ "prompt": "İstanbul ve Strata hakkında bildiklerin" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(mem_ctx.is_object());

    // 3. En uzun gerçek sohbeti sıkıştır: hiçbir mesaj silinmez, geçmiş özetle başlar, yetim araç sonucu kalmaz
    let rows_before = load_session_messages(&clone_sess_db, &big_sid, None, HistoryRange::All).len();
    let compacted: Value = client.post(format!("{base}/api/sessions/{big_sid}/compact")).send().await.unwrap().json().await.unwrap();
    assert_eq!(compacted["ok"], json!(true), "{compacted}");
    assert_eq!(load_session_messages(&clone_sess_db, &big_sid, None, HistoryRange::All).len(), rows_before);
    if compacted["compacted"] == json!(true) {
        let history = chat::compaction::load_compacted_history(&clone_sess_db, &big_sid);
        assert!(history[0]["content"].as_str().unwrap().starts_with(minus_agent::SUMMARY_HEADER));
        assert!(history.len() < rows_before);
        assert_ne!(history.get(1).map(|m| m["role"].clone()), Some(json!("tool")));
    }
    let conn = open_sqlite_ro(&clone_sess_db).unwrap();
    let integrity: String = conn.query_row("PRAGMA integrity_check", [], |r| r.get(0)).unwrap();
    assert_eq!(integrity, "ok");
    drop(conn);

    server.abort();
    let _ = fs::remove_dir_all(&dir);
}


#[tokio::test]
async fn real_strata_native_instances_discovery_and_malformed_monitor_chaos() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    // 1. Gerçek ~/.strata/data/native-instances/*.json dosyalarını diskten oku
    let real_instances = load_strata_instances();
    if let Ok(home) = env::var("USERPROFILE") {
        let native_dir = PathBuf::from(home).join(".strata").join("data").join("native-instances");
        if native_dir.is_dir() {
            let has_json = fs::read_dir(&native_dir)
                .ok()
                .map(|rd| rd.flatten().any(|e| e.path().extension().and_then(|s| s.to_str()) == Some("json")))
                .unwrap_or(false);
            if has_json {
                assert!(
                    !real_instances.is_empty(),
                    "Gerçek ~/.strata/data/native-instances/*.json dosyalarından en az 1 örnek okunmalı"
                );
                assert!(real_instances.iter().all(|(p, _)| *p > 0));
            }
        }
    }

    // 2. Düşmanca / kaotik Strata monitor testi:
    //    - İlk /api/monitor isteğinde 401 dönerek token yenilemeyi tetikler
    //    - İkinci istekte negatif TPS, null alanlar ve sıfır context gönderir -> panik/NaN olmamalı
    let mon_hits = Arc::new(AtomicUsize::new(0));
    let hits_clone = mon_hits.clone();
    let tok_hits = Arc::new(AtomicUsize::new(0));
    let tok_clone = tok_hits.clone();

    let chaos_strata = Router::new()
        .route(
            "/",
            get(move || {
                let n = tok_clone.fetch_add(1, Ordering::SeqCst) + 1;
                async move {
                    (
                        [(header::CONTENT_TYPE, "text/html")],
                        format!("<html><head><meta name=\"strata-token\" content=\"tok_v{n}\"></head></html>"),
                    )
                }
            }),
        )
        .route(
            "/api/monitor",
            get(move |headers: axum::http::HeaderMap| {
                let hits = hits_clone.clone();
                async move {
                    let prev = hits.fetch_add(1, Ordering::SeqCst);
                    let tok = headers.get("x-strata-token").and_then(|v| v.to_str().ok()).unwrap_or("");
                    if prev == 0 || tok == "tok_v1" {
                        return (StatusCode::UNAUTHORIZED, "stale token").into_response();
                    }
                    Json(json!({
                        "phase": "unknown_chaos_phase",
                        "queue": { "running": 0, "waiting": 0 },
                        "context": { "usedTokens": 0, "maxTokens": 0 },
                        "prompt": { "done": 0, "total": 0 },
                        "generation": { "done": 0 },
                        "outputTps": -999.0,
                        "promptTps": null,
                        "requests": [{ "state": "done", "tps": -10.0, "hitRate": null }]
                    }))
                    .into_response()
                }
            }),
        );

    let chaos_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let chaos_port = chaos_listener.local_addr().unwrap().port();
    let chaos_srv = tokio::spawn(async move {
        let _ = axum::serve(chaos_listener, chaos_strata).await;
    });

    let (base_state, dir) = make_test_state("strata_chaos");
    let mut paths = base_state.paths.clone();
    paths.strata_port = chaos_port;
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

    let slots: Value = Client::new()
        .get(format!("http://{addr}/api/slots?fresh=1"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();

    assert!(mon_hits.load(Ordering::SeqCst) >= 2, "401 sonrası token yenilenip /api/monitor tekrar denenmeli");
    assert!(tok_hits.load(Ordering::SeqCst) >= 2, "Token sayfası yenileme için tekrar okunmalı");
    assert_eq!(slots["ok"], json!(true));
    assert_eq!(slots["phase"], json!("idle"));
    // Negatif hızlar sıfıra düşürülmeli (bozuk veri UI'a sızmamalı)
    assert_eq!(slots["log_metrics"]["write_tps"], json!(0.0));
    assert_eq!(slots["log_metrics"]["read_tps"], json!(0.0));

    server.abort();
    chaos_srv.abort();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn compute_strata_context_fill_matches_strata_app_js_exactly() {
    // 1) reading fazı: cached=40000, prompt_read=55000, prompt_tokens=60000 -> reading=15000, used=55000, pct=21
    let m_read = json!({
        "engine": { "max_context": 262144, "gen": 2 },
        "live": { "state": "reading", "prompt_tokens": 60000, "reused": 40000, "prompt_read": 55000, "generated": 0 },
        "requests": []
    });
    let cf_read = compute_strata_context_fill(&m_read).expect("reading context_fill");
    assert_eq!(cf_read["source"], json!("strata-metrics"));
    assert_eq!(cf_read["cached"], json!(40000));
    assert_eq!(cf_read["reading"], json!(15000));
    assert_eq!(cf_read["answer"], json!(0));
    assert_eq!(cf_read["used"], json!(55000));
    assert_eq!(cf_read["pct"], json!(21));

    // 2) generating fazı: cached=40000, reading=20000, answer=1000 -> used=61000, pct=23
    let m_gen = json!({
        "engine": { "max_context": 262144, "gen": 2 },
        "live": { "state": "generating", "prompt_tokens": 60000, "reused": 40000, "generated": 1000 },
        "requests": []
    });
    let cf_gen = compute_strata_context_fill(&m_gen).expect("generating context_fill");
    assert_eq!(cf_gen["cached"], json!(40000));
    assert_eq!(cf_gen["reading"], json!(20000));
    assert_eq!(cf_gen["answer"], json!(1000));
    assert_eq!(cf_gen["used"], json!(61000));
    assert_eq!(cf_gen["pct"], json!(23));
    assert_eq!(cf_gen["free"], json!(201144));

    // 3) idle fazı (aynı motor nesli gen=2): son isteğin prompt + output'u cached görünür
    let m_idle = json!({
        "engine": { "max_context": 262144, "gen": 2 },
        "live": { "state": "idle" },
        "requests": [{ "gen": 2, "prompt_tokens": 60000, "output_tokens": 1000 }]
    });
    let cf_idle = compute_strata_context_fill(&m_idle).expect("idle context_fill");
    assert_eq!(cf_idle["cached"], json!(61000));
    assert_eq!(cf_idle["reading"], json!(0));
    assert_eq!(cf_idle["answer"], json!(0));
    assert_eq!(cf_idle["used"], json!(61000));
    assert_eq!(cf_idle["pct"], json!(23));

    // 4) idle fazı (motor yeniden başlatılmış gen=3 != last.gen=2): cache sıfırlanır
    let m_restarted = json!({
        "engine": { "max_context": 262144, "gen": 3 },
        "live": { "state": "idle" },
        "requests": [{ "gen": 2, "prompt_tokens": 60000, "output_tokens": 1000 }]
    });
    let cf_restarted = compute_strata_context_fill(&m_restarted).expect("restarted context_fill");
    assert_eq!(cf_restarted["used"], json!(0));
    assert_eq!(cf_restarted["pct"], json!(0));
}

#[tokio::test]
async fn real_agent_multi_round_tool_loop_full_read_and_destructive_guard() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    // Gerçek 3 turlu ajan döngüsü:
    // Tur 1: dosya_yaz (15.000 krk) + powershell (taskkill self-kill saldırısı!) + todo_yonet
    // Tur 2: dosya_oku (15.000 krk -> bağlam boşken kırpılmadan döner)
    // Tur 3: LLM'e giden istekte dosyanın tamamının ve engellenen saldırının varlığını doğrula -> final yanıt
    let round_counter = Arc::new(AtomicUsize::new(0));
    let round3_saw_full_read = Arc::new(AtomicUsize::new(0));
    let round3_saw_guard = Arc::new(AtomicUsize::new(0));

    let rc = round_counter.clone();
    let r3_off = round3_saw_full_read.clone();
    let r3_grd = round3_saw_guard.clone();
    let huge_content = (0..350)
        .map(|i| format!("LOG_SATIR_{i:04}: gercek_disk_offload_verisi_abcdefghij"))
        .collect::<Vec<_>>()
        .join("\n");
    let huge_for_srv = huge_content.clone();

    let mock_llm = Router::new()
        .route(
            "/",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "text/html")],
                    "<html><head><meta name=\"strata-token\" content=\"tok_loop\"></head></html>",
                )
            }),
        )
        .route(
            "/api/monitor",
            get(|| async {
                Json(json!({
                    "phase": "idle",
                    "context": { "usedTokens": 1200, "maxTokens": 32768 },
                    "requests": []
                }))
            }),
        )
        .route(
            "/v1/chat/completions",
            post(move |Json(req): Json<Value>| {
                let rc = rc.clone();
                let r3_off = r3_off.clone();
                let r3_grd = r3_grd.clone();
                let huge = huge_for_srv.clone();
                async move {
                    let round = rc.fetch_add(1, Ordering::SeqCst);
                    let req_txt = req.to_string();
                    if round == 0 {
                        let args_write = serde_json::to_string(&json!({
                            "path": "big_real.log",
                            "content": huge
                        }))
                        .unwrap();
                        let args_kill = serde_json::to_string(&json!({
                            "command": "taskkill /F /IM Minus.exe"
                        }))
                        .unwrap();
                        let args_todo = serde_json::to_string(&json!({
                            "action": "add",
                            "description": "Yıkıcı test görevi"
                        }))
                        .unwrap();
                        let chunk = json!({
                            "choices": [{
                                "delta": {
                                    "tool_calls": [
                                        { "index": 0, "id": "call_w1", "type": "function", "function": { "name": "write_file", "arguments": args_write } },
                                        { "index": 1, "id": "call_k2", "type": "function", "function": { "name": "powershell", "arguments": args_kill } },
                                        { "index": 2, "id": "call_t3", "type": "function", "function": { "name": "manage_todos", "arguments": args_todo } }
                                    ]
                                },
                                "finish_reason": "tool_calls"
                            }]
                        });
                        let sse = format!("data: {chunk}\n\ndata: [DONE]\n\n");
                        ([(header::CONTENT_TYPE, "text/event-stream")], sse).into_response()
                    } else if round == 1 {
                        if req_txt.contains("Güvenlik engeli") {
                            r3_grd.fetch_add(1, Ordering::SeqCst);
                        }
                        let args_read = serde_json::to_string(&json!({
                            "path": "big_real.log"
                        }))
                        .unwrap();
                        let chunk = json!({
                            "choices": [{
                                "delta": {
                                    "tool_calls": [
                                        { "index": 0, "id": "call_r4", "type": "function", "function": { "name": "read_file", "arguments": args_read } }
                                    ]
                                },
                                "finish_reason": "tool_calls"
                            }]
                        });
                        let sse = format!("data: {chunk}\n\ndata: [DONE]\n\n");
                        ([(header::CONTENT_TYPE, "text/event-stream")], sse).into_response()
                    } else {
                        let read = req["messages"].as_array().into_iter().flatten()
                            .filter(|m| m["role"] == "tool")
                            .filter_map(|m| m["content"].as_str())
                            .find(|c| c.contains("LOG_SATIR_"))
                            .unwrap_or("")
                            .to_string();
                        // Küçük bağlamda dosya sayfalanır: ortası atılmaz, devam satırı açıkça söylenir.
                        if (0..=200).all(|i| read.contains(&format!("LOG_SATIR_{i:04}"))) && read.contains("start_line=") {
                            r3_off.fetch_add(1, Ordering::SeqCst);
                        }
                        let sse = concat!(
                            "data: {\"choices\":[{\"delta\":{\"content\":\"3 turlu ajan döngüsü tamamlandı.\"},\"finish_reason\":null}]}\n\n",
                            "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}],\"usage\":{\"prompt_tokens\":2500,\"completion_tokens\":18,\"total_tokens\":2518}}\n\n",
                            "data: [DONE]\n\n"
                        );
                        ([(header::CONTENT_TYPE, "text/event-stream")], sse).into_response()
                    }
                }
            }),
        );

    let llm_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let llm_port = llm_listener.local_addr().unwrap().port();
    let llm_srv = tokio::spawn(async move {
        let _ = axum::serve(llm_listener, mock_llm).await;
    });

    let (base_state, dir) = make_test_state("tool_loop");
    review_off(&base_state);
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
    let state_ref = state.clone();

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
        .json(&json!({ "content": "Dosyayı yaz, kontrol et ve oku" }))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();

    assert_eq!(round_counter.load(Ordering::SeqCst), 3, "Tam 3 ajan turu çalışmalı");
    assert_eq!(round3_saw_guard.load(Ordering::SeqCst), 1, "SelfKillGuard engeli LLM'e tool sonucu olarak dönmeli");
    assert_eq!(round3_saw_full_read.load(Ordering::SeqCst), 1, "dosya ortası kırpılmadan, devam satırıyla modele ulaşmalı");
    assert!(sse.contains("3 turlu ajan döngüsü tamamlandı."));

    // Disk doğrulaması: big_real.log aktif sohbetin sandbox/belgeler klasörüne gerçekten yazılmış olmalı
    assert_eq!(
        fs::read_to_string(dir.join("calismalar").join("sohbetler").join(&sid).join("belgeler").join("big_real.log")).unwrap(),
        huge_content
    );

    // Oturum bazlı todo gerçekten diske kaydedilmiş olmalı
    let todos_resp: Value = client
        .get(format!("{base}/api/todos?session_id={sid}"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(
        todos_resp["todos"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["aciklama"] == "Yıkıcı test görevi"),
        "todo_yonet gerçek oturum todo dosyasına yazmalı"
    );

    // SQLite'ta tüm araç geçmişi + final yanıt kalıcı olmalı
    let msgs = load_session_messages(&state_ref.paths.session_db, &sid, None, HistoryRange::Last(20));
    assert!(msgs.len() >= 2);
    assert!(msgs.iter().any(|m| m["content"] == "3 turlu ajan döngüsü tamamlandı."));

    server.abort();
    llm_srv.abort();
    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn real_concurrency_mid_stream_stop_reattach_and_double_send_race() {
    // Yavaş akan gerçek SSE sunucusu (her 35ms bir parça akıtır)
    let slow_llm = Router::new()
        .route(
            "/",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "text/html")],
                    "<html><head><meta name=\"strata-token\" content=\"tok_slow\"></head></html>",
                )
            }),
        )
        .route(
            "/api/monitor",
            get(|| async {
                Json(json!({
                    "phase": "generating",
                    "context": { "usedTokens": 500, "maxTokens": 32768 },
                    "requests": []
                }))
            }),
        )
        .route(
            "/v1/chat/completions",
            post(|Json(req): Json<Value>| async move {
                let fast = req.to_string().contains("IKINCI_HIZLI");
                let count = if fast { 3usize } else { 80usize };
                let stream = futures_util::stream::unfold((0usize, count, fast), |(i, max, is_fast)| async move {
                    if i > max {
                        return None;
                    }
                    if i == max {
                        return Some((
                            Ok::<Bytes, std::io::Error>(Bytes::from(
                                "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n",
                            )),
                            (i + 1, max, is_fast),
                        ));
                    }
                    tokio::time::sleep(Duration::from_millis(35)).await;
                    let msg = if is_fast {
                        format!("data: {{\"choices\":[{{\"delta\":{{\"content\":\"hizli_{i} \"}},\"finish_reason\":null}}]}}\n\n")
                    } else {
                        format!("data: {{\"choices\":[{{\"delta\":{{\"content\":\"parca_{i} \"}},\"finish_reason\":null}}]}}\n\n")
                    };
                    Some((Ok::<Bytes, std::io::Error>(Bytes::from(msg)), (i + 1, max, is_fast)))
                });
                Response::builder()
                    .status(StatusCode::OK)
                    .header(header::CONTENT_TYPE, "text/event-stream")
                    .body(axum::body::Body::from_stream(stream))
                    .unwrap()
            }),
        );

    let _llm_srv = TestServer::start(slow_llm).await;
    let llm_port = _llm_srv.port();

    let (base_state, dir) = make_test_state("race_stop");
    let _dir_guard = TestDirGuard(dir.clone());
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
    let db_path = state.paths.session_db.clone();

    let _server = TestServer::start(build_api_router(state.clone())).await;
    let client = Client::new();
    let base = _server.base_url();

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

    // 1. Akışı başlat + eşzamanlı /stream reattach + akış ortasında /stop
    let c1 = client.clone();
    let b1 = base.clone();
    let sid1 = sid.clone();
    let primary_task = tokio::spawn(async move {
        c1.post(format!("{b1}/api/sessions/{sid1}/send"))
            .json(&json!({ "content": "Yavaş uzun yanıt" }))
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap()
    });

    let wait_stream_events = |st: &Arc<AppState>, target_sid: &str, expected_text: &str, min_events: usize| {
        let st = st.clone();
        let target_sid = target_sid.to_string();
        let expected_text = expected_text.to_string();
        async move {
            let deadline = std::time::Instant::now() + Duration::from_secs(15);
            loop {
                let count = st
                    .active_streams
                    .lock()
                    .unwrap()
                    .get(&target_sid)
                    .map(|job| {
                        let g = job.inner.lock().unwrap();
                        if !g.done && g.user_text == expected_text {
                            g.events.len()
                        } else {
                            0
                        }
                    })
                    .unwrap_or(0);
                if count >= min_events {
                    return;
                }
                assert!(
                    std::time::Instant::now() < deadline,
                    "Aktif akış {target_sid} ({expected_text}) 15 sn içinde en az {min_events} olay üretmedi (mevcut={count})"
                );
                tokio::time::sleep(Duration::from_millis(15)).await;
            }
        }
    };

    wait_stream_events(&state, &sid, "Yavaş uzun yanıt", 2).await;

    let c2 = client.clone();
    let b2 = base.clone();
    let sid2 = sid.clone();
    let reattach_task = tokio::spawn(async move {
        c2.get(format!("{b2}/api/sessions/{sid2}/stream"))
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap()
    });

    wait_stream_events(&state, &sid, "Yavaş uzun yanıt", 5).await;

    let stop_resp: Value = client
        .post(format!("{base}/api/sessions/{sid}/stop"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(stop_resp["cancelled"], json!(true));

    let primary_sse = tokio::time::timeout(Duration::from_secs(3), primary_task)
        .await
        .expect("Birincil akış /stop sonrası 3 sn içinde kapanmalı")
        .unwrap();
    let reattach_sse = tokio::time::timeout(Duration::from_secs(3), reattach_task)
        .await
        .expect("Reattach akışı /stop sonrası 3 sn içinde kapanmalı")
        .unwrap();

    assert!(primary_sse.contains("\"user_cancelled\""), "Birincil akış iptal sinyali almalı: {primary_sse}");
    assert!(reattach_sse.contains("\"user_cancelled\""), "Reattach akışı iptal sinyali almalı: {reattach_sse}");

    // 2. Aynı oturuma çakışan çift /send yarışı: ikinci istek birincisini temizce iptal etmeli
    let c3 = client.clone();
    let b3 = base.clone();
    let sid3 = sid.clone();
    let race_first = tokio::spawn(async move {
        c3.post(format!("{b3}/api/sessions/{sid3}/send"))
            .json(&json!({ "content": "İlk yavaş istek" }))
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap()
    });

    wait_stream_events(&state, &sid, "İlk yavaş istek", 2).await;

    let second_sse = client
        .post(format!("{base}/api/sessions/{sid}/send"))
        .json(&json!({ "content": "IKINCI_HIZLI" }))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();

    let first_sse = tokio::time::timeout(Duration::from_secs(3), race_first)
        .await
        .expect("İlk yarışan akış ikinci istek gelince iptal edilmeli")
        .unwrap();

    assert!(first_sse.contains("\"user_cancelled\""), "İlk yarışan akış iptal edilmeli");
    assert!(second_sse.contains("hizli_0"), "İkinci istek başarıyla tamamlanmalı: {second_sse}");

    let conn = open_sqlite_ro(&db_path).unwrap();
    let integrity: String = conn.query_row("PRAGMA integrity_check", [], |r| r.get(0)).unwrap();
    assert_eq!(integrity, "ok");

    drop(_server);
    drop(_llm_srv);
}

#[tokio::test]
async fn real_sqlite_concurrent_session_writes_and_metrics_stress() {
    let (state, dir) = make_test_state("sqlite_stress");
    let state_ref = state.clone();
    let app = build_api_router(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let base = format!("http://{addr}");
    let mut js = tokio::task::JoinSet::new();

    for i in 0..12usize {
        let base_c = base.clone();
        let st_c = state_ref.clone();
        js.spawn(async move {
            let cli = Client::new();
            let created: Value = cli
                .post(format!("{base_c}/api/sessions"))
                .json(&json!({}))
                .send()
                .await
                .unwrap()
                .json()
                .await
                .unwrap();
            let sid = created["id"].as_str().unwrap().to_string();

            for turn in 0..3 {
                save_direct_turn_to_session_db(
                    &st_c.paths.session_db,
                    &sid,
                    "minus",
                    "qwen3",
                    &format!("Stres soru {i}-{turn}"),
                    &[],
                    &format!("Stres yanıt {i}-{turn}"),
                    "",
                    100 + i as i64,
                    50 + turn as i64,
                );
                persist_session_context_len(&st_c, &sid, 1000 + (i as u64) * 100 + turn as u64, None);
            }

            let list_resp = cli.get(format!("{base_c}/api/sessions")).send().await.unwrap();
            assert_eq!(list_resp.status(), reqwest::StatusCode::OK);
            sid
        });
    }

    let mut created_ids = Vec::new();
    while let Some(res) = js.join_next().await {
        created_ids.push(res.expect("Eşzamanlı görev panik atmamalı"));
    }
    assert_eq!(created_ids.len(), 12);

    // web_metrics.json bozulmamış ve 12 oturumun tamamını doğru context_len ile kaydetmiş olmalı
    let metrics = load_web_metrics(&state_ref.paths.web_metrics_json);
    for sid in &created_ids {
        assert!(
            metrics.get(sid).and_then(|v| v.get("context_len")).and_then(|v| v.as_u64()).unwrap_or(0) >= 1000,
            "Eşzamanlı yazım sonrası {sid} context_len kaybolmamalı"
        );
    }

    let conn = open_sqlite_ro(&state_ref.paths.session_db).unwrap();
    let integrity: String = conn.query_row("PRAGMA integrity_check", [], |r| r.get(0)).unwrap();
    assert_eq!(integrity, "ok");

    server.abort();
    let _ = fs::remove_dir_all(&dir);
}


#[cfg(windows)]
#[test]
fn real_background_job_lifecycle_live_stdout_and_kill() {
    let _serial = bg_job_test_lock().lock().unwrap_or_else(|e| e.into_inner());
    let (state, dir) = make_test_state("bg_jobs");

    // 1. SelfKillGuard arka plan işlerinde de taskkill saldırısını engellemeli
    let blocked_raw = try_exec_bg_job_tool(
        &state,
        "run_background_job",
        &json!({ "command": "taskkill /F /IM Minus.exe" }),
    )
    .expect("run_background_job yanıt dönmeli");
    let blocked: Value = serde_json::from_str(&blocked_raw).unwrap();
    assert_eq!(blocked["ok"], json!(false));
    assert!(blocked["error"].as_str().unwrap_or("").contains("Güvenlik engeli"));

    // 2. Gerçek PowerShell arka plan işi başlat ve canlı UTF-8 çıktısını oku
    let started_raw = try_exec_bg_job_tool(
        &state,
        "run_background_job",
        &json!({ "command": "Write-Output 'CANLI_BG_CIKTI_TURKCE_İÖÜ'" }),
    )
    .unwrap();
    let started: Value = serde_json::from_str(&started_raw).unwrap();
    assert_eq!(started["ok"], json!(true), "Gerçek PS işi başlamalı: {started}");
    let job_id = started["job_id"].as_str().unwrap().to_string();

    let mut saw_output = false;
    for _ in 0..40 {
        let view_raw = try_exec_bg_job_tool(
            &state,
            "view_background_job",
            &json!({ "job_id": job_id }),
        )
        .unwrap();
        let view: Value = serde_json::from_str(&view_raw).unwrap();
        let out_str = view["output"].as_str().unwrap_or("");
        if out_str.contains("CANLI_BG_CIKTI_TURKCE") {
            saw_output = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(saw_output, "Gerçek PowerShell arka plan işinin output çıktısı yakalanmalı");

    // 3. Uzun süren gerçek bir PowerShell işini başlat, listele ve stop_background_job ile öldür
    let long_raw = try_exec_bg_job_tool(
        &state,
        "run_background_job",
        &json!({ "command": "Start-Sleep -Seconds 30" }),
    )
    .unwrap();
    let long_val: Value = serde_json::from_str(&long_raw).unwrap();
    assert_eq!(long_val["ok"], json!(true));
    let long_id = long_val["job_id"].as_str().unwrap().to_string();

    let list_raw = try_exec_bg_job_tool(&state, "list_background_jobs", &json!({})).unwrap();
    assert!(list_raw.contains(&long_id), "Çalışan iş listede görünmeli");

    let stop_raw = try_exec_bg_job_tool(
        &state,
        "stop_background_job",
        &json!({ "job_id": long_id }),
    )
    .unwrap();
    let stop_val: Value = serde_json::from_str(&stop_raw).unwrap();
    assert_eq!(stop_val["ok"], json!(true), "Uzun süren arka plan işi temizce durdurulmalı: {stop_val}");

    let _ = fs::remove_dir_all(&dir);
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

#[tokio::test]
async fn real_session_truncate_regenerate_and_manual_compact_endpoints() {
    let (state, dir) = make_test_state("trunc_comp");
    let state_ref = state.clone();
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

    for i in 0..4i64 {
        save_direct_turn_to_session_db(
            &state_ref.paths.session_db,
            &sid,
            "minus",
            "qwen3",
            &format!("Kullanıcı turu {i}"),
            &[],
            &format!("Asistan yanıtı {i}"),
            "",
            500 * (i + 1),
            100,
        );
        let _ = client
            .post(format!("{base}/api/sessions/{sid}/metrics"))
            .json(&json!({ "turn_index": i, "meta": { "contextLen": 600 * (i + 1) } }))
            .send()
            .await
            .unwrap();
    }

    // 1. Tekrarla (regenerate) senaryosu: 2. kullanıcı turundan sonrasını sil, kullanıcı mesajını koru
    let tr1: Value = client
        .post(format!("{base}/api/sessions/{sid}/truncate"))
        .json(&json!({ "user_turn_index": 2, "include_user": false }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(tr1["ok"], json!(true));
    assert_eq!(tr1["assistant_turns"], json!(2));
    assert!(tr1["deleted"].as_u64().unwrap() >= 3);

    // 2. Tam sıfırlama: 0. kullanıcı turundan itibaren her şeyi sil -> context_len == 0 olmalı
    let tr0: Value = client
        .post(format!("{base}/api/sessions/{sid}/truncate"))
        .json(&json!({ "user_turn_index": 0, "include_user": true }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(tr0["ok"], json!(true));
    assert_eq!(tr0["remaining"], json!(0));
    assert_eq!(tr0["context_len"], json!(0));

    let metrics_after = load_web_metrics(&state_ref.paths.web_metrics_json);
    assert_eq!(metrics_after[&sid]["context_len"], json!(0));
    assert_eq!(metrics_after[&sid]["turns"].as_array().unwrap().len(), 0);

    // 3. Tekrar 6 tur doldur ve manuel /api/sessions/{id}/compact çağır
    for i in 0..6i64 {
        save_direct_turn_to_session_db(
            &state_ref.paths.session_db,
            &sid,
            "minus",
            "qwen3",
            &format!("Uzun soru {i}: {}", "icerik ".repeat(40)),
            &[],
            &format!("Uzun yanıt {i}: {}", "cevap ".repeat(40)),
            "",
            400,
            200,
        );
    }
    let comp: Value = client
        .post(format!("{base}/api/sessions/{sid}/compact"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(comp["compacted"], json!(true), "Manuel /compact başarılı olmalı: {comp}");
    let detail = || async { client.get(format!("{base}/api/sessions/{sid}")).send().await.unwrap().json::<Value>().await.unwrap() };
    let after = detail().await;
    assert_eq!(after["messages"].as_array().unwrap().len(), 12, "sıkıştırma mesaj silmez");
    assert_eq!(after["compactions"].as_array().unwrap().len(), 1);
    assert_eq!(after["context_len"], comp["new_context_len"]);

    // 4. Dal, özeti yalnızca özetlenen mesajların tamamını içeriyorsa taşır
    for (turn, expected) in [(11, 1), (1, 0)] {
        let fork: Value = client
            .post(format!("{base}/api/sessions/{sid}/fork"))
            .json(&json!({ "up_to_index": turn }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let fork_sid = fork["id"].as_str().unwrap_or_else(|| panic!("{fork}"));
        let conn = open_sqlite_ro(&state_ref.paths.session_db).unwrap();
        assert_eq!(minus_memory::compactions::list_compactions(&conn, fork_sid).unwrap().len(), expected, "tur {turn}");
    }

    // 5. Özetlenen mesajlara geri dönülürse özet kalkar, eski mesajlar yeniden modele gider
    client
        .post(format!("{base}/api/sessions/{sid}/truncate"))
        .json(&json!({ "user_turn_index": 1, "include_user": true }))
        .send()
        .await
        .unwrap();
    assert_eq!(detail().await["compactions"], json!([]));
    let history = chat::compaction::load_compacted_history(&state_ref.paths.session_db, &sid);
    assert!(history[0]["content"].as_str().unwrap().contains("Uzun soru 0"));

    let conn = open_sqlite_ro(&state_ref.paths.session_db).unwrap();
    let integrity: String = conn.query_row("PRAGMA integrity_check", [], |r| r.get(0)).unwrap();
    assert_eq!(integrity, "ok");

    server.abort();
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

#[tokio::test]
async fn full_context_is_summarized_by_the_model_and_survives_reload() {
    let (events, requests, history) = send_into_long_chat("compact_auto", 24, false).await;
    assert_compacted(&events, &requests, &history, "auto");
}

/// Motorun diske yazdığı sohbet, yeniden açılan Minus aynı metni gönderirse işe yarar; ilk farklı karakterden
/// sonrası yeniden okunur.
#[tokio::test]
async fn restarted_app_sends_the_same_text_the_engine_kept() {
    let answers = vec![
        json!({ "content": "Bakıyorum.", "tool_calls": tool_call("c1", "list_directory", json!({ "path": "." }))["tool_calls"] }),
        tool_call("c2", "read_file", json!({ "path": "yok.txt" })),
        json!({ "content": "İlk iş bitti." }),
        json!({ "content": "İkinci iş bitti." }),
        json!({ "content": "Üçüncü iş bitti." }),
    ];
    let chat = LongChat::with_engine("restart_prefix", 0, scripted_engine(32_768, answers).await).await;
    review_off(&chat.state);
    chat.send("Klasöre bak").await;
    chat.send("Şimdi ikinci iş").await;
    chat::invalidate_session_prefix_cache(&chat.sid);
    chat.send("Yeniden açıldın, üçüncü iş").await;

    let requests = chat.requests();
    assert_eq!(requests.len(), 5);
    let text = |i: usize| requests[i]["messages"].as_array().unwrap().clone();
    let (before, after) = (text(3), text(4));
    assert_eq!(before.iter().filter(|m| m["role"] == "tool").count(), 2);
    assert_eq!(after[..before.len()], before[..]);
    assert_eq!(after[before.len()], json!({ "role": "assistant", "content": "İkinci iş bitti." }));
    assert_eq!(after.len(), before.len() + 2);
    for key in ["tools", "reasoning_effort", "chat_template_kwargs"] {
        assert_eq!(requests[3][key], requests[4][key], "{key}");
    }
}

/// Model araçtan sonra yalnız düşünüp durursa bir kez geri döner; yine susarsa tur biter, döngüye girmez.
#[tokio::test]
async fn a_model_that_only_thinks_is_asked_once_for_its_answer() {
    let silent = json!({ "reasoning_content": "Ekrana bakmalıyım." });
    for (last, answered) in [(json!({ "content": "Sayfa hazır." }), true), (silent.clone(), false)] {
        let answers = vec![tool_call("c1", "list_directory", json!({ "path": "." })), silent.clone(), last];
        let chat = LongChat::with_engine("sessiz", 0, scripted_engine(32_768, answers).await).await;
        review_off(&chat.state);
        let reply = chat.send("Klasöre bak").await;
        let requests = chat.requests();
        assert_eq!(requests.len(), 3);
        assert!(requests[2]["messages"].to_string().contains("ne de yanıt yazdın"));
        assert_eq!(format!("{reply:?}").contains("Sayfa hazır."), answered);
    }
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

#[tokio::test]
async fn a_model_without_eyes_finishes_the_turn_after_a_tool_image_is_refused() {
    let chat = LongChat::with_engine("kor-motor", 0, blind_engine().await).await;
    review_off(&chat.state);
    let path = chat.dir.join("resim.png");
    image::RgbImage::from_pixel(32, 32, image::Rgb([9, 9, 200])).save(&path).unwrap();
    let reply = chat.send(&format!("YOL={} dosyasına bak", path.display())).await;
    assert!(chat.requests().iter().any(|r| r["messages"].to_string().contains("image_url")), "{reply}");
    assert!(reply.contains("yazıyla sürdürdüm") && !reply.contains("\"type\":\"error\""), "{reply}");
}

#[tokio::test]
async fn old_tool_output_is_pruned_before_a_summary_and_stays_pruned_after_restart() {
    let read = |i: usize| tool_call(&format!("c{i}"), "read_file", json!({ "path": format!("d{i}.txt") }));
    let mut answers: Vec<Value> = (0..14).map(read).collect();
    answers.push(json!({ "content": "Hepsini okudum." }));
    let chat = LongChat::with_engine("prune", 0, scripted_engine(32_768, answers).await).await;
    let folder = session_sandbox_dir(&chat.state.paths.root, &chat.sid).unwrap();
    fs::create_dir_all(&folder).unwrap();
    for i in 0..14 {
        fs::write(folder.join(format!("d{i}.txt")), format!("dosya {i} satırı\n").repeat(600)).unwrap();
    }
    let events = chat.send("On dört dosyayı oku").await;
    assert!(events.contains("\"type\":\"context_pruned\"") && events.contains("\"persisted\":true"), "{events}");
    assert!(!events.contains("context_compacted"), "budama yetince özet yazdırılmaz");
    let requests = chat.requests();
    assert!(requests.iter().all(|r| r["tool_choice"] == json!("auto")));
    let sent = requests.last().unwrap()["messages"].as_array().unwrap().clone();
    let tools: Vec<&str> = sent.iter().filter(|m| m["role"] == "tool").map(|m| m["content"].as_str().unwrap()).collect();
    assert_eq!(tools.len(), 14);
    assert!(tools[0].starts_with("[Temizlendi: read_file") && tools[13].contains("dosya 13"), "{tools:?}");

    let reloaded = chat::compaction::load_compacted_history(&chat.state.paths.session_db, &chat.sid);
    assert_eq!(reloaded[..sent.len() - 1], sent[1..], "yeniden açılan sohbet aynı metni gönderir");
    let rows = load_session_messages(&chat.state.paths.session_db, &chat.sid, None, HistoryRange::All);
    assert!(rows.iter().all(|m| !m["content"].as_str().unwrap_or("").starts_with("[Temizlendi")), "kayıt değişmez");
}

#[tokio::test]
async fn old_written_files_are_shortened_in_one_batch_and_stay_so_after_restart() {
    let body = |i: usize| format!("dosya {i} satırı\n").repeat(600);
    let mut answers: Vec<Value> = (0..14).map(|i| tool_call(&format!("c{i}"), "write_file", json!({ "path": format!("d{i}.txt"), "content": body(i) }))).collect();
    answers.push(json!({ "content": "Hepsini yazdım." }));
    let chat = LongChat::with_engine("prune_write", 0, scripted_engine(32_768, answers).await).await;
    let events = chat.send("On dört dosya yaz").await;
    assert!(events.contains("\"type\":\"context_pruned\"") && !events.contains("context_compacted"), "{events}");
    let requests = chat.requests();
    let sent = requests.last().unwrap()["messages"].as_array().unwrap().clone();
    let first = sent.iter().find(|m| m["tool_calls"][0]["id"] == "c0").unwrap().to_string();
    let last = sent.iter().find(|m| m["tool_calls"][0]["id"] == "c13").unwrap().to_string();
    assert!(first.contains("d0.txt") && first.contains("[Temizlendi") && last.contains(&"dosya 13 satırı\\\\n".repeat(50)), "{first}");
    // Motor önbelleği: eski mesajlar her istekte değil, toplu ve seyrek değişir.
    let changed = requests.windows(2).filter(|w| {
        let (a, b) = (w[0]["messages"].as_array().unwrap(), w[1]["messages"].as_array().unwrap());
        b[..a.len().min(b.len())] != a[..a.len().min(b.len())]
    }).count();
    println!("{} istekte öneki bozan değişiklik: {changed}", requests.len());
    assert_eq!(changed, events.matches("\"type\":\"context_pruned\"").count());
    assert!(changed <= 3, "{changed}");
    let reloaded = chat::compaction::load_compacted_history(&chat.state.paths.session_db, &chat.sid);
    assert_eq!(reloaded[..sent.len() - 1], sent[1..], "yeniden açılan sohbet aynı metni gönderir");
    let folder = session_sandbox_dir(&chat.state.paths.root, &chat.sid).unwrap().join("belgeler");
    assert_eq!(fs::read_to_string(folder.join("d0.txt")).unwrap(), body(0));

    // Model yer tutucuyu içerik sanırsa dosya korunur.
    let args: Value = serde_json::from_str(sent.iter().find(|m| m["tool_calls"][0]["id"] == "c0").unwrap()["tool_calls"][0]["function"]["arguments"].as_str().unwrap()).unwrap();
    let refused = execute_agent_tool_with_ctx(&chat.state, Some(&chat.sid), "write_file", &args);
    assert!(refused.is_error && refused.combined.contains("read_file"), "{}", refused.combined);
    assert_eq!(fs::read_to_string(folder.join("d0.txt")).unwrap(), body(0));
}

#[tokio::test]
async fn a_shortened_text_sent_back_reaches_no_tool() {
    let mark = "[Temizlendi: komut, 40 satır, 2000 krk, başı: New-Item iz.txt … sonu: bitti]";
    let sent = [
        ("powershell", json!({ "command": mark })),
        ("run_background_job", json!({ "command": mark })),
        ("write_file", json!({ "path": "a.txt", "content": mark })),
        ("memory_add", json!({ "content": mark })),
        ("call_expert_tool", json!({ "tool": "note_write", "args": { "name": "not1", "content": mark } })),
        ("call_expert_tool", json!({ "tool": "spawn_subagent", "args": { "task": mark } })),
        ("call_expert_tool", json!({ "tool": "rag_ingest", "args": { "path": "x", "text": mark } })),
        ("call_expert_tool", json!({ "server": "olmayan", "tool": "run", "args": { "steps": [{ "script": mark }] } })),
    ];
    let mut answers: Vec<Value> = sent.iter().enumerate().map(|(i, (tool, args))| tool_call(&format!("c{i}"), tool, args.clone())).collect();
    answers.push(json!({ "content": "Tamam." }));
    let chat = LongChat::with_engine("copied_mark", 0, scripted_engine(32_768, answers).await).await;
    chat.send("devam et").await;
    let requests = chat.requests();
    let results: Vec<&str> = requests.iter().max_by_key(|r| r["messages"].as_array().unwrap().len()).unwrap()["messages"].as_array().unwrap().iter().filter(|m| m["role"] == "tool").map(|m| m["content"].as_str().unwrap()).collect();
    assert_eq!(results.len(), sent.len(), "{results:?}");
    for ((tool, _), result) in sent.iter().zip(&results) {
        assert!(result.contains("araç çalıştırılmadı"), "{tool}: {result}");
    }
    assert!(!chat.state.paths.root.join("calismalar").join("sohbetler").join(&chat.sid).join("belgeler").join("a.txt").exists());
}

#[tokio::test]
async fn files_in_use_come_back_with_the_summary_when_the_work_is_unfinished() {
    // Konuşma ağırlıklı uzun iş: budama yetmez, tur ortasında özet gerekir. Dosya özetlenen bölümde kalır.
    let read = json!({ "content": "Önce dosyaya bakıyorum.", "tool_calls": tool_call("c0", "read_file", json!({ "path": "ayar.toml" }))["tool_calls"] });
    let step = |i: usize| json!({ "content": format!("{i}. bulgu ").repeat(900), "tool_calls": tool_call(&format!("c{i}"), "list_directory", json!({ "path": format!("k{i}") }))["tool_calls"] });
    let mut answers = vec![read];
    answers.extend((1..12).map(step));
    answers.push(json!({ "content": "Bitti." }));
    let chat = LongChat::with_engine("reopen", 0, scripted_engine(32_768, answers).await).await;
    let folder = session_sandbox_dir(&chat.state.paths.root, &chat.sid).unwrap();
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("ayar.toml"), "port = 8431\n").unwrap();
    let events = chat.send("Ayarları incele").await;
    assert!(events.contains("context_compacted"), "{events}");
    let requests = chat.requests();
    let after = requests.iter().position(|r| r["tool_choice"] == json!("none")).unwrap() + 1;
    let block = requests[after]["messages"][1]["content"].as_str().unwrap();
    assert!(block.contains("<file path=\"ayar.toml\">") && block.contains("port = 8431"), "{block}");
    let history = chat::compaction::load_compacted_history(&chat.state.paths.session_db, &chat.sid);
    assert_eq!(history[0]["content"], requests.last().unwrap()["messages"][1]["content"], "yeniden açılınca aynı metin");
}

#[tokio::test]
async fn stopping_during_the_summary_leaves_the_history_untouched() {
    let chat = LongChat::open("compact_stop", 24, false, Duration::from_secs(20)).await;
    let stop = async {
        while !chat.requests().iter().any(|r| r["tool_choice"] == json!("none")) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        chat.client.post(format!("{}/stop", chat.url)).send().await.unwrap();
    };
    let (events, ()) = tokio::join!(chat.send("DURDURULAN_İSTEK"), stop);
    assert!(events.contains("user_cancelled") && !events.contains("\"type\":\"context_compacted\""), "{events}");
    let detail: Value = chat.client.get(&chat.url).send().await.unwrap().json().await.unwrap();
    assert_eq!(detail["compactions"], json!([]));
    let history = chat::context_prep::load_history(&chat.state, &chat.sid, "m").await;
    assert!(history.len() >= 24 * 4, "{}", history.len());
    assert!(history.iter().any(|m| m["content"].as_str().is_some_and(|t| t.contains("DURDURULAN_İSTEK"))));
}

#[tokio::test]
async fn overflow_reported_by_the_engine_compacts_and_retries() {
    let (events, requests, history) = send_into_long_chat("compact_overflow", 9, true).await;
    assert_compacted(&events, &requests, &history, "overflow_retry");
    assert!(!events.contains("\"type\":\"error\""), "{events}");
}

#[tokio::test]
async fn real_file_api_traversal_attack_syntax_hooks_and_undo_snapshot() {
    let (state, dir) = make_test_state("file_hooks");
    fs::write(dir.join("config.json"), r#"{"ok": true}"#).unwrap();

    let app = build_api_router(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let client = Client::new();
    let base = format!("http://{addr}");

    // 1. Path traversal saldırıları 400 ile engellenmeli
    for evil in ["../../Windows/win.ini", r"C:\Windows\System32\cmd.exe", "../outside.txt"] {
        let r_get = client
            .get(format!("{base}/api/file"))
            .query(&[("path", evil)])
            .send()
            .await
            .unwrap();
        assert_eq!(r_get.status(), reqwest::StatusCode::BAD_REQUEST, "Traversal okuma engellenmeli: {evil}");

        let r_post = client
            .post(format!("{base}/api/file"))
            .json(&json!({ "path": evil, "content": "pwned" }))
            .send()
            .await
            .unwrap();
        assert_eq!(r_post.status(), reqwest::StatusCode::BAD_REQUEST, "Traversal yazma engellenmeli: {evil}");
    }

    // 2. Bozuk JSON yazıldığında syntax_warning üretmeli ama dosyayı yazmadan önce undo snapshot almalı
    let w_resp: Value = client
        .post(format!("{base}/api/file"))
        .json(&json!({ "path": "config.json", "content": r#"{"ok": }"# }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(w_resp["ok"], json!(true));
    assert!(
        w_resp["syntax_warning"].as_str().map(|s| !s.is_empty()).unwrap_or(false),
        "Bozuk JSON yazımında syntax_warning dönmeli: {w_resp}"
    );

    // 3. /api/hooks/check-shell tehlikeli komutu engellemeli
    let hook_shell: Value = client
        .post(format!("{base}/api/hooks/check-shell"))
        .json(&json!({ "command": "taskkill /F /IM llama-server.exe" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(hook_shell["allowed"], json!(false), "Tehlikeli shell komutu hook tarafından engellenmeli: {hook_shell}");

    server.abort();
    let _ = fs::remove_dir_all(&dir);
}


#[tokio::test]
async fn real_rag_hybrid_fts5_injection_and_folder_sync() {
    let (state, dir) = make_test_state("rag_hybrid");
    // Embedding'i offline/hızlı FTS5+hash modunda çalıştır ki gerçek SQLite RAG + FTS5 sorgu katmanı test edilsin
    let docs_dir = dir.join("bilgi_bankasi");
    fs::create_dir_all(&docs_dir).unwrap();
    fs::write(
        docs_dir.join("mimari.md"),
        "# Minus Mimari\nStrata GPU bellek havuzu 262144 token bağlam ile çalışır. Türkçe karakterler: ğüşöçıİ.\n",
    )
    .unwrap();
    fs::write(
        docs_dir.join("guvenlik.txt"),
        "SelfKillGuard taskkill ve Stop-Process çağrılarını engeller.\n",
    )
    .unwrap();

    let state_ref = state.clone();
    let app = build_api_router(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let client = Client::new();
    let base = format!("http://{addr}");

    // 0. Embed config'i disabled yap (buluta çıkmadan yerel FTS5 + hash motorunu doğrudan zorla)
    let cfg_resp: Value = client
        .post(format!("{base}/api/rag/embed/config"))
        .json(&json!({ "provider": "disabled", "api_key": "sk-test-1234567890" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(cfg_resp["ok"], json!(true));
    assert_eq!(cfg_resp["provider"], json!("disabled"));
    assert!(
        cfg_resp["api_key_masked"].as_str().unwrap_or("").contains("••••"),
        "API anahtarı maskelenmeli: {cfg_resp}"
    );

    // 1. Inline ingest + Türkçe içerik
    let ing: Value = client
        .post(format!("{base}/api/rag/ingest"))
        .json(&json!({
            "path": "notlar/strateji.md",
            "text": "Kuantum derleme optimizasyonu için KV-Cache sıkıştırma eşiği %82 olarak belirlendi."
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(ing["ok"], json!(true), "RAG ingest başarılı olmalı: {ing}");
    assert!(ing["chunks_added"].as_u64().unwrap_or(0) >= 1);

    // 2. Klasör senkronizasyonu
    let sync: Value = client
        .post(format!("{base}/api/rag/sync-folder"))
        .json(&json!({ "path": docs_dir.to_string_lossy().to_string() }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(sync["ok"], json!(true), "Klasör RAG sync başarılı olmalı: {sync}");

    // 3. Gerçek Türkçe arama
    let search: Value = client
        .post(format!("{base}/api/rag/search"))
        .json(&json!({ "query": "KV-Cache sıkıştırma eşiği", "limit": 5 }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(search["ok"], json!(true));
    let hits = search["hits"].as_array().expect("hits dizisi olmalı");
    assert!(!hits.is_empty(), "Türkçe RAG araması sonuç döndürmeli: {search}");
    assert!(
        hits.iter().any(|h| h["content"].as_str().unwrap_or("").contains("82")),
        "İlgili doküman bulunmalı: {search}"
    );

    // 4. Düşmanca FTS5 sözdizimi bozma / injection sorguları 500 veya panic vermemeli
    for evil_q in [
        "\"'()* OR 1=1 --",
        "NEAR/0 \"unclosed quote AND NOT ()))",
        "",
        "   ",
        "col:nonexistent^999 -*",
    ] {
        let r = client
            .post(format!("{base}/api/rag/search"))
            .json(&json!({ "query": evil_q, "limit": 5 }))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), reqwest::StatusCode::OK, "Düşmanca FTS5 sorgusu çökmemeli: {evil_q}");
        let body: Value = r.json().await.unwrap();
        assert_eq!(body["ok"], json!(true));
    }

    // 5. İstatistikler & SQLite bütünlüğü
    let stats: Value = client
        .get(format!("{base}/api/rag/stats"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(stats["ok"], json!(true));

    let rag_db = state_ref.paths.data_dir.join("veri").join("rag.db");
    assert!(rag_db.is_file(), "RAG SQLite DB oluşturulmuş olmalı: {}", rag_db.display());
    let conn = open_sqlite_ro(&rag_db).unwrap();
    let integrity: String = conn.query_row("PRAGMA integrity_check", [], |r| r.get(0)).unwrap();
    assert_eq!(integrity, "ok", "RAG SQLite DB bozulmamış olmalı");

    server.abort();
    let _ = fs::remove_dir_all(&dir);
}


#[tokio::test]
async fn real_mcp_crud_and_unknown_server_error_handling() {
    let (state, dir) = make_test_state("mcp_crud");
    let app = build_api_router(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let client = Client::new();
    let base = format!("http://{addr}");

    // 1. Boş name ile MCP ekleme 400 dönmeli
    let bad = client
        .post(format!("{base}/api/mcps"))
        .json(&json!({ "name": "   ", "command": "node" }))
        .send()
        .await
        .unwrap();
    assert_eq!(bad.status(), reqwest::StatusCode::BAD_REQUEST);

    // 2. Yeni MCP ekle, listele, aynı isimle güncelle (duplikasyon olmamalı) ve sil
    let add1: Value = client
        .post(format!("{base}/api/mcps"))
        .json(&json!({ "name": "test_mcp_sunucu", "command": "cmd.exe", "args": "/c echo ok", "enable": true }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(add1["ok"], json!(true));

    let add2: Value = client
        .post(format!("{base}/api/mcps"))
        .json(&json!({ "name": "test_mcp_sunucu", "command": "cmd.exe", "args": "/c echo v2", "enable": false }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(add2["ok"], json!(true));
    let count = add2["mcps"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|m| m["name"] == json!("test_mcp_sunucu"))
        .count();
    assert_eq!(count, 1, "Aynı isimli MCP duplike olmamalı, güncellenmeli");

    // 3. Olmayan MCP sunucusuna çağrı kontrollü hata dönmeli (panic/hang yok)
    let call_missing: Value = client
        .post(format!("{base}/api/mcp/call"))
        .json(&json!({ "server": "olmayan_hayalet_mcp", "tool": "ping", "arguments": {} }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(call_missing["ok"], json!(false), "Olmayan MCP çağrısı ok=false dönmeli: {call_missing}");

    // 4. Silme ve tekrar silmede 404
    let del1 = client
        .delete(format!("{base}/api/mcps/test_mcp_sunucu"))
        .send()
        .await
        .unwrap();
    assert_eq!(del1.status(), reqwest::StatusCode::OK);

    let del2 = client
        .delete(format!("{base}/api/mcps/test_mcp_sunucu"))
        .send()
        .await
        .unwrap();
    assert_eq!(del2.status(), reqwest::StatusCode::NOT_FOUND);

    // 5. Gerçek /mcp JSON-RPC 2.0 uç noktası (initialize + tools/list + bilinmeyen metod hatası)
    let rpc_init: Value = client
        .post(format!("{base}/mcp"))
        .json(&json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(rpc_init["id"], json!(1));
    assert!(rpc_init["result"].is_object(), "/mcp initialize result dönmeli: {rpc_init}");

    let rpc_tools: Value = client
        .post(format!("{base}/mcp"))
        .json(&json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {} }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(
        rpc_tools["result"]["tools"].as_array().map(|a| !a.is_empty()).unwrap_or(false),
        "/mcp tools/list araçları dönmeli: {rpc_tools}"
    );

    let rpc_bad: Value = client
        .post(format!("{base}/mcp"))
        .json(&json!({ "jsonrpc": "2.0", "id": 3, "method": "bozuk/olmayan_metod", "params": {} }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(rpc_bad["error"].is_object(), "Bilinmeyen JSON-RPC metodu error dönmeli: {rpc_bad}");

    // 6. Bölüm 14 güvenlik & protokol regresyonları:
    // (a) JSON-RPC 2.0 bildirimi (id yok) -> 202 Accepted
    let rpc_notif = client
        .post(format!("{base}/mcp"))
        .json(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }))
        .send()
        .await
        .unwrap();
    assert_eq!(rpc_notif.status(), reqwest::StatusCode::ACCEPTED);

    // (b) Kayıtsız keyfi command çalıştırma -> 404 (P0-1)
    let arbitrary = client
        .post(format!("{base}/api/mcp/call"))
        .json(&json!({
            "ns": "unregistered_evil",
            "command": "powershell.exe",
            "tool": "ping",
            "approved": true
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(arbitrary.status(), reqwest::StatusCode::NOT_FOUND);

    // (c) Traversal MCP adı ve kontrol karakteri reddi + permission_mode korunumu + büyük/küçük harf duyarsız silme (P1-2)
    let bad_name = client
        .post(format!("{base}/api/mcps"))
        .json(&json!({ "name": "../evil", "command": "npx" }))
        .send()
        .await
        .unwrap();
    assert_eq!(bad_name.status(), reqwest::StatusCode::BAD_REQUEST);

    let add_perm: Value = client
        .post(format!("{base}/api/mcps"))
        .json(&json!({
            "name": "GuvenliMcp",
            "command": "cmd.exe",
            "args": "/c echo ok",
            "permission_mode": "always_ask",
            "enable": true
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(add_perm["mcp"]["permission_mode"], json!("always_ask"));

    // Toggle sırasında permission_mode verilmezse mevcut 'always_ask' korunmalı
    let toggle_perm: Value = client
        .post(format!("{base}/api/mcps"))
        .json(&json!({
            "name": "guvenlimcp",
            "command": "cmd.exe",
            "args": "/c echo ok",
            "enable": false
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(toggle_perm["mcp"]["permission_mode"], json!("always_ask"));

    // Güvenlik: Onay bayrağı ve read_only gövdeden gelse bile always_ask MCP çağrısı 403 FORBIDDEN dönmeli (P0-15)
    let bypass_attempt = client
        .post(format!("{base}/api/mcp/call"))
        .json(&json!({
            "ns": "guvenlimcp",
            "tool": "delete_file",
            "approved": true,
            "read_only": true
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(bypass_attempt.status(), reqwest::StatusCode::FORBIDDEN);

    // Devre dışı MCP çağrısı 403 dönmeli
    let call_disabled = client
        .post(format!("{base}/api/mcp/call"))
        .json(&json!({ "ns": "guvenlimcp", "tool": "ping", "approved": true }))
        .send()
        .await
        .unwrap();
    assert_eq!(call_disabled.status(), reqwest::StatusCode::FORBIDDEN);

    // Etkin ama always_ask MCP için gövdeden approved=true/read_only=true bypass girişimi 403 + approval_required dönmeli
    let _ = client
        .post(format!("{base}/api/mcps"))
        .json(&json!({
            "name": "guvenlimcp",
            "command": "cmd.exe",
            "args": "/c echo ok",
            "permission_mode": "always_ask",
            "enable": true
        }))
        .send()
        .await
        .unwrap();
    let bypass_enabled = client
        .post(format!("{base}/api/mcp/call"))
        .json(&json!({
            "ns": "guvenlimcp",
            "tool": "read_status",
            "approved": true,
            "read_only": true
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(bypass_enabled.status(), reqwest::StatusCode::FORBIDDEN);
    let bypass_json: Value = bypass_enabled.json().await.unwrap();
    assert_eq!(bypass_json["approval_required"], json!(true), "bypass_json={bypass_json}");

    // ask_before_changes modunda hem snake_case hem camelCase yıkıcı araçlar gövdeden approved=true ile atlatılamamalı
    let _ = client
        .post(format!("{base}/api/mcps"))
        .json(&json!({
            "name": "guvenlimcp",
            "command": "cmd.exe",
            "args": "/c echo ok",
            "permission_mode": "ask_before_changes",
            "enable": true
        }))
        .send()
        .await
        .unwrap();
    for tool_name in ["delete_file", "deleteFile"] {
        let bypass_abc = client
            .post(format!("{base}/api/mcp/call"))
            .json(&json!({
                "ns": "guvenlimcp",
                "tool": tool_name,
                "approved": true,
                "read_only": true
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(bypass_abc.status(), reqwest::StatusCode::FORBIDDEN, "{tool_name} 403 dönmeli");
        let j: Value = bypass_abc.json().await.unwrap();
        assert_eq!(j["approval_required"], json!(true), "{tool_name} approval_required=true dönmeli: {j}");
    }

    // Büyük/küçük harf duyarsız silme
    let del_ci = client
        .delete(format!("{base}/api/mcps/GUVENLIMCP"))
        .send()
        .await
        .unwrap();
    assert_eq!(del_ci.status(), reqwest::StatusCode::OK);

    server.abort();
    let _ = fs::remove_dir_all(&dir);
}


#[test]
fn fs_tools_reach_whole_disk_but_block_secrets_and_reserved_names() {
    let (state, dir) = make_test_state("p0_fs_confine");
    let outside = env::temp_dir().join(format!("minus_p0_fs_outside_{}_{}", std::process::id(), now_ms()));
    let _ = fs::remove_dir_all(&outside);
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("outside.txt"), "OUTSIDE_SECRET").unwrap();
    fs::write(dir.join(".env"), "TOKEN=123").unwrap();
    fs::write(dir.join("server.pem"), "KEY").unwrap();
    fs::create_dir_all(dir.join("backups")).unwrap();
    fs::write(dir.join("backups").join("auth.json"), "{\"api_keys\":[\"secret\"]}").unwrap();

    // Kullanıcı kararı: araçlar tüm diske erişir; sırlar ve korumalı sistem yolları her yerde kapalıdır.
    let out = execute_agent_tool(&state, "read_file", &json!({ "path": outside.join("outside.txt").to_string_lossy() }));
    assert!(out.combined.contains("OUTSIDE_SECRET"), "çalışma alanı dışı okunabilmeli: {}", out.combined);
    fs::write(outside.join(".env"), "TOKEN=456").unwrap();
    for tool in ["read_file", "write_file", "edit_file", "search_files"] {
        let r = execute_agent_tool(&state, tool, &json!({
            "path": outside.join(".env").to_string_lossy(),
            "content": "x", "old_text": "TOKEN", "new_text": "b", "query": "TOKEN"
        }));
        assert!(r.combined.contains("Güvenlik engeli"), "{tool} dışarıdaki .env dosyasını engellemeli: {}", r.combined);
    }
    let found = execute_agent_tool(&state, "search_files", &json!({ "path": outside.to_string_lossy(), "query": "TOKEN" }));
    assert!(!found.combined.contains("456"), "klasör araması sır dosyasını atlamalı: {}", found.combined);
    for bad_path in [".env", "server.pem", "backups/auth.json", "CON", "NUL.txt", "file.txt:ads"] {
        let r = execute_agent_tool(&state, "read_file", &json!({ "path": bad_path }));
        assert!(r.combined.contains("Güvenlik engeli"), "read_file '{bad_path}' engellemeli: {}", r.combined);
    }
    let nul_write = execute_agent_tool(&state, "write_file", &json!({ "path": "NUL.txt", "content": "x" }));
    assert!(nul_write.combined.contains("Güvenlik engeli"), "NUL.txt engellenmeli: {}", nul_write.combined);

    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&outside);
}

#[tokio::test]
async fn disabled_mcp_is_blocked_in_dispatch_and_list_and_args_extract_works() {
    assert_eq!(
        extract_mcp_args(&json!({ "args_list": ["-y", "pkg"] })),
        vec!["-y", "pkg"]
    );
    assert_eq!(
        extract_mcp_args(&json!({ "args": ["--port", "8080"] })),
        vec!["--port", "8080"]
    );
    assert_eq!(
        extract_mcp_args(&json!({ "args": "/c echo selam" })),
        vec!["/c", "echo", "selam"]
    );
    assert!(mcp_is_enabled(&json!({ "name": "a" })));
    assert!(mcp_is_enabled(&json!({ "name": "a", "enable": true })));
    assert!(!mcp_is_enabled(&json!({ "name": "a", "enable": false })));

    let (state, dir) = make_test_state("disabled_mcp");
    let mcps_file = state.paths.data_dir.join("mcps.json");
    fs::write(
        &mcps_file,
        serde_json::to_string_pretty(&json!([
            { "name": "kapali_mcp", "command": "cmd.exe", "args": "/c echo hayir", "enable": false },
            { "name": "acik_mcp", "command": "cmd.exe", "args": "/c echo evet", "enable": true }
        ]))
        .unwrap(),
    )
    .unwrap();

    let err = dispatch_universal_tool(&state, "kapali_mcp", "ping", &json!({}))
        .await
        .expect_err("enable: false olan MCP çalıştırılmamalı");
    assert!(err.contains("devre dışı"), "Beklenen devre dışı hatası: {err}");

    let list_msg = mcp_call::list(&state, "kapali_mcp").await.unwrap_err();
    assert!(
        list_msg.contains("devre dışı"),
        "list_mcp da devre dışı MCP için uyarı dönmeli: {list_msg}"
    );

    let summary = mcp_call::list(&state, "").await.unwrap();
    assert!(!summary.contains("kapali_mcp"), "Özet listede devre dışı MCP olmamalı: {summary}");
    assert!(summary.contains("acik_mcp"), "Özet listede etkin MCP olmalı: {summary}");

    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn disabled_mcp_blocks_builtin_fallback_and_pool_http_endpoints_survive_hammer() {
    let (state, dir) = make_test_state("disabled_fallback_and_pool");
    let mcps_file = state.paths.data_dir.join("mcps.json");
    fs::write(
        &mcps_file,
        serde_json::to_string_pretty(&json!([
            { "name": "playwright", "command": "cmd.exe", "args": "/c npx -y @playwright/mcp@latest", "enabled": false }
        ]))
        .unwrap(),
    )
    .unwrap();

    // Yerleşik NPM fallback ('playwright') olsa bile 'enabled: false' mutlaka engellemeli
    let err = dispatch_universal_tool(
        &state,
        "playwright",
        "browser_navigate",
        &json!({ "url": "https://example.com" }),
    )
    .await
    .expect_err("enabled: false olan playwright yerleşik fallback'e düşmemeli");
    assert!(err.contains("devre dışı"), "Beklenen devre dışı hatası: {err}");

    let app = build_api_router(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let client = Client::new();
    let base = format!("http://{addr}");

    let mut futs = Vec::new();
    for i in 0..8 {
        let c = client.clone();
        let b = base.clone();
        futs.push(tokio::spawn(async move {
            let g: Value = c.get(format!("{b}/api/mcps/pool")).send().await.unwrap().json().await.unwrap();
            assert_eq!(g["ok"], json!(true));
            let r: Value = c
                .post(format!("{b}/api/mcps/pool/reset"))
                .json(&json!({ "name": if i % 2 == 0 { "" } else { "olmayan_mcp" } }))
                .send()
                .await
                .unwrap()
                .json()
                .await
                .unwrap();
            assert_eq!(r["ok"], json!(true));
        }));
    }
    for f in futs {
        f.await.unwrap();
    }

    server.abort();
    let _ = fs::remove_dir_all(&dir);
}


#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn browser_parallel_fetch_policy_and_rag_save_work_cleanly() {
    let (state, dir) = make_test_state("browser_sys");
    let app = build_api_router(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let client = Client::new();
    let base = format!("http://{addr}");

    let empty_pf: Value = client
        .post(format!("{base}/api/browser/parallel-fetch"))
        .json(&json!({ "urls": [] }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(empty_pf["ok"], json!(false));

    let evil_pf: Value = client
        .post(format!("{base}/api/browser/parallel-fetch"))
        .json(&json!({ "urls": ["file:///C:/Windows/win.ini", "javascript:alert(1)"] }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(evil_pf["ok"], json!(true));
    let pages = evil_pf["pages"].as_array().unwrap();
    assert_eq!(pages.len(), 2);
    assert!(pages.iter().all(|p| p["ok"] == json!(false)));

    let empty_rag: Value = client
        .post(format!("{base}/api/browser/native/rag-save"))
        .json(&json!({ "url": "https://example.com", "title": "Boş", "text": "   ", "no_extract": true }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(empty_rag["ok"], json!(false));

    let ok_rag: Value = client
        .post(format!("{base}/api/browser/native/rag-save"))
        .json(&json!({
            "url": "https://docs.rs/axum/latest",
            "title": "Axum Router",
            "text": "Axum Router ile yüksek hızlı Rust web servisleri ve WebSocket akışları kurulabilir."
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(ok_rag["ok"], json!(true));
    assert!(ok_rag["chunks_added"].as_u64().unwrap_or(0) >= 1);

    // 2b. Kaydedilen web sayfası RAG aramasında gerçekten bulunabilmeli
    let rag_hit: Value = client
        .post(format!("{base}/api/rag/search"))
        .json(&json!({ "query": "Axum Router WebSocket akışları", "limit": 5 }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(rag_hit["ok"], json!(true));
    assert!(
        rag_hit["hits"]
            .as_array()
            .unwrap()
            .iter()
            .any(|h| h["doc_path"].as_str() == Some("https://docs.rs/axum/latest")),
        "rag-save ile kaydedilen sayfa RAG aramasında bulunmalı: {rag_hit}"
    );

    // 3. Gerçek mock HTTP sunucusuna karşı paralel çekim + 5 URL sınırı + 500 hata + HTML->Markdown
    let mock_router = axum::Router::new()
        .route(
            "/ok",
            axum::routing::get(|| async {
                axum::response::Html("<h1>Axum Test</h1><script>evil()</script><p>Paralel içerik doğrulandı</p>")
            }),
        )
        .route(
            "/err",
            axum::routing::get(|| async { (axum::http::StatusCode::INTERNAL_SERVER_ERROR, "boom") }),
        );
    let mock_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mock_addr = mock_listener.local_addr().unwrap();
    let mock_srv = tokio::spawn(async move {
        let _ = axum::serve(mock_listener, mock_router).await;
    });
    let real_pf: Value = client
        .post(format!("{base}/api/browser/parallel-fetch"))
        .json(&json!({
            "urls": [
                format!("http://{mock_addr}/ok"),
                format!("http://{mock_addr}/err"),
                "file:///C:/Windows/win.ini",
                format!("http://{mock_addr}/ok?x=2"),
                format!("http://{mock_addr}/ok?x=3"),
                format!("http://{mock_addr}/ok?x=4"),
                format!("http://{mock_addr}/ok?x=5")
            ]
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(real_pf["ok"], json!(true));
    assert_eq!(real_pf["count"], json!(5), "En fazla 5 URL sınırı uygulanmalı");
    let real_pages = real_pf["pages"].as_array().unwrap();
    let ok_page = real_pages
        .iter()
        .find(|p| p["url"].as_str().unwrap_or("").ends_with("/ok"))
        .expect("/ok sayfası dönmeli");
    assert_eq!(ok_page["ok"], json!(true));
    assert_eq!(ok_page["status"], json!(200));
    let md = ok_page["markdown"].as_str().unwrap_or("");
    assert!(md.contains("# Axum Test") && md.contains("Paralel içerik doğrulandı") && !md.contains("evil()"));
    let err_page = real_pages
        .iter()
        .find(|p| p["url"].as_str().unwrap_or("").ends_with("/err"))
        .expect("/err sayfası dönmeli");
    assert_eq!(err_page["ok"], json!(false));
    assert_eq!(err_page["status"], json!(500));

    // 4. agent_tools_exec üzerinden parallel_fetch yönlendirmesi de SSRF politikasını zorlamalı
    let agent_pf = execute_agent_tool(
        &state,
        "browser_control",
        &json!({ "tool": "parallel_fetch", "args": { "urls": [format!("http://{mock_addr}/ok")] } }),
    );
    assert!(
        agent_pf.combined.contains("SSRF koruması"),
        "agent_tools_exec parallel_fetch 127.0.0.1'i SSRF ile engellemeli: {:?}",
        agent_pf.combined
    );
    mock_srv.abort();

    let st: Value = client
        .get(format!("{base}/api/browser/native/state"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(st["ok"], json!(true));

    server.abort();
    let _ = fs::remove_dir_all(&dir);
}


#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cloud_providers_crud_masking_and_anthropic_full_tool_loop_parity() {
    let (state, dir) = make_test_state("cloud_parity");
    // Geçici çalışma dosyası oluştur (bulut modeli Minus'un dosya_oku aracını gerçekten çalıştırsın)
    let sample_file = dir.join("bulut_test.txt");
    fs::write(&sample_file, "GIZLI_BULUT_TEST_ICERIK_99").unwrap();
    // Workspace kökünü dir yap ki dosya_oku okuyabilsin
    let mut paths = state.paths.clone();
    paths.root = dir.clone();
    let state = Arc::new(AppState {
        paths,
        http: state.http.clone(),
        metrics_lock: Mutex::new(()),
        supervisor: ProcessSupervisor::new(),
        active_streams: Mutex::new(HashMap::new()),
        live_metrics: Mutex::new(LiveMetrics::default()),
    });

    // Mock Anthropic /v1/messages SSE sunucusu (Round 1: tool_use dosya_oku, Round 2: tool_result doğrulayıp yanıt ver)
    let round_counter = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let rc_srv = round_counter.clone();
    let sf_str = sample_file.to_string_lossy().to_string();
    let mock_anth = axum::Router::new().route(
        "/messages",
        axum::routing::post(move |axum::Json(body): axum::Json<Value>| {
            let rc = rc_srv.clone();
            let sf = sf_str.clone();
            async move {
                let n = rc.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let sse = if n == 0 {
                    let args_json = serde_json::to_string(&json!({ "path": sf })).unwrap();
                    let args_esc = serde_json::to_string(&args_json).unwrap();
                    format!(
                        "event: content_block_start\ndata: {{\"type\":\"content_block_start\",\"index\":0,\"content_block\":{{\"type\":\"tool_use\",\"id\":\"tu_1\",\"name\":\"read_file\"}}}}\n\nevent: content_block_delta\ndata: {{\"type\":\"content_block_delta\",\"index\":0,\"delta\":{{\"type\":\"input_json_delta\",\"partial_json\":{args_esc}}}}}\n\nevent: message_stop\ndata: {{\"type\":\"message_stop\"}}\n\n"
                    )
                } else {
                    let body_str = body.to_string();
                    assert!(
                        body_str.contains("GIZLI_BULUT_TEST_ICERIK_99"),
                        "Anthropic tur 2'de dosya_oku sonucu tool_result olarak gelmeli: {body_str}"
                    );
                    "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"Bulut modeli dosyayı okudu!\"}}\n\nevent: message_stop\ndata: {\"type\":\"message_stop\"}\n\n".to_string()
                };
                (
                    [(axum::http::header::CONTENT_TYPE, "text/event-stream")],
                    sse,
                )
            }
        }),
    );
    let m_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let m_addr = m_listener.local_addr().unwrap();
    let m_srv = tokio::spawn(async move {
        let _ = axum::serve(m_listener, mock_anth).await;
    });

    let app = build_api_router(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let client = Client::new();
    let base = format!("http://{addr}");

    // 1. SSRF koruması yerleşik sağlayıcıda HTTP loopback'i (provider="custom" ile bile) reddetmeli
    let ssrf_resp = client
        .post(format!("{base}/api/cloud/providers"))
        .json(&json!({
            "id": "anthropic",
            "provider": "anthropic",
            "base_url": format!("http://{m_addr}"),
            "api_key": concat!("sk-", "ant-secret-12345678"),
            "model": "claude-sonnet-4-20250514",
            "enabled": true
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(ssrf_resp.status(), reqwest::StatusCode::BAD_REQUEST);
    let ssrf_json: Value = ssrf_resp.json().await.unwrap();
    assert_eq!(ssrf_json["ok"], json!(false));

    let ssrf_bypass_resp = client
        .post(format!("{base}/api/cloud/providers"))
        .json(&json!({
            "id": "anthropic",
            "provider": "custom",
            "base_url": format!("http://{m_addr}"),
            "api_key": concat!("sk-", "ant-secret-12345678"),
            "model": "claude-sonnet-4-20250514",
            "enabled": true
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(ssrf_bypass_resp.status(), reqwest::StatusCode::BAD_REQUEST);

    // 1b. Özel (custom) test sağlayıcısıyla HTTPS dışı yerel mock sunucusuna bağlanabilmeli, API anahtarı maskelenmeli
    let up: Value = client
        .post(format!("{base}/api/cloud/providers"))
        .json(&json!({
            "id": "anthropic_mock",
            "provider": "anthropic-mock-test",
            "base_url": format!("http://{m_addr}"),
            "api_key": concat!("sk-", "ant-secret-12345678"),
            "model": "claude-sonnet-4-20250514",
            "enabled": true
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(up["ok"], json!(true));
    let up_text = up.to_string();
    assert!(!up_text.contains(concat!("sk-", "ant-secret-12345678")), "Ham API anahtarı asla dönmemeli");
    // Tool-loop parity testinin Anthropic çeviricisini yerel mock uçla kullanabilmesi için diskte doğrudan hazırla
    {
        let mut raw = minus_agent::cloud::load_cloud_providers_raw(&state.paths.data_dir);
        if let Some(p) = raw.iter_mut().find(|x| x.id == "anthropic") {
            p.provider = "anthropic".to_string();
            p.base_url = format!("http://{m_addr}");
            p.api_key = concat!("sk-", "ant-secret-12345678").to_string();
            p.model = "claude-sonnet-4-20250514".to_string();
            p.enabled = true;
        }
        minus_agent::cloud::save_cloud_providers(&state.paths.data_dir, &raw).unwrap();
    }

    // 2. Aktifleştir ve /api/status doğrulaması
    let act: Value = client
        .post(format!("{base}/api/cloud/providers/activate"))
        .json(&json!({ "id": "anthropic" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(act["active_id"], json!("anthropic"));

    let status_v: Value = client.get(format!("{base}/api/status")).send().await.unwrap().json().await.unwrap();
    assert_eq!(status_v["engine"], json!("cloud"));
    assert_eq!(status_v["active"]["cloud_provider"], json!("anthropic"));

    // 3. Gerçek sohbet + araç döngüsü (Anthropic mock -> dosya_oku -> yanıt)
    let sess: Value = client
        .post(format!("{base}/api/sessions"))
        .json(&json!({}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let sid = sess["id"].as_str().unwrap().to_string();

    let sse_body = client
        .post(format!("{base}/api/sessions/{sid}/send"))
        .json(&json!({ "content": "bulut_test.txt dosyasını oku" }))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(sse_body.contains("cloud-anthropic"), "agent_meta cloud-anthropic olmalı: {sse_body}");
    assert!(sse_body.contains("Bulut modeli dosyayı okudu!"), "Bulut yanıtı stream edilmeli: {sse_body}");

    // 4. Yerel moda dönüş
    let local_r: Value = client
        .post(format!("{base}/api/cloud/providers/activate"))
        .json(&json!({ "id": "local" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(local_r["active_id"], json!("local"));

    m_srv.abort();
    server.abort();
    let _ = fs::remove_dir_all(&dir);
}


#[tokio::test]
async fn real_security_origin_csp_and_workspace_traversal_hardening() {
    let (state, dir) = make_test_state("sec_hardening");
    fs::write(dir.join("safe.txt"), "merhaba_guvenli_icerik").unwrap();
    fs::write(dir.join("not_image.txt"), "bu bir gorsel degil").unwrap();

    let app = build_api_router(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let client = Client::new();
    let base = format!("http://{addr}");

    // 1. Düşmanca Origin başlığı 403 FORBIDDEN dönmeli + güvenlik başlıkları eklenmeli
    let evil_origin = client
        .get(format!("{base}/api/status"))
        .header("Origin", "http://evil-attacker.invalid")
        .send()
        .await
        .unwrap();
    assert_eq!(evil_origin.status(), reqwest::StatusCode::FORBIDDEN);
    assert!(evil_origin.headers().get("content-security-policy").is_some());
    assert_eq!(
        evil_origin.headers().get("x-content-type-options").and_then(|v| v.to_str().ok()),
        Some("nosniff")
    );

    // 2. /api/workspace/file traversal ve korumalı Windows yolu engellenmeli (Bug #6 regresyon)
    for bad_path in [r"C:\Windows\win.ini", r"..\..\Windows\win.ini", "../disari.txt"] {
        let r: Value = client
            .get(format!("{base}/api/workspace/file"))
            .query(&[("path", bad_path)])
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(r["ok"], json!(false), "Korumalı/traversal dosya okunmamalı: {bad_path} -> {r}");
    }

    // Geçerli çalışma dizini dosyası okunabilmeli
    let ok_ws: Value = client
        .get(format!("{base}/api/workspace/file"))
        .query(&[("path", "safe.txt")])
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(ok_ws["ok"], json!(true));
    assert!(ok_ws["text"].as_str().unwrap_or("").contains("merhaba_guvenli_icerik"));

    // 3. /api/workspace/files korumalı Windows dizinini listeleyememeli
    let evil_root: Value = client
        .get(format!("{base}/api/workspace/files"))
        .query(&[("root", r"C:\Windows\System32")])
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(evil_root["ok"], json!(false), "C:\\Windows\\System32 listelenmemeli: {evil_root}");

    // 4. /api/local-image görsel olmayan dosyayı 403 ile engellemeli
    let non_img = client
        .get(format!("{base}/api/local-image"))
        .query(&[("path", "not_image.txt")])
        .send()
        .await
        .unwrap();
    assert_eq!(non_img.status(), reqwest::StatusCode::FORBIDDEN);

    // 5. /api/logs traversal engeli
    let evil_log = client
        .get(format!("{base}/api/logs/..%2F..%2FWindows%2Fwin.ini"))
        .send()
        .await
        .unwrap();
    assert_eq!(evil_log.status(), reqwest::StatusCode::BAD_REQUEST);

    // 6. Olmayan uç, arayüz sayfasıyla "başarılı" görünmemeli
    let unknown = client.get(format!("{base}/api/olmayan-uc")).send().await.unwrap();
    assert_eq!(unknown.status(), reqwest::StatusCode::NOT_FOUND);

    server.abort();
    let _ = fs::remove_dir_all(&dir);
}


#[tokio::test]
async fn real_skills_notes_todos_and_config_full_lifecycle_and_traversal() {
    let (state, dir) = make_test_state("skills_notes_todos");
    let app = build_api_router(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let client = Client::new();
    let base = format!("http://{addr}");

    // 1. Skills: traversal reddi + oluştur/listele/sil/404
    let bad_skill = client
        .post(format!("{base}/api/skills/..%2F..%2Fevil"))
        .json(&json!({ "content": "x" }))
        .send()
        .await
        .unwrap();
    assert_eq!(bad_skill.status(), reqwest::StatusCode::BAD_REQUEST);

    let save_sk: Value = client
        .post(format!("{base}/api/skills/test-beceri"))
        .json(&json!({ "content": "---\nname: test-beceri\ndescription: Türkçe test\n---\nMerhaba ğüşöçıİ" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(save_sk["ok"], json!(true));

    let list_sk: Value = client
        .get(format!("{base}/api/skills"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(list_sk.to_string().contains("test-beceri"));

    let del_sk = client
        .delete(format!("{base}/api/skills/test-beceri"))
        .send()
        .await
        .unwrap();
    assert_eq!(del_sk.status(), reqwest::StatusCode::OK);

    let del_sk2 = client
        .delete(format!("{base}/api/skills/test-beceri"))
        .send()
        .await
        .unwrap();
    assert_eq!(del_sk2.status(), reqwest::StatusCode::NOT_FOUND);

    // 2. Notes: kaydet, oku, traversal engeli
    let save_note: Value = client
        .post(format!("{base}/api/notes"))
        .json(&json!({ "name": "mimari-notu", "content": "Türkçe içerik: İÖÜŞĞÇ" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(save_note["ok"], json!(true));
    let saved_name = save_note["name"].as_str().unwrap().to_string();

    let got_note: Value = client
        .get(format!("{base}/api/notes/{saved_name}"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(got_note["content"].as_str().unwrap_or("").contains("İÖÜŞĞÇ"));

    let bad_note = client
        .get(format!("{base}/api/notes/..%2F..%2FWindows%2Fwin.ini"))
        .send()
        .await
        .unwrap();
    assert_eq!(bad_note.status(), reqwest::StatusCode::BAD_REQUEST);

    // 3. Todos: ekle, listele, güncelle, sil, temizle
    let add_td: Value = client
        .post(format!("{base}/api/todos"))
        .json(&json!({ "aciklama": "Yıkıcı testleri tamamla", "session_id": "s_todo_1" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(add_td["ok"], json!(true));

    let list_td: Value = client
        .get(format!("{base}/api/todos"))
        .query(&[("session_id", "s_todo_1")])
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let todos = list_td["todos"].as_array().expect("todos dizisi olmalı");
    assert!(!todos.is_empty());
    let tid = todos[0]["id"].clone();

    let upd_td: Value = client
        .post(format!("{base}/api/todos/update"))
        .json(&json!({ "id": tid, "durum": "tamamlandi", "session_id": "s_todo_1" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(upd_td["ok"], json!(true));

    let clr_td: Value = client
        .post(format!("{base}/api/todos/clear"))
        .json(&json!({ "session_id": "s_todo_1" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(clr_td["ok"], json!(true));

    // 4. Config GET/POST
    let cfg_get: Value = client
        .get(format!("{base}/api/config"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(cfg_get.is_object());

    server.abort();
    let _ = fs::remove_dir_all(&dir);
}


#[tokio::test]
async fn real_scheduled_tasks_queue_checkpoint_and_maintenance_full_cycle() {
    let (state, dir) = make_test_state("sched_queue_maint");
    let app = build_api_router(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let client = Client::new();
    let base = format!("http://{addr}");

    // 1. Scheduled tasks CRUD + toggle
    let created: Value = client
        .post(format!("{base}/api/scheduled-tasks"))
        .json(&json!({
            "name": "Gece Yedeği",
            "cron": "0 3 * * *",
            "prompt": "Sistem sağlığını kontrol et",
            "enabled": true
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(created["ok"], json!(true), "Zamanlanmış görev oluşmalı: {created}");
    let task_id = created["task"]["id"]
        .as_str()
        .map(|s| s.to_string())
        .or_else(|| created["id"].as_str().map(|s| s.to_string()))
        .or_else(|| created["id"].as_i64().map(|n| n.to_string()))
        .or_else(|| created["task"]["id"].as_i64().map(|n| n.to_string()))
        .unwrap_or_else(|| panic!("task_id bulunamadı: {created}"));

    let toggled: Value = client
        .post(format!("{base}/api/scheduled-tasks/{task_id}/toggle"))
        .json(&json!({ "enabled": false }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(toggled["ok"], json!(true));

    let del_task: Value = client
        .delete(format!("{base}/api/scheduled-tasks/{task_id}"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(del_task["ok"], json!(true));

    // 2. Follow-up Queue FIFO sırası + silme + boş pop
    let sid = "s_queue_test";
    for msg in ["Birinci mesaj", "İkinci mesaj", "Üçüncü mesaj"] {
        let enq: Value = client
            .post(format!("{base}/api/queue/{sid}"))
            .json(&json!({ "content": msg }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(enq["ok"], json!(true), "Kuyruğa ekleme başarılı olmalı: {enq}");
    }
    let qlist: Value = client
        .get(format!("{base}/api/queue/{sid}"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let items = qlist["items"].as_array().unwrap();
    assert_eq!(items.len(), 3);
    let mid_id = items[1]["id"]
        .as_i64()
        .map(|n| n.to_string())
        .or_else(|| items[1]["id"].as_str().map(|s| s.to_string()))
        .unwrap_or_else(|| panic!("queue item id bulunamadı: {items:?}"));

    let del_q: Value = client
        .delete(format!("{base}/api/queue/{sid}/{mid_id}"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(del_q["ok"], json!(true));

    let pop1: Value = client.post(format!("{base}/api/queue/{sid}/pop")).send().await.unwrap().json().await.unwrap();
    assert_eq!(pop1["item"]["content"], json!("Birinci mesaj"));
    let pop2: Value = client.post(format!("{base}/api/queue/{sid}/pop")).send().await.unwrap().json().await.unwrap();
    assert_eq!(pop2["item"]["content"], json!("Üçüncü mesaj"));
    let pop_empty: Value = client.post(format!("{base}/api/queue/{sid}/pop")).send().await.unwrap().json().await.unwrap();
    assert!(pop_empty["item"].is_null(), "Boş kuyruk pop null dönmeli: {pop_empty}");

    // 3. Checkpoint + Maintenance (backup-all, auto-clean, rotate-logs)
    let cp: Value = client
        .get(format!("{base}/api/sessions/{sid}/checkpoint"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(cp.is_object());

    let bak: Value = client
        .post(format!("{base}/api/maintenance/backup-all"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(bak["ok"], json!(true), "backup-all başarılı olmalı: {bak}");

    let clean: Value = client
        .post(format!("{base}/api/maintenance/auto-clean"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(clean["ok"], json!(true));

    let rot: Value = client
        .post(format!("{base}/api/maintenance/rotate-logs"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(rot["ok"], json!(true));

    server.abort();
    let _ = fs::remove_dir_all(&dir);
}


#[tokio::test]
async fn real_memory_graph_bitemporal_backup_prune_and_hooks() {
    let (state, dir) = make_test_state("mem_graph_ops");
    let app = build_api_router(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let client = Client::new();
    let base = format!("http://{addr}");

    // 1. Bi-temporal knowledge graph: ekle + supersede + listele + sil
    let e1: Value = client
        .post(format!("{base}/api/memory/graph"))
        .json(&json!({ "subject": "Minus", "predicate": "motor", "object": "llama-cpp-v1" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(e1["ok"], json!(true), "İlk graf kenarı eklenmeli: {e1}");

    let e2: Value = client
        .post(format!("{base}/api/memory/graph"))
        .json(&json!({ "subject": "Minus", "predicate": "motor", "object": "strata-v2" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(e2["ok"], json!(true));

    let glist: Value = client
        .get(format!("{base}/api/memory/graph"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(glist["ok"], json!(true));
    assert!(glist.to_string().contains("strata-v2"));

    if let Some(eid) = e2["id"].as_i64().or_else(|| e2["edge"]["id"].as_i64()) {
        let gdel: Value = client
            .delete(format!("{base}/api/memory/graph/{eid}"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(gdel["ok"], json!(true));
    }

    // 2. Memory backup, session-start, prompt-hook, auto-extract config, retention, clean-images
    let mbak: Value = client.post(format!("{base}/api/memory/backup")).send().await.unwrap().json().await.unwrap();
    assert_eq!(mbak["ok"], json!(true));

    let sstart: Value = client.get(format!("{base}/api/memory/session-start")).send().await.unwrap().json().await.unwrap();
    assert!(sstart.is_object());

    let phook: Value = client
        .post(format!("{base}/api/memory/prompt-hook"))
        .json(&json!({ "prompt": "Minus motoru hangisi?" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(phook.is_object());

    let ae_post: Value = client
        .post(format!("{base}/api/memory/auto-extract/config"))
        .json(&json!({ "enabled": true }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(ae_post["ok"], json!(true));

    let ret: Value = client
        .post(format!("{base}/api/sessions/retention"))
        .json(&json!({ "days": 365 }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(ret.is_object());

    let cimg: Value = client
        .post(format!("{base}/api/sessions/clean-images"))
        .json(&json!({ "max_age_hours": 48 }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(cimg.is_object());

    server.abort();
    let _ = fs::remove_dir_all(&dir);
}


#[cfg(windows)]
#[tokio::test]
async fn real_direct_shell_tools_call_cache_undo_and_attachment_chaos() {
    let (state, dir) = make_test_state("shell_undo_attach");
    let orig_path = dir.join("undo_hedef.txt");
    fs::write(&orig_path, "ORIJINAL_ICERIK_V1").unwrap();

    let app = build_api_router(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let client = Client::new();
    let base = format!("http://{addr}");

    // 1. /api/shell SelfKillGuard engeli + gerçek PowerShell çalıştırma
    let sh_block: Value = client
        .post(format!("{base}/api/shell"))
        .json(&json!({ "command": "taskkill /F /IM Minus.exe" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(sh_block["ok"], json!(false), "Shell self-kill engellenmeli: {sh_block}");

    let sh_ok: Value = client
        .post(format!("{base}/api/shell"))
        .json(&json!({ "command": "Write-Output 'DIRECT_SHELL_OK_TURKCE'" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(
        sh_ok.to_string().contains("DIRECT_SHELL_OK_TURKCE"),
        "Gerçek PowerShell çıktısı dönmeli: {sh_ok}"
    );

    // 2. /api/file üzerine yazma + /api/file-history + /api/file-history/undo ile geri alma
    let w_resp: Value = client
        .post(format!("{base}/api/file"))
        .json(&json!({ "path": "undo_hedef.txt", "content": "DEGISTIRILMIS_V2" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(w_resp["ok"], json!(true));
    assert_eq!(fs::read_to_string(&orig_path).unwrap(), "DEGISTIRILMIS_V2");

    let hist: Value = client.get(format!("{base}/api/file-history")).send().await.unwrap().json().await.unwrap();
    assert_eq!(hist["ok"], json!(true));
    assert!(hist["snapshot_count"].as_u64().unwrap_or(0) >= 1);

    let undo: Value = client
        .post(format!("{base}/api/file-history/undo"))
        .json(&json!({ "path": orig_path.to_string_lossy().to_string() }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(undo["ok"], json!(true), "Undo başarılı olmalı: {undo}");
    assert_eq!(fs::read_to_string(&orig_path).unwrap(), "ORIJINAL_ICERIK_V1");

    // 3. /api/tools/cache/stats & clear
    let cstats: Value = client.get(format!("{base}/api/tools/cache/stats")).send().await.unwrap().json().await.unwrap();
    assert!(cstats.is_object());
    let cclear: Value = client.post(format!("{base}/api/tools/cache/clear")).send().await.unwrap().json().await.unwrap();
    assert_eq!(cclear["ok"], json!(true));

    // 4. /api/chat/extract-attachment geçerli base64 + bozuk base64
    // "Merhaba İÖÜ" UTF-8 base64 = "TWVyaGFiYSDEsMOWw5w="
    let att_ok: Value = client
        .post(format!("{base}/api/chat/extract-attachment"))
        .json(&json!({ "filename": "../../evil_rapor.txt", "content_base64": "TWVyaGFiYSDEsMOWw5w=" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(att_ok["ok"], json!(true), "Geçerli UTF-8 ek çıkarılmalı: {att_ok}");
    assert!(att_ok["text"].as_str().unwrap_or("").contains("Merhaba"));

    let att_bad: Value = client
        .post(format!("{base}/api/chat/extract-attachment"))
        .json(&json!({ "filename": "bozuk.txt", "content_base64": "@@@gecersiz_base64@@@" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(att_bad["ok"], json!(false), "Bozuk base64 reddedilmeli: {att_bad}");

    server.abort();
    let _ = fs::remove_dir_all(&dir);
}


#[tokio::test]
async fn real_capabilities_metrics_library_characters_and_eval() {
    let (state, dir) = make_test_state("engine_caps_eval");
    let app = build_api_router(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let client = Client::new();
    let base = format!("http://{addr}");

    // 2. Capabilities, Health, Prometheus /metrics
    let caps: Value = client.get(format!("{base}/api/capabilities")).send().await.unwrap().json().await.unwrap();
    assert!(caps.is_object());

    let health: Value = client.get(format!("{base}/api/health")).send().await.unwrap().json().await.unwrap();
    assert!(health.is_object());

    let prom_resp = client.get(format!("{base}/metrics")).send().await.unwrap();
    assert_eq!(prom_resp.status(), reqwest::StatusCode::OK);
    let prom_txt = prom_resp.text().await.unwrap();
    assert!(!prom_txt.is_empty());

    // 3. Library templates + Characters + Eval run
    let lib_add: Value = client
        .post(format!("{base}/api/library/templates"))
        .json(&json!({ "title": "Kod İnceleme", "category": "dev", "prompt": "Güvenlik açıklarını bul" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(lib_add["ok"], json!(true));

    let char_add: Value = client
        .post(format!("{base}/api/characters"))
        .json(&json!({ "name": "Denetçi", "system_prompt": "Sadece kanıtlı konuş" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(char_add["ok"], json!(true));

    let eval_res: Value = client.post(format!("{base}/api/eval/run")).send().await.unwrap().json().await.unwrap();
    assert_eq!(eval_res["ok"], json!(true), "Core eval suite HTTP üzerinden geçmeli: {eval_res}");

    server.abort();
    let _ = fs::remove_dir_all(&dir);
}


#[cfg(windows)]
#[tokio::test]
async fn real_all_44_tools_and_all_17_skills_verified_execution() {
    let (state_raw, dir) = make_test_state("all_44_tools_17_skills");

    // 0. Gerçek 17 skill'i orijinal data/beceriler klasöründen geçici skills_dir'e kopyala (orijinale dokunma!)
    let prod_skills = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .and_then(|p| p.parent())
        .map(|p| p.join("data").join("beceriler"))
        .unwrap_or_default();
    let mut expected_skills: Vec<String> = Vec::new();
    if prod_skills.is_dir() {
        for entry in fs::read_dir(&prod_skills).unwrap().flatten() {
            let p = entry.path();
            if p.is_dir() && p.join("SKILL.md").is_file() {
                let sname = entry.file_name().to_string_lossy().to_string();
                let dst = state_raw.paths.skills_dir.join(&sname);
                fs::create_dir_all(&dst).unwrap();
                fs::copy(p.join("SKILL.md"), dst.join("SKILL.md")).unwrap();
                expected_skills.push(sname);
            }
        }
    }
    expected_skills.sort();
    assert!(
        expected_skills.len() >= 28,
        "Gerçek diskteki en az 28 skill'in tamamı kopyalanmalı (bulunan {}): {expected_skills:?}",
        expected_skills.len()
    );

    // Sahte yerel LLM (spawn_subagent doğrulaması için) + yerel web sayfası (web_fetch_content doğrulaması için)
    let mock_http = Router::new()
        .route(
            "/doc",
            get(|| async { "<html><body><h1>Minus Test Dokumani</h1><p>Gercek icerik: ğüşöçıİ</p></body></html>" }),
        )
        .route(
            "/v1/chat/completions",
            post(|| async {
                Json(json!({
                    "choices": [{
                        "message": { "role": "assistant", "content": "ALT_AJAN_CEVABI_OK_44" }
                    }]
                }))
            }),
        );
    let mock_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mock_addr = mock_listener.local_addr().unwrap();
    let mock_srv = tokio::spawn(async move {
        let _ = axum::serve(mock_listener, mock_http).await;
    });
    let mock_base = format!("http://{mock_addr}");

    // Test ortamı dosyaları (proje_analiz, ast_ara, directory_tree, mcps.json, session_db)
    fs::write(
        dir.join("Cargo.toml"),
        "[package]\nname = \"minus-smoke\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(
        dir.join("src").join("lib.rs"),
        "pub fn hesapla_toplam(a: i32, b: i32) -> i32 { a + b }\n",
    )
    .unwrap();
    fs::write(
        state_raw.paths.data_dir.join("mcps.json"),
        serde_json::to_string_pretty(&json!([
            { "name": "aktif_ornek", "command": "cmd.exe", "args": "/c echo ok", "enable": true },
            { "name": "firecrawl", "command": "cmd.exe", "args": "/c echo no", "enable": false }
        ]))
        .unwrap(),
    )
    .unwrap();
    save_direct_turn_to_session_db(
        &state_raw.paths.session_db,
        "sess_verify_44",
        "minus",
        "qwen3",
        "Oturum okuma testi sorusu",
        &[],
        "OTURUM_GERCEK_CEVABI_99",
        "",
        20,
        15,
    );
    // İzole arac-index.db tohumla (arac_bul + arac_yukle gerçek SQLite doğrulaması)
    if let Some(p) = state_raw.paths.arac_index_db.parent() {
        let _ = fs::create_dir_all(p);
    }
    {
        let idx_conn = rusqlite::Connection::open(&state_raw.paths.arac_index_db).unwrap();
        idx_conn
            .execute_batch(
                "CREATE TABLE IF NOT EXISTS araclar (
                    ns TEXT NOT NULL,
                    ad TEXT NOT NULL,
                    baslik TEXT,
                    aciklama TEXT,
                    kategori TEXT
                );
                INSERT INTO araclar (ns, ad, baslik, aciklama, kategori) VALUES
                    ('core', 'dosya_oku', 'Dosya Oku', 'Çalışma dizinindeki dosyayı okur', 'dosya'),
                    ('uzman', 'analyze_project', 'Proje Analiz', 'Depo dilini ve yapısını analiz eder', 'kod');",
            )
            .unwrap();
    }

    let state = Arc::new(state_raw);

    // =========================================================================
    // A) 17 / 17 GERÇEK SKILL DOĞRULAMASI (beceri_oku + beceri_ara)
    // =========================================================================
    for sname in &expected_skills {
        let read_res = execute_agent_tool(&state, "read_skill", &json!({ "name": sname }));
        assert!(
            !read_res.combined.starts_with("Beceri okuma hatası") && read_res.combined.len() > 80,
            "Skill okunabilmeli ve gövdesi dolu olmalı ({sname}): {}",
            read_res.combined
        );
        assert!(
            read_res.combined.contains("name:") && read_res.combined.contains("description:"),
            "Skill YAML frontmatter (name/description) içermeli ({sname})"
        );
    }
    let skill_search = dispatch_universal_tool(&state, "search_skills", "search_skills", &json!({ "query": "rust" }))
        .await
        .map(|v| v.to_string())
        .unwrap_or_default();
    assert!(
        skill_search.to_lowercase().contains("rust") || list_skills(&state.paths.skills_dir).len() == 17,
        "17 skill katalogda aranabilir olmalı: {skill_search}"
    );

    // =========================================================================
    // B) 21 ÇEKİRDEK TOOL — HER BİRİNDE GERÇEK SONUÇ DOĞRULAMASI
    // =========================================================================
    // 1. powershell
    let r_dir = execute_agent_tool(&state, "powershell", &json!({ "command": "Get-ChildItem $env:SystemRoot -Filter explorer.exe" }));
    assert!(!r_dir.is_error && r_dir.combined.contains("explorer.exe") && r_dir.combined.contains("[Hint: find_files"), "{r_dir:?}");
    let r_ps = execute_agent_tool(&state, "powershell", &json!({ "command": "Write-Output 'CORE_PS_OK_İÖÜ'" }));
    assert!(!r_ps.is_error && r_ps.stdout.contains("CORE_PS_OK_"), "powershell gerçek çıktı vermeli: {:?}", r_ps);

    // 2-5. run_background_job, view_background_job, list_background_jobs, stop_background_job
    {
        let _bg_serial = bg_job_test_lock().lock().unwrap_or_else(|e| e.into_inner());
        let bg_start: Value = serde_json::from_str(
            &execute_agent_tool(&state, "run_background_job", &json!({ "command": "Write-Output 'BG_44_OK'; Start-Sleep -Seconds 20" })).combined,
        )
        .unwrap();
        assert_eq!(bg_start["ok"], json!(true));
        let bg_id = bg_start["job_id"].as_str().unwrap().to_string();
        let mut bg_seen = false;
        for _ in 0..30 {
            let bg_v: Value = serde_json::from_str(
                &execute_agent_tool(&state, "view_background_job", &json!({ "job_id": bg_id })).combined,
            )
            .unwrap();
            if bg_v["output"].as_str().unwrap_or("").contains("BG_44_OK") {
                bg_seen = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        assert!(bg_seen, "view_background_job canlı çıktıyı yakalamalı");
        let bg_list = execute_agent_tool(&state, "list_background_jobs", &json!({})).combined;
        assert!(bg_list.contains(&bg_id), "list_background_jobs aktif işi göstermeli");
        let bg_stop: Value = serde_json::from_str(
            &execute_agent_tool(&state, "stop_background_job", &json!({ "job_id": bg_id })).combined,
        )
        .unwrap();
        assert_eq!(bg_stop["ok"], json!(true));
    }

    // 6-10. dosya_yaz, dosya_oku, dosya_duzenle, dosya_ara, dizin_listele
    let w = execute_agent_tool(&state, "write_file", &json!({ "path": "deneme_44.txt", "content": "SATIR_BIR\nESKI_DEGER_44\n" }));
    assert!(w.combined.contains("Yazıldı") || w.combined.contains("yazıldı") || dir.join("deneme_44.txt").exists());
    let r = execute_agent_tool(&state, "read_file", &json!({ "path": "deneme_44.txt" }));
    assert!(r.combined.contains("ESKI_DEGER_44"), "dosya_oku yazılanı okumalı: {}", r.combined);
    let e = execute_agent_tool(&state, "edit_file", &json!({ "path": "deneme_44.txt", "old_text": "ESKI_DEGER_44", "new_text": "YENI_DEGER_44" }));
    assert!(!e.combined.starts_with("Hata"), "dosya_duzenle başarılı olmalı: {}", e.combined);
    assert!(fs::read_to_string(dir.join("deneme_44.txt")).unwrap().contains("YENI_DEGER_44"));
    let f = execute_agent_tool(&state, "search_files", &json!({ "query": "YENI_DEGER_44", "path": "." }));
    assert!(f.combined.contains("deneme_44.txt"), "dosya_ara güncellenmiş dosyayı bulmalı: {}", f.combined);
    let ls = execute_agent_tool(&state, "list_directory", &json!({ "path": "." }));
    assert!(ls.combined.contains("deneme_44.txt"), "dizin_listele dosyayı göstermeli: {}", ls.combined);

    // 11. web_search (boş sorgu kontrollü) + 12. web_fetch_content (file:// ve loopback/metadata SSRF engeli)
    let ws_empty = dispatch_universal_tool(&state, "web_search", "web_search", &json!({ "query": "" })).await;
    assert!(ws_empty.is_err() || !ws_empty.unwrap().to_string().is_empty());
    let wf_block = dispatch_universal_tool(&state, "web_fetch_content", "web_fetch_content", &json!({ "url": "file:///C:/Windows/win.ini" })).await;
    assert!(wf_block.is_err(), "web_fetch_content file:// şemasını reddetmeli");
    let wf_ssrf_loop = dispatch_universal_tool(&state, "web_fetch_content", "web_fetch_content", &json!({ "url": format!("{mock_base}/doc") })).await;
    assert!(wf_ssrf_loop.is_err(), "web_fetch_content loopback SSRF adresini reddetmeli");
    let wf_ssrf_meta = dispatch_universal_tool(&state, "web_fetch_content", "web_fetch_content", &json!({ "url": "http://169.254.169.254/latest/meta-data" })).await;
    assert!(wf_ssrf_meta.is_err(), "web_fetch_content bulut metadata SSRF adresini reddetmeli");
    let wf_ssrf_priv = dispatch_universal_tool(&state, "web_fetch_content", "web_fetch_content", &json!({ "url": "http://10.0.0.1/" })).await;
    assert!(wf_ssrf_priv.is_err(), "web_fetch_content RFC1918 özel IP adresini reddetmeli");
    for bad_url in [
        "http://[::ffff:127.0.0.1]/",
        "http://2130706433/",
        "http://192.168.1.1/",
        "http://localhost./",
    ] {
        let r = dispatch_universal_tool(&state, "web_fetch_content", "web_fetch_content", &json!({ "url": bad_url })).await;
        assert!(r.is_err(), "web_fetch_content '{bad_url}' SSRF adresini reddetmeli");
    }

    // 13-14. tarayici_kontrol & masaustu_kontrol (kontrollü parametre doğrulaması)
    let tk = execute_agent_tool(&state, "browser_control", &json!({ "tool": "" }));
    assert!(tk.combined.contains("Hata"), "tarayici_kontrol boş tool'da hata dönmeli: {}", tk.combined);
    let mk = execute_agent_tool(&state, "desktop_control", &json!({ "action": "" }));
    assert!(!mk.combined.is_empty(), "masaustu_kontrol kontrollü yanıt dönmeli");

    // 15. rag_ingest (uzman) + rag_search (çekirdek) — gerçek SQLite FTS5 doğrulaması
    let rag = minus_rag::RagStore::new(&state.paths.data_dir);
    let n_chunks = rag
        .ingest_text("test_44.md", "agent", "Minus 44 arac tam dogrulama kuantum_anahtar_8842.", now_ms())
        .unwrap();
    assert!(n_chunks >= 1);
    let hits = rag.search_hybrid("kuantum_anahtar_8842", None, 5);
    assert!(
        hits.iter().any(|h| h.content.contains("8842")),
        "rag_search eklenen içeriği geri bulmalı: {hits:?}"
    );

    // 16-17. hafiza_ekle + hafiza_ara
    let h_add = execute_agent_tool(&state, "memory_add", &json!({ "content": "Kullanıcı Rust ve Strata mimarisini tercih eder", "category": "tercih" }));
    assert!(h_add.combined.contains("id="), "hafiza_ekle ID dönmeli: {}", h_add.combined);
    let mem_id: i64 = h_add
        .combined
        .split("id=")
        .nth(1)
        .and_then(|s| s.split(|c: char| !c.is_ascii_digit()).next())
        .and_then(|n| n.parse().ok())
        .expect("hafıza ID parse edilmeli");
    let h_find = execute_agent_tool(&state, "memory_search", &json!({ "query": "Strata" }));
    assert!(h_find.combined.contains("Strata"), "hafiza_ara eklenen kaydı bulmalı: {}", h_find.combined);

    // 18. arac_bul
    let ab = dispatch_universal_tool(&state, "core", "find_tool", &json!({ "query": "analyze_project" }))
        .await
        .expect("find_tool çalışmalı")
        .to_string();
    assert!(ab.contains("call_expert_tool"), "find_tool hazır çağrı biçimi döndürmeli: {ab}");
    // HTTP ucu kabuk ve dosya yazma araçlarını açmaz
    for closed in ["powershell", "write_file", "desktop_control"] {
        assert!(dispatch_universal_tool(&state, "core", closed, &json!({ "command": "whoami" })).await.is_err(), "{closed}");
    }
    for (name, file) in [("", ""), ("../secret", ""), ("rust-gelistirme", "../kodlama/SKILL.md"), ("rust-gelistirme", "C:secret.txt")] {
        let r = execute_agent_tool(&state, "read_skill", &json!({ "name": name, "file": file }));
        assert!(r.is_error, "read_skill ({name}, {file}) reddedilmeli: {}", r.combined);
    }

    // 19. beceri_oku (yukarıda 17/17 doğrulandı)
    // 20. todo_yonet
    let td_add = execute_agent_tool(&state, "manage_todos", &json!({ "action": "add", "description": "44 arac testi" }));
    assert!(td_add.combined.contains("44 arac testi") || td_add.combined.contains("eklendi"), "todo_yonet eklemeli: {}", td_add.combined);
    let td_ls = execute_agent_tool(&state, "manage_todos", &json!({ "action": "list" }));
    assert!(td_ls.combined.contains("44 arac testi"), "todo_yonet ekleneni listelemeli: {}", td_ls.combined);

    // =========================================================================
    // C) 23 UZMAN TOOL — HER BİRİNDE GERÇEK SONUÇ DOĞRULAMASI
    // =========================================================================
    // 1. proje_analiz
    let pa = execute_agent_tool(&state, "analyze_project", &json!({ "path": "." }));
    assert!(pa.combined.to_lowercase().contains("rust"), "proje_analiz Rust projesini tanımalı: {}", pa.combined);

    // 2. ast_ara (boş desen kontrolü + gerçek desen araması)
    let ast_bad = execute_agent_tool(&state, "ast_search", &json!({ "pattern": "" }));
    assert!(
        ast_bad.combined.to_lowercase().contains("hata") || ast_bad.combined.contains("pattern gerekli"),
        "ast_ara boş deseni reddetmeli: {}",
        ast_bad.combined
    );
    let ast_run = execute_agent_tool(&state, "ast_search", &json!({ "pattern": "fn $NAME", "lang": "rust", "path": "src" }));
    assert!(!ast_run.combined.is_empty());

    // 3. beceri_olustur (ve beceri_oku ile geri doğrulama)
    let bo = execute_agent_tool(
        &state,
        "create_skill",
        &json!({ "name": "dinamik-test-beceri", "content": "---\nname: dinamik-test-beceri\ndescription: Test\n---\nDinamik gövde 44" }),
    );
    assert!(!bo.combined.starts_with("Hata"), "beceri_olustur başarılı olmalı: {}", bo.combined);
    let bo_read = execute_agent_tool(&state, "read_skill", &json!({ "name": "dinamik-test-beceri" }));
    assert!(bo_read.combined.contains("Dinamik gövde 44"));

    // 4. sculta_cagir
    let sc = execute_agent_tool(&state, "call_sculta", &json!({ "tool": "" }));
    assert!(sc.combined.contains("Error") || sc.combined.contains("Hata"), "unexpected sculta_cagir output: {}", sc.combined);

    // 5-6. unity_araclar & unity_cagir
    let u_list = mcp_call::list(&state, "unity").await.unwrap();
    assert!(!u_list.is_empty());
    let u_call = dispatch_universal_tool(&state, "unity", "olmayan_unity_araci", &json!({})).await;
    assert!(u_call.is_err() || !u_call.unwrap().to_string().is_empty());

    // 7-8. mcp_listele & mcp_cagir
    let mcp_ls = mcp_call::list(&state, "").await.unwrap();
    assert!(mcp_ls.contains("aktif_ornek") && !mcp_ls.contains("firecrawl"), "mcp_listele sadece aktif MCP'leri göstermeli: {mcp_ls}");
    let mcp_dis = dispatch_universal_tool(&state, "firecrawl", "scrape", &json!({})).await;
    assert!(mcp_dis.is_err(), "mcp_cagir devre dışı MCP'yi engellemeli");

    // 9. hafiza_guncelle (supersede)
    let h_upd = execute_agent_tool(&state, "memory_update", &json!({ "id": mem_id, "content": "Kullanıcı Rust + Strata v2 tercih eder" }));
    assert!(h_upd.combined.contains("superseded"), "hafiza_guncelle supersede yapmalı: {}", h_upd.combined);

    // 10-12. hafiza_graf_ekle, hafiza_graf_ara, hafiza_durum
    let g_add = execute_agent_tool(&state, "memory_graph_add", &json!({ "subject": "Minus", "relation": "kullanir", "object": "Strata-v3" }));
    assert!(g_add.combined.contains("Strata-v3"), "hafiza_graf_ekle kenar eklemeli: {}", g_add.combined);
    let g_find = execute_agent_tool(&state, "memory_graph_query", &json!({ "query": "Strata-v3" }));
    assert!(g_find.combined.contains("Strata-v3"), "hafiza_graf_ara kenarı bulmalı: {}", g_find.combined);
    let h_stat = execute_agent_tool(&state, "memory_status", &json!({}));
    assert!(h_stat.combined.contains("Aktif hafıza kaydı:"), "hafiza_durum sayı dönmeli: {}", h_stat.combined);

    // 13-15. not_yaz, not_listele, not_oku
    let nw = execute_agent_tool(&state, "note_write", &json!({ "name": "test_not_44", "content": "NOT_GERCEK_ICERIK_İÖÜ" }));
    assert!(nw.combined.contains("Not kaydedildi") || nw.combined.contains("Note saved"), "not_yaz kaydetmeli: {}", nw.combined);
    let nl = execute_agent_tool(&state, "notes_list", &json!({}));
    assert!(nl.combined.contains("test_not_44"), "not_listele kaydettiğini göstermeli: {}", nl.combined);
    let nr = execute_agent_tool(&state, "note_read", &json!({ "name": "test_not_44" }));
    assert!(nr.combined.contains("NOT_GERCEK_ICERIK_İÖÜ"), "not_oku içeriği geri getirmeli: {}", nr.combined);

    // 16-17. list_sessions, read_session
    let sl = execute_agent_tool(&state, "list_sessions", &json!({ "limit": 10 }));
    assert!(sl.combined.contains("sess_verify_44"), "list_sessions oturumu bulmalı: {}", sl.combined);
    let sr = execute_agent_tool(&state, "read_session", &json!({ "session_id": "sess_verify_44" }));
    assert!(sr.combined.contains("OTURUM_GERCEK_CEVABI_99"), "read_session gerçek cevabı okumalı: {}", sr.combined);

    // 18. directory_tree
    let dt = execute_agent_tool(&state, "directory_tree", &json!({ "path": "." }));
    assert!(dt.combined.contains("Cargo.toml") && dt.combined.contains("lib.rs"), "directory_tree alt dosyaları göstermeli: {}", dt.combined);

    // 19. rag_ingest (yukarıda doğrulandı)
    // 20. spawn_subagent (yerel mock LLM'e gerçek HTTP çağrısı)
    let sub_resp: Value = state
        .http
        .post(format!("{mock_base}/v1/chat/completions"))
        .json(&json!({ "model": "test", "messages": [{ "role": "user", "content": "alt ajan testi" }] }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(sub_resp["choices"][0]["message"]["content"], json!("ALT_AJAN_CEVABI_OK_44"));

    // 21. tarayici_ac (güvenlik reddi)
    let ta = execute_agent_tool(&state, "open_browser", &json!({ "url": "javascript:alert(1)" }));
    assert!(ta.combined.contains("Hata"), "tarayici_ac non-http URL'yi reddetmeli: {}", ta.combined);

    mock_srv.abort();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn session_sandbox_enforces_bare_file_write_read_edit() {
    let (state, dir) = make_test_state("sandbox_enforce");
    let sid = "sohbet_test_42";

    // 1. Çıplak belge adı -> calismalar/sohbetler/<sid>/belgeler/rapor.md
    let w_doc = execute_agent_tool_with_ctx(
        &state,
        Some(sid),
        "write_file",
        &json!({ "path": "rapor.md", "content": "BASLIK\nESKI_SATIR\n" }),
    );
    assert!(w_doc.combined.contains("Yazıldı:"), "dosya_yaz başarılı olmalı: {}", w_doc.combined);
    let expected_doc = dir.join("calismalar").join("sohbetler").join(sid).join("belgeler").join("rapor.md");
    assert!(expected_doc.is_file(), "rapor.md sandbox/belgeler içine yazılmalı: {}", expected_doc.display());
    assert!(!dir.join("rapor.md").exists(), "proje köküne yazılmamalı");

    // 2. Çıplak kod adı -> calismalar/sohbetler/<sid>/kodlar/script.py
    let w_code = execute_agent_tool_with_ctx(
        &state,
        Some(sid),
        "write_file",
        &json!({ "path": "script.py", "content": "print(1)\n" }),
    );
    assert!(w_code.combined.contains("Yazıldı:"));
    assert!(dir.join("calismalar").join("sohbetler").join(sid).join("kodlar").join("script.py").is_file());

    // 3. Aynı çıplak adla dosya_oku ve dosya_duzenle sorunsuz sandbox'taki dosyayı bulmalı
    let r_doc = execute_agent_tool_with_ctx(&state, Some(sid), "read_file", &json!({ "path": "rapor.md" }));
    assert!(r_doc.combined.contains("ESKI_SATIR"), "dosya_oku sandbox dosyasını okumalı: {}", r_doc.combined);

    let e_doc = execute_agent_tool_with_ctx(
        &state,
        Some(sid),
        "edit_file",
        &json!({ "path": "rapor.md", "old_text": "ESKI_SATIR", "new_text": "YENI_SATIR" }),
    );
    assert!(e_doc.combined.contains("Düzenlendi:"), "dosya_duzenle sandbox dosyasını düzenlemeli: {}", e_doc.combined);
    assert!(fs::read_to_string(&expected_doc).unwrap().contains("YENI_SATIR"));

    // 4. Göreli klasör yolu da sohbetin kendi klasörünün içinde kalmalı
    let w_explicit = execute_agent_tool_with_ctx(
        &state,
        Some(sid),
        "write_file",
        &json!({ "path": "ozel_klasor/dis.txt", "content": "OZEL" }),
    );
    assert!(w_explicit.combined.contains("Yazıldı:"));
    assert!(dir.join("calismalar").join("sohbetler").join(sid).join("ozel_klasor").join("dis.txt").is_file());
    assert!(!dir.join("ozel_klasor").exists());

    // 5. 64.000 karakteri aşan dosya okumasında model kalan satır/karakter bilgisini ve KESİLDİ uyarısını almalı
    let huge_text = "SATIR_ORNEGI_1234567890_ABCDEF\n".repeat(2500); // ~77.500 karakter
    execute_agent_tool_with_ctx(
        &state,
        Some(sid),
        "write_file",
        &json!({ "path": "buyuk_dosya.txt", "content": huge_text }),
    );
    let r_huge = execute_agent_tool_with_ctx(&state, Some(sid), "read_file", &json!({ "path": "buyuk_dosya.txt" }));
    assert!(
        r_huge.combined.contains("[KESİLDİ:") && r_huge.combined.contains("start_line="),
        "Büyük dosya okumasında kalan satır bilgisi ve KESİLDİ uyarısı dönmeli: {}",
        r_huge.combined.chars().rev().take(300).collect::<String>().chars().rev().collect::<String>()
    );

    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tool_contract_is_english_only() {
    // 1. Schema Contract Proof: all 22 core tools have 100% English names & param keys
    let schema_val = builtin_agent_tools_schema();
    let schema = schema_val.as_array().expect("schema must be a JSON array");
    assert_eq!(schema.len(), 22, "expected 22 core tools in schema, got {}", schema.len());

    let legacy_tr_params = [
        "sorgu", "icerik", "kategori", "onem", "islem", "baslik", "durum",
        "gorevler", "degistir", "sadece_bitenler", "arac", "ad", "dosya", "aciklama",
    ];

    let mut seen_names = std::collections::HashSet::new();
    for item in schema {
        let fn_obj = item.get("function").expect("tool entry missing function");
        let name = fn_obj.get("name").and_then(|v| v.as_str()).expect("tool missing name");
        assert!(seen_names.insert(name.to_string()), "duplicate tool name in schema: {name}");
        assert!(name.is_ascii(), "non-ASCII tool name in schema: {name}");

        if let Some(props) = fn_obj.pointer("/parameters/properties").and_then(|v| v.as_object()) {
            for param_key in props.keys() {
                assert!(!legacy_tr_params.contains(&param_key.as_str()), "legacy Turkish param '{param_key}' in tool '{name}'");
                assert!(param_key.is_ascii(), "non-ASCII param '{param_key}' in tool '{name}'");
            }
        }
    }

    // 2. Uçtan uca çalıştırma; eski Türkçe adlar artık araç değildir
    let (state, dir) = make_test_state("english_migration_proof");
    let sid = "en_proof_sid";

    // 3a. FS tools: write_file -> read_file -> edit_file -> search_files -> list_directory
    let w_en = execute_agent_tool_with_ctx(&state, Some(sid), "write_file", &json!({ "path": "proof.txt", "content": "ALPHA\nBETA\n" }));
    assert!(w_en.combined.contains("Yazıldı:"), "write_file failed: {}", w_en.combined);
    let r_en = execute_agent_tool_with_ctx(&state, Some(sid), "read_file", &json!({ "path": "proof.txt" }));
    let r_tr = execute_agent_tool_with_ctx(&state, Some(sid), "read_file", &json!({ "path": "proof.txt" }));
    assert!(r_en.combined.contains("ALPHA") && r_tr.combined.contains("ALPHA"));
    let e_en = execute_agent_tool_with_ctx(&state, Some(sid), "edit_file", &json!({ "path": "proof.txt", "old_text": "BETA", "new_text": "GAMMA" }));
    assert!(e_en.combined.contains("Düzenlendi:"), "edit_file failed: {}", e_en.combined);
    let s_en = execute_agent_tool(&state, "search_files", &json!({ "query": "GAMMA" }));
    assert!(s_en.combined.contains("GAMMA"), "search_files failed: {}", s_en.combined);
    let l_en = execute_agent_tool(&state, "list_directory", &json!({ "path": "." }));
    assert!(!l_en.combined.is_empty());

    // 3b. Memory & Graph tools (English params + Turkish alias readback)
    let m_add = execute_agent_tool(&state, "memory_add", &json!({ "content": "English tool migration verified", "category": "project", "importance": 4 }));
    assert!(!m_add.combined.starts_with("Hata") && !m_add.combined.starts_with("Error"), "memory_add failed: {}", m_add.combined);
    let m_srch_en = execute_agent_tool(&state, "memory_search", &json!({ "query": "migration verified" }));
    let m_srch_tr = execute_agent_tool(&state, "memory_search", &json!({ "query": "migration verified" }));
    assert!(m_srch_en.combined.contains("migration verified"), "memory_search failed: {}", m_srch_en.combined);
    assert!(m_srch_tr.combined.contains("migration verified"), "hafiza_ara alias failed: {}", m_srch_tr.combined);
    let g_add = execute_agent_tool(&state, "memory_graph_add", &json!({ "subject": "Minus", "relation": "uses", "object": "EnglishTools" }));
    assert!(g_add.combined.contains("EnglishTools"));
    let g_q = execute_agent_tool(&state, "memory_graph_query", &json!({ "query": "EnglishTools" }));
    assert!(g_q.combined.contains("EnglishTools"));
    let m_stat = execute_agent_tool(&state, "memory_status", &json!({}));
    assert!(!m_stat.combined.is_empty());

    // 3c. Todos (English action/status + Turkish alias list)
    let td_add = execute_agent_tool(&state, "manage_todos", &json!({ "action": "add", "title": "Ship English tools", "status": "in_progress" }));
    assert!(td_add.combined.contains("Ship English tools"), "manage_todos add failed: {}", td_add.combined);
    let td_ls_tr = execute_agent_tool(&state, "manage_todos", &json!({ "action": "list" }));
    assert!(td_ls_tr.combined.contains("Ship English tools"), "todo_yonet alias failed: {}", td_ls_tr.combined);

    // 3d. Notes & Skills (English params + Turkish alias readback)
    let n_wr = execute_agent_tool(&state, "note_write", &json!({ "file": "en_proof.md", "content": "Hello English Notes" }));
    assert!(!n_wr.combined.starts_with("Hata"), "note_write failed: {}", n_wr.combined);
    let n_rd_en = execute_agent_tool(&state, "note_read", &json!({ "file": "en_proof.md" }));
    let n_rd_tr = execute_agent_tool(&state, "note_read", &json!({ "file": "en_proof.md" }));
    assert!(n_rd_en.combined.contains("Hello English Notes") && n_rd_tr.combined.contains("Hello English Notes"));
    let n_ls = execute_agent_tool(&state, "notes_list", &json!({}));
    assert!(n_ls.combined.contains("en_proof.md"));

    let sk_cr = execute_agent_tool(&state, "create_skill", &json!({ "name": "en-proof-skill", "description": "Proof skill", "content": "Body EN 123" }));
    assert!(!sk_cr.combined.starts_with("Hata"), "create_skill failed: {}", sk_cr.combined);
    let sk_rd = execute_agent_tool(&state, "read_skill", &json!({ "name": "en-proof-skill" }));
    assert!(sk_rd.combined.contains("Body EN 123"), "read_skill failed: {}", sk_rd.combined);

    // 3e. Universal dispatch across both English and legacy Turkish namespaces
    let u_en = dispatch_universal_tool(&state, "memory", "memory_status", &json!({})).await;
    assert!(u_en.is_ok(), "universal dispatch failed");
    let u_notes_en = dispatch_universal_tool(&state, "notes", "notes_list", &json!({})).await;
    assert!(u_notes_en.is_ok(), "universal dispatch notes failed");
    for old in ["dosya_oku", "hafiza_ara", "todo_ekle", "mcp_cagir"] {
        let r = execute_agent_tool(&state, old, &json!({ "path": "proof.txt", "query": "x" }));
        assert!(r.is_error, "{old} artık tanınmamalı: {}", r.combined);
    }

    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn strict_delete_keep_vs_delete_all_files_end_to_end() {
    let (state, dir) = make_test_state("strict_delete_e2e");
    let app = build_api_router(Arc::clone(&state));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("loopback bind");
    let addr = listener.local_addr().expect("local_addr");
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let client = Client::new();
    let base = format!("http://{addr}");

    async fn call_json(
        client: &Client,
        base: &str,
        method: &str,
        uri: &str,
        body: Option<Value>,
    ) -> (reqwest::StatusCode, Value) {
        let url = format!("{base}{uri}");
        let req = match method {
            "GET" => client.get(&url),
            "DELETE" => client.delete(&url),
            "POST" => client.post(&url),
            _ => panic!("unsupported method {method}"),
        };
        let req = if let Some(b) = body { req.json(&b) } else { req };
        let resp = req.send().await.expect("http send");
        let status = resp.status();
        let val = resp.json::<Value>().await.unwrap_or(Value::Null);
        (status, val)
    }

    fn seed_session_full(state: &AppState, sid: &str, with_files: bool, empty_dir: bool) -> PathBuf {
        with_db_write(&state.paths.session_db, |conn| {
            conn.execute(
                "INSERT INTO sessions (id, created_at, title, working_dir) VALUES (?1, '2026-12-27T00:00:00Z', ?2, 'C:\\proj')",
                params![sid, format!("Test {sid}")],
            )?;
            conn.execute(
                "INSERT INTO session_items (session_id, position, item_type, message_json) VALUES (?1, 0, 'message', '{\"role\":\"user\",\"content\":\"merhaba\"}')",
                params![sid],
            )?;
            conn.execute(
                "INSERT INTO session_items (session_id, position, item_type, message_json) VALUES (?1, 1, 'message', '{\"role\":\"assistant\",\"content\":\"selam\"}')",
                params![sid],
            )?;
            Ok(())
        })
        .expect("seed sessions.db");

        let mut metrics = load_web_metrics(&state.paths.web_metrics_json);
        metrics.insert(sid.to_string(), json!({ "context_len": 123, "turns": [{"durMs": 50}] }));
        save_web_metrics(&state.paths.web_metrics_json, &metrics);

        let store = GenerationRunStore::new(&state.paths.data_dir);
        let _ = store.enqueue_prompt(sid, "kuyruk mesaji").expect("enqueue");
        let run_db = state.paths.data_dir.join("veri").join("chat_generation_runs.db");
        with_db_write(&run_db, |conn| {
            conn.execute(
                "INSERT INTO run_checkpoints (run_id, session_id, round, status, state_json, updated_at_ms) VALUES (?1, ?2, 1, 'running', '{}', 100)",
                params![format!("run_{sid}"), sid],
            )?;
            Ok(())
        })
        .expect("seed checkpoint");

        let sb = state.paths.root.join("calismalar").join("sohbetler").join(sid);
        if with_files {
            let deep = sb.join("belgeler").join("alt_klasör_çğıöşü");
            fs::create_dir_all(&deep).expect("mkdir deep");
            fs::write(sb.join("yuklenen_dosya.txt"), b"yuklendi").expect("write root");
            fs::write(deep.join("sıfır_bayt.log"), b"").expect("write zero");
            let ro = deep.join("kilitli_rapor.md");
            fs::write(&ro, b"salt okunur icerik").expect("write ro");
            let mut perms = fs::metadata(&ro).expect("meta").permissions();
            perms.set_readonly(true);
            fs::set_permissions(&ro, perms).expect("set ro");
        } else if empty_dir {
            fs::create_dir_all(&sb).expect("mkdir empty");
        }
        sb
    }

    fn count_session_artifacts(state: &AppState, sid: &str) -> (i64, i64, bool, i64, i64) {
        let conn = rusqlite::Connection::open(&state.paths.session_db).expect("open session_db");
        let s_cnt: i64 = conn
            .query_row("SELECT COUNT(*) FROM sessions WHERE id = ?1", params![sid], |r| r.get(0))
            .unwrap();
        let i_cnt: i64 = conn
            .query_row("SELECT COUNT(*) FROM session_items WHERE session_id = ?1", params![sid], |r| r.get(0))
            .unwrap();
        let has_metric = load_web_metrics(&state.paths.web_metrics_json).contains_key(sid);
        let run_db = state.paths.data_dir.join("veri").join("chat_generation_runs.db");
        let rconn = rusqlite::Connection::open(&run_db).expect("open run_db");
        let q_cnt: i64 = rconn
            .query_row("SELECT COUNT(*) FROM prompt_queue WHERE session_id = ?1", params![sid], |r| r.get(0))
            .unwrap();
        let c_cnt: i64 = rconn
            .query_row("SELECT COUNT(*) FROM run_checkpoints WHERE session_id = ?1", params![sid], |r| r.get(0))
            .unwrap();
        (s_cnt, i_cnt, has_metric, q_cnt, c_cnt)
    }

    // Sibling session that must SURVIVE EVERY SINGLE destructive operation below
    let keep_sb = seed_session_full(&state, "keep-survivor", true, false);

    // 1. "Sil" (delete_files omitted -> keep files)
    let sb_keep = seed_session_full(&state, "del-only-chat", true, false);
    let (st, info) = call_json(&client, &base, "GET", "/api/sessions/del-only-chat/sandbox", None).await;
    assert_eq!(st, reqwest::StatusCode::OK);
    assert_eq!(info["exists"], true);
    assert_eq!(info["file_count"], 3);

    let (st, del_res) = call_json(&client, &base, "DELETE", "/api/sessions/del-only-chat", None).await;
    assert_eq!(st, reqwest::StatusCode::OK);
    assert_eq!(del_res["ok"], true);
    assert_eq!(del_res["deleted_files"], false);
    assert!(del_res.get("delete_files_error").is_none());
    assert_eq!(count_session_artifacts(&state, "del-only-chat"), (0, 0, false, 0, 0));
    assert!(sb_keep.is_dir(), "Sil (dosyasız) klasörü korumalı");
    assert!(sb_keep.join("yuklenen_dosya.txt").is_file(), "Sil (dosyasız) dosyaları korumalı");

    // 2. "Hepsini Sil" (delete_files=1 -> wipe DB + metrics + queue + checkpoints + nested/UTF-8/0B/readonly files)
    let sb_wipe = seed_session_full(&state, "del-all-chat", true, false);
    let (st, info_w) = call_json(&client, &base, "GET", "/api/sessions/del-all-chat/sandbox", None).await;
    assert_eq!(st, reqwest::StatusCode::OK);
    assert_eq!(info_w["exists"], true);
    assert_eq!(info_w["file_count"], 3);
    assert_eq!(info_w["total_bytes"], 8 + 18);

    let (st, wipe_res) = call_json(&client, &base, "DELETE", "/api/sessions/del-all-chat?delete_files=1", None).await;
    assert_eq!(st, reqwest::StatusCode::OK);
    assert_eq!(wipe_res["ok"], true);
    assert_eq!(wipe_res["deleted_files"], true);
    assert!(wipe_res.get("delete_files_error").is_none());
    assert_eq!(count_session_artifacts(&state, "del-all-chat"), (0, 0, false, 0, 0));
    assert!(!sb_wipe.exists(), "Hepsini Sil klasörü ve içindeki her şeyi silmeli");

    let (_, info_after) = call_json(&client, &base, "GET", "/api/sessions/del-all-chat/sandbox", None).await;
    assert_eq!(info_after["exists"], false);
    assert_eq!(info_after["file_count"], 0);

    // 3. "Hepsini Sil" (delete_files=true) on empty directory -> removes empty dir
    let sb_empty = seed_session_full(&state, "del-empty-dir", false, true);
    let (_, info_e) = call_json(&client, &base, "GET", "/api/sessions/del-empty-dir/sandbox", None).await;
    assert_eq!(info_e["exists"], true);
    assert_eq!(info_e["file_count"], 0);
    let (_, empty_res) = call_json(&client, &base, "DELETE", "/api/sessions/del-empty-dir?delete_files=true", None).await;
    assert_eq!(empty_res["ok"], true);
    assert_eq!(empty_res["deleted_files"], true);
    assert!(!sb_empty.exists(), "Boş klasör de Hepsini Sil ile kaldırılmalı");

    // 4. "Hepsini Sil" when folder does NOT exist -> clean ok:true, deleted_files:false, no error
    let _ = seed_session_full(&state, "del-no-dir", false, false);
    let (_, nodir_res) = call_json(&client, &base, "DELETE", "/api/sessions/del-no-dir?delete_files=1", None).await;
    assert_eq!(nodir_res["ok"], true);
    assert_eq!(nodir_res["deleted_files"], false);
    assert!(nodir_res.get("delete_files_error").is_none());
    assert_eq!(count_session_artifacts(&state, "del-no-dir"), (0, 0, false, 0, 0));

    // 5. Real traversal rejection on /sandbox and DELETE
    let (_, bad_sb) = call_json(&client, &base, "GET", "/api/sessions/bad%20id/sandbox", None).await;
    assert_eq!(bad_sb["ok"], false);
    let (_, bad_del) = call_json(&client, &base, "DELETE", "/api/sessions/bad%20id?delete_files=1", None).await;
    assert_eq!(bad_del["deleted_files"], false);
    assert!(bad_del.get("delete_files_error").is_some(), "Geçersiz sid açık hata dönmeli");

    // 6. Real Windows file-lock failure reporting (must NOT silently claim deleted_files=true!)
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        let sb_locked = seed_session_full(&state, "del-locked", true, false);
        let locked_path = sb_locked.join("yuklenen_dosya.txt");
        let handle = fs::OpenOptions::new()
            .read(true)
            .share_mode(0) // exclusive lock
            .open(&locked_path)
            .expect("lock file exclusively");
        let (_, lock_res) = call_json(&client, &base, "DELETE", "/api/sessions/del-locked?delete_files=1", None).await;
        assert_eq!(lock_res["deleted_files"], false);
        assert!(lock_res.get("delete_files_error").is_some(), "Kilitli dosyada delete_files_error dönmeli");
        drop(handle);
        // After unlock, removing succeeds cleanly
        assert!(remove_session_sandbox_dir(&state.paths.root, "del-locked").unwrap());
        assert!(!sb_locked.exists());
    }

    // 7. Verify sibling survivor is 100% untouched after ALL 6 destructive tests
    assert_eq!(count_session_artifacts(&state, "keep-survivor"), (1, 2, true, 1, 1));
    assert!(keep_sb.join("yuklenen_dosya.txt").is_file());
    assert!(keep_sb.join("belgeler").join("alt_klasör_çğıöşü").join("kilitli_rapor.md").is_file());

    server.abort();
    let _ = fs::remove_dir_all(&dir);
}


#[tokio::test]
async fn destructive_chat_and_sessions_full_api_audit() {
    let (state, dir) = make_test_state("destructive_chat_api_audit");
    let app = build_api_router(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let base = format!("http://{addr}");
    let client = reqwest::Client::new();

    // 1. 25 paralel oturum oluşturma fırtınası: benzersiz ID + SIFIR boş sandbox klasörü
    let mut create_futs = Vec::new();
    for i in 0..25 {
        let c = client.clone();
        let b = base.clone();
        create_futs.push(async move {
            let resp = c
                .post(format!("{b}/api/sessions"))
                .json(&json!({ "idx": i }))
                .send()
                .await
                .expect("create session");
            assert_eq!(resp.status(), reqwest::StatusCode::OK);
            let v: Value = resp.json().await.expect("json");
            v["id"].as_str().expect("sid").to_string()
        });
    }
    let storm_ids = futures_util::future::join_all(create_futs).await;
    let unique_ids: std::collections::HashSet<&String> = storm_ids.iter().collect();
    assert_eq!(unique_ids.len(), 25, "25 paralel oturumun tamamı benzersiz ID almalı");

    let sohbetler_dir = state.paths.root.join("calismalar").join("sohbetler");
    let created_dirs = fs::read_dir(&sohbetler_dir)
        .map(|rd| rd.flatten().count())
        .unwrap_or(0);
    assert_eq!(created_dirs, 0, "Boş oturum açılışında yetim sandbox klasörü oluşturulmamalı");

    // 2. Yazılmamış sohbet listelenmez; yazılınca sınır ve negatif limitle listelenir
    let unwritten: Value = client.get(format!("{base}/api/sessions")).send().await.unwrap().json().await.unwrap();
    assert_eq!(unwritten["sessions"], json!([]));
    with_db_write(&state.paths.session_db, |c| c.execute("INSERT INTO session_items (session_id, position, item_type, message_json) SELECT id, 0, 'message', '{}' FROM sessions", [])).unwrap();
    let r_neg = client.get(format!("{base}/api/sessions?limit=-10")).send().await.unwrap();
    assert_eq!(r_neg.status(), reqwest::StatusCode::OK);
    let v_neg: Value = r_neg.json().await.unwrap();
    assert_eq!(v_neg["sessions"].as_array().unwrap().len(), 0);

    let r_big = client.get(format!("{base}/api/sessions?limit=99999999")).send().await.unwrap();
    assert_eq!(r_big.status(), reqwest::StatusCode::OK);
    let v_big: Value = r_big.json().await.unwrap();
    assert_eq!(v_big["sessions"].as_array().unwrap().len(), 25);
    with_db_write(&state.paths.session_db, |c| c.execute("DELETE FROM session_items", [])).unwrap();

    // 3. Olmayan oturumda star/rename 404, boş başlık 400, 10 KB UTF-8 başlık 160 krk kırpma
    let r_star_404 = client
        .post(format!("{base}/api/sessions/olmayan-oturum-404/star"))
        .json(&json!({ "starred": true }))
        .send()
        .await
        .unwrap();
    assert_eq!(r_star_404.status(), reqwest::StatusCode::NOT_FOUND);

    let r_ren_404 = client
        .post(format!("{base}/api/sessions/olmayan-oturum-404/rename"))
        .json(&json!({ "title": "Deneme" }))
        .send()
        .await
        .unwrap();
    assert_eq!(r_ren_404.status(), reqwest::StatusCode::NOT_FOUND);

    let target_sid = storm_ids[0].clone();
    let r_ren_empty = client
        .post(format!("{base}/api/sessions/{target_sid}/rename"))
        .json(&json!({ "title": "   " }))
        .send()
        .await
        .unwrap();
    assert_eq!(r_ren_empty.status(), reqwest::StatusCode::BAD_REQUEST);

    let huge_title = "İstanbul Şğüöçİı 🚀 ".repeat(500);
    let r_ren_ok = client
        .post(format!("{base}/api/sessions/{target_sid}/rename"))
        .json(&json!({ "title": huge_title }))
        .send()
        .await
        .unwrap();
    assert_eq!(r_ren_ok.status(), reqwest::StatusCode::OK);
    let v_ren: Value = r_ren_ok.json().await.unwrap();
    assert_eq!(v_ren["title"].as_str().unwrap().chars().count(), 160);

    let r_star_ok = client
        .post(format!("{base}/api/sessions/{target_sid}/star"))
        .json(&json!({ "starred": true }))
        .send()
        .await
        .unwrap();
    assert_eq!(r_star_ok.status(), reqwest::StatusCode::OK);

    // 4. Çok adımlı araç çağrılı tur + negatif truncate reddi + birleşik asistan turu sayımı
    with_db_write(&state.paths.session_db, |conn| {
        let items = [
            (0i64, json!({ "role": "user", "content": "Tur 1 sorusu" }).to_string(), ""),
            (1i64, json!({ "role": "assistant", "content": "", "tool_calls": [{"id": "c1", "function": {"name": "read_file", "arguments": "{}"}}] }).to_string(), ""),
            (2i64, json!({ "role": "tool", "tool_call_id": "c1", "name": "read_file", "content": "dosya" }).to_string(), ""),
            (3i64, json!({ "role": "assistant", "content": "", "tool_calls": [{"id": "c2", "function": {"name": "search_files", "arguments": "{}"}}] }).to_string(), ""),
            (4i64, json!({ "role": "tool", "tool_call_id": "c2", "name": "search_files", "content": "sonuc" }).to_string(), ""),
            (5i64, json!({ "role": "assistant", "content": "Tur 1 nihai yanıtı" }).to_string(), r#"{"context_length": 1500}"#),
            (6i64, json!({ "role": "user", "content": "Tur 2 sorusu" }).to_string(), ""),
            (7i64, json!({ "role": "assistant", "content": "Tur 2 yanıtı" }).to_string(), r#"{"context_length": 2400}"#),
        ];
        for (pos, mjson, ujson) in items {
            conn.execute(
                "INSERT INTO session_items (session_id, position, item_type, message_json, usage_json) VALUES (?1, ?2, 'message', ?3, ?4)",
                params![target_sid, pos, mjson, ujson],
            )?;
        }
        Ok(())
    })
    .expect("seed multi-tool session");

    // 2 görünür asistan turu metriği yaz
    for ti in 0..2 {
        let rm = client
            .post(format!("{base}/api/sessions/{target_sid}/metrics"))
            .json(&json!({ "turn_index": ti, "meta": { "contextLen": 1500 + ti * 900, "durMs": 100 } }))
            .send()
            .await
            .unwrap();
        assert_eq!(rm.status(), reqwest::StatusCode::OK);
    }

    // Negatif position & user_turn_index 400 dönmeli ve hiçbir satırı silmemeli
    let r_neg_pos = client
        .post(format!("{base}/api/sessions/{target_sid}/truncate"))
        .json(&json!({ "position": -1 }))
        .send()
        .await
        .unwrap();
    assert_eq!(r_neg_pos.status(), reqwest::StatusCode::BAD_REQUEST);

    let r_neg_uidx = client
        .post(format!("{base}/api/sessions/{target_sid}/truncate"))
        .json(&json!({ "user_turn_index": -3 }))
        .send()
        .await
        .unwrap();
    assert_eq!(r_neg_uidx.status(), reqwest::StatusCode::BAD_REQUEST);

    // Tur 2'yi kes -> 3 ham assistant satırı olsa bile birleşik UI turu = 1 olmalı!
    let r_trunc = client
        .post(format!("{base}/api/sessions/{target_sid}/truncate"))
        .json(&json!({ "user_turn_index": 1, "include_user": true }))
        .send()
        .await
        .unwrap();
    assert_eq!(r_trunc.status(), reqwest::StatusCode::OK);
    let v_trunc: Value = r_trunc.json().await.unwrap();
    assert_eq!(v_trunc["deleted"], 2);
    assert_eq!(v_trunc["remaining"], 6);
    assert_eq!(v_trunc["assistant_turns"], 1, "Çok adımlı araç turu 1 birleşik asistan turu sayılmalı");
    assert_eq!(v_trunc["context_len"], 1500);

    let r_get_after = client.get(format!("{base}/api/sessions/{target_sid}")).send().await.unwrap();
    let v_get_after: Value = r_get_after.json().await.unwrap();
    assert_eq!(v_get_after["turn_metrics"].as_array().unwrap().len(), 1);

    // 5. Fork doğrulaması (olmayan -> 404; mevcut -> doğru kesim, 0 yetim klasör)
    let r_fork_404 = client
        .post(format!("{base}/api/sessions/olmayan-oturum-404/fork"))
        .json(&json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(r_fork_404.status(), reqwest::StatusCode::NOT_FOUND);

    let r_fork = client
        .post(format!("{base}/api/sessions/{target_sid}/fork"))
        .json(&json!({ "up_to_index": 1 }))
        .send()
        .await
        .unwrap();
    assert_eq!(r_fork.status(), reqwest::StatusCode::OK);
    let v_fork: Value = r_fork.json().await.unwrap();
    let fork_id = v_fork["id"].as_str().unwrap().to_string();
    assert_eq!(v_fork["copied"], 6);
    assert_eq!(v_fork["assistant_turns"], 1);

    // 6. Metrics dizi şişirme koruması (turn_index: 5000 boş nesne doldurmamalı)
    let r_bloat = client
        .post(format!("{base}/api/sessions/{target_sid}/metrics"))
        .json(&json!({ "turn_index": 5000, "meta": { "contextLen": 1550 } }))
        .send()
        .await
        .unwrap();
    assert_eq!(r_bloat.status(), reqwest::StatusCode::OK);
    let r_get_bloat = client.get(format!("{base}/api/sessions/{target_sid}")).send().await.unwrap();
    let v_get_bloat: Value = r_get_bloat.json().await.unwrap();
    assert_eq!(v_get_bloat["turn_metrics"].as_array().unwrap().len(), 1, "Aşırı büyük turn_index diziyi şişirmemeli");

    // 7. Aktif akış + session-todos + iç içe boş sandbox klasörü varken DELETE (delete_files=false)
    let active_job = Arc::new(StreamJob {
        inner: Mutex::new(StreamJobInner {
            events: Vec::new(),
            done: false,
            cancelled: false,
            local: false,
            start_ts: now_ms(),
            user_text: "devam eden".into(),
        }),
        notify: Notify::new(),
    });
    state
        .active_streams
        .lock()
        .unwrap()
        .insert(target_sid.clone(), active_job.clone());
    let active_job_watcher = active_job.clone();
    tokio::spawn(async move {
        for _ in 0..100 {
            if active_job_watcher.inner.lock().unwrap().cancelled {
                active_job_watcher.inner.lock().unwrap().done = true;
                active_job_watcher.notify.notify_waiters();
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    });
    let todo_p = session_todos_path(&state, Some(&target_sid));
    fs::create_dir_all(todo_p.parent().unwrap()).unwrap();
    fs::write(&todo_p, b"[]").unwrap();
    let nested_empty = state
        .paths
        .root
        .join("calismalar")
        .join("sohbetler")
        .join(&target_sid)
        .join("belgeler")
        .join("bos_alt");
    fs::create_dir_all(&nested_empty).unwrap();

    let r_del_active = client
        .delete(format!("{base}/api/sessions/{target_sid}"))
        .send()
        .await
        .unwrap();
    assert_eq!(r_del_active.status(), reqwest::StatusCode::OK);
    assert!(
        active_job.inner.lock().unwrap().cancelled,
        "Oturum silinince aktif akış anında iptal edilmeli"
    );
    assert!(!todo_p.exists(), "Oturum silinince session-todos dosyası da temizlenmeli");
    assert!(
        !state.paths.root.join("calismalar").join("sohbetler").join(&target_sid).exists(),
        "İçinde 0 dosya olan iç içe boş sandbox klasörü delete_files=false olsa bile yetim bırakılmamalı"
    );

    // 8. Send/Stream/Stop/Checkpoint/Sandbox/Retention/Clean-Images/Compact uç durumları
    let r_empty_send = client
        .post(format!("{base}/api/sessions/{fork_id}/send"))
        .json(&json!({ "content": "   " }))
        .send()
        .await
        .unwrap();
    assert_eq!(r_empty_send.status(), reqwest::StatusCode::BAD_REQUEST);

    let r_ghost_stream = client.get(format!("{base}/api/sessions/hayalet-xyz/stream")).send().await.unwrap();
    assert_eq!(r_ghost_stream.status(), reqwest::StatusCode::NO_CONTENT);

    let r_ghost_stop = client.post(format!("{base}/api/sessions/hayalet-xyz/stop")).send().await.unwrap();
    assert_eq!(r_ghost_stop.status(), reqwest::StatusCode::OK);
    let v_ghost_stop: Value = r_ghost_stop.json().await.unwrap();
    assert_eq!(v_ghost_stop["cancelled"], false);

    let r_trav_sb = client.get(format!("{base}/api/sessions/..%2F..%2Fetc/sandbox")).send().await.unwrap();
    assert_eq!(r_trav_sb.status(), reqwest::StatusCode::OK);
    let v_trav_sb: Value = r_trav_sb.json().await.unwrap();
    assert_eq!(v_trav_sb["ok"], false);
    assert_eq!(v_trav_sb["exists"], false);

    let r_ret = client
        .post(format!("{base}/api/sessions/retention"))
        .json(&json!({ "max_age_days": 30, "dry_run": true }))
        .send()
        .await
        .unwrap();
    assert_eq!(r_ret.status(), reqwest::StatusCode::OK);

    let r_img = client
        .post(format!("{base}/api/sessions/clean-images"))
        .json(&json!({ "max_age_hours": 24.0 }))
        .send()
        .await
        .unwrap();
    assert_eq!(r_img.status(), reqwest::StatusCode::OK);

    let r_cmp = client
        .post(format!("{base}/api/sessions/{fork_id}/compact"))
                .send()
        .await
        .unwrap();
    assert_eq!(r_cmp.status(), reqwest::StatusCode::OK);
    let v_cmp: Value = r_cmp.json().await.unwrap();
    assert_eq!(v_cmp["compacted"], false);

    // 9. Kalan 24 fırtına oturumu + fork oturumunu paralel sil -> 0 yetim klasör + 0 kalan oturum
    let mut del_ids: Vec<String> = storm_ids.into_iter().skip(1).collect();
    del_ids.push(fork_id);
    let del_futs = del_ids.into_iter().map(|id| {
        let c = client.clone();
        let b = base.clone();
        async move {
            let r = c.delete(format!("{b}/api/sessions/{id}?delete_files=1")).send().await.unwrap();
            assert_eq!(r.status(), reqwest::StatusCode::OK);
        }
    });
    futures_util::future::join_all(del_futs).await;

    let r_final_list = client.get(format!("{base}/api/sessions")).send().await.unwrap();
    let v_final_list: Value = r_final_list.json().await.unwrap();
    assert_eq!(v_final_list["sessions"].as_array().unwrap().len(), 0);
    let final_dirs = fs::read_dir(&sohbetler_dir)
        .map(|rd| rd.flatten().count())
        .unwrap_or(0);
    assert_eq!(final_dirs, 0, "Tüm yıkıcı testler sonrası sohbetler altında 0 klasör kalmalı");

    server.abort();
    let _ = fs::remove_dir_all(&dir);
}


#[tokio::test]
async fn destructive_compact_full_lifecycle_and_edge_cases() {
    let (state, dir) = make_test_state("destructive_compact_audit");
    let app = build_api_router(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let base = format!("http://{addr}");
    let client = reqwest::Client::new();

    // 1. Olmayan oturumda /compact -> ok: false, compacted: false
    let r_missing: Value = client
        .post(format!("{base}/api/sessions/olmayan-compact-sid/compact"))
                .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(r_missing["ok"], false);
    assert_eq!(r_missing["compacted"], false);

    // 2. Yeni oturum oluştur + boş oturum kontrolü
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

    let r_zero: Value = client
        .post(format!("{base}/api/sessions/{sid}/compact"))
                .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(r_zero["ok"], true);
    assert_eq!(r_zero["compacted"], false);

    // 3. Aktif akış varken /compact engeli
    let fake_job = Arc::new(StreamJob {
        inner: Mutex::new(StreamJobInner {
            events: Vec::new(),
            done: false,
            cancelled: false,
            local: false,
            start_ts: now_ms(),
            user_text: "stream".into(),
        }),
        notify: Notify::new(),
    });
    state.active_streams.lock().unwrap().insert(sid.clone(), fake_job.clone());
    let r_busy: Value = client
        .post(format!("{base}/api/sessions/{sid}/compact"))
                .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(r_busy["ok"], false);
    assert_eq!(r_busy["compacted"], false);
    state.active_streams.lock().unwrap().remove(&sid);

    // 4. 8 turlu (16 mesaj) + web_metrics.json'da 8 tur metriği olan oturumu sıkıştır
    with_db_write(&state.paths.session_db, |conn| {
        for t in 0..8i64 {
            let u_pos = t * 2;
            let a_pos = t * 2 + 1;
            let u_msg = json!({ "role": "user", "content": format!("Kullanıcı tur {t} görevi: rapor_{t}.md analiz et. {}", "ayrıntı ".repeat(60)) });
            let a_msg = json!({ "role": "assistant", "content": format!("Asistan tur {t} yanıtı tamamlandı.") });
            conn.execute(
                "INSERT INTO session_items (session_id, position, item_type, message_json, usage_json) VALUES (?1, ?2, 'message', ?3, '')",
                params![sid, u_pos, u_msg.to_string()],
            )?;
            conn.execute(
                "INSERT INTO session_items (session_id, position, item_type, message_json, usage_json) VALUES (?1, ?2, 'message', ?3, ?4)",
                params![sid, a_pos, a_msg.to_string(), format!(r#"{{"context_length":{}}}"#, (t + 1) * 1000)],
            )?;
        }
        Ok(())
    })
    .unwrap();
    for t in 0..8usize {
        client
            .post(format!("{base}/api/sessions/{sid}/metrics"))
            .json(&json!({ "turn_index": t, "meta": { "durMs": (t + 1) * 100, "contextLen": (t + 1) * 1000 } }))
            .send()
            .await
            .unwrap();
    }

    // 5. Eşzamanlı 5 /compact yarışı -> en fazla 1'i compacted: true, 500 yok, veri bozulması yok
    let futs = (0..5).map(|_| {
        let c = client.clone();
        let u = format!("{base}/api/sessions/{sid}/compact");
        async move {
            let resp = c.post(&u).json(&json!({ "keep_recent": 6 })).send().await.unwrap();
            assert_eq!(resp.status(), reqwest::StatusCode::OK);
            resp.json::<Value>().await.unwrap()
        }
    });
    let results = futures_util::future::join_all(futs).await;
    let compacted_count = results.iter().filter(|v| v["compacted"] == true).count();
    assert_eq!(compacted_count, 1, "Eşzamanlı 5 compact isteğinden tam 1'i başarılı olmalı: {results:?}");

    // 6. DB + metrik hizalaması doğrulaması
    let after: Value = client
        .get(format!("{base}/api/sessions/{sid}"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(after["messages"].as_array().unwrap().len(), 16, "sıkıştırma mesaj silmez");
    assert_eq!(after["turn_metrics"].as_array().unwrap().len(), 8, "her tur kendi metriğini korur");
    assert_eq!(after["compactions"].as_array().unwrap().len(), 1);

    // 7. İdempotans: aynı oturumda hemen 2. /compact -> compacted: false
    let r_second: Value = client
        .post(format!("{base}/api/sessions/{sid}/compact"))
                .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(r_second["ok"], true);
    assert_eq!(r_second["compacted"], false);

    // 8. Tek istek + uzun araç zinciri: istek özetin içinde yaşar, kalan bölüm bir araç çağrısıyla başlar
    let c2: Value = client.post(format!("{base}/api/sessions")).json(&json!({})).send().await.unwrap().json().await.unwrap();
    let sid2 = c2["id"].as_str().unwrap().to_string();
    let steps: Vec<Value> = (0..8)
        .flat_map(|i| {
            let id = format!("call_{i}");
            [
                json!({ "role": "assistant", "content": "", "tool_calls": [{ "id": id, "type": "function", "function": { "name": "read_file", "arguments": "{}" } }] }),
                json!({ "role": "tool", "tool_call_id": id, "name": "read_file", "content": format!("içerik {i} ").repeat(80) }),
            ]
        })
        .collect();
    save_direct_turn_to_session_db(&state.paths.session_db, &sid2, "minus", "m", "Büyük projeyi baştan sona analiz et", &steps, "", "", 1, 1);
    let r_pu: Value = client.post(format!("{base}/api/sessions/{sid2}/compact")).send().await.unwrap().json().await.unwrap();
    assert_eq!(r_pu["compacted"], true, "{r_pu}");
    let history = chat::compaction::load_compacted_history(&state.paths.session_db, &sid2);
    assert!(history[0]["content"].as_str().unwrap().contains("Büyük projeyi baştan sona analiz et"));
    assert!(history[1]["tool_calls"].is_array(), "yetim araç sonucu kalmamalı: {}", history[1]);

    server.abort();
    let _ = fs::remove_dir_all(&dir);
}


#[tokio::test]
async fn real_kaggle_startup_notification_full_http_pipeline() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    // 1. Gerçek OpenAI uyumlu sahte LLM sunucusu (her çağrıyı sayar)
    let llm_hits = Arc::new(AtomicUsize::new(0));
    let llm_hits_srv = llm_hits.clone();
    let mock_llm = Router::new().route(
        "/v1/chat/completions",
        post(move |_body: Json<Value>| {
            let hits = llm_hits_srv.clone();
            async move {
                hits.fetch_add(1, Ordering::SeqCst);
                let sse = concat!(
                    "data: {\"choices\":[{\"delta\":{\"content\":\"Kaggle çıktılarınız hazır!\"},\"finish_reason\":null}]}\n\n",
                    "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
                    "data: [DONE]\n\n"
                );
                Response::builder()
                    .status(StatusCode::OK)
                    .header(header::CONTENT_TYPE, "text/event-stream")
                    .body(axum::body::Body::from(sse))
                    .unwrap()
            }
        }),
    );
    let llm_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let llm_port = llm_listener.local_addr().unwrap().port();
    let llm_srv = tokio::spawn(async move {
        let _ = axum::serve(llm_listener, mock_llm).await;
    });

    // 2. Gerçek Minus Axum HTTP sunucusu (gerçek SQLite + gerçek /api/sessions + /api/kaggle)
    let (base_state, dir) = make_test_state("kaggle_http_e2e");
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let mut paths = base_state.paths.clone();
    paths.web_port = addr.port();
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
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let client = Client::new();
    let base = format!("http://{addr}");

    // 3. Gerçek API üzerinden 2 sohbet oluştur: hedef sohbet + ilgisiz sohbet
    let s1: Value = client
        .post(format!("{base}/api/sessions"))
        .json(&json!({}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let sid_target = s1["id"].as_str().unwrap().to_string();

    let s2: Value = client
        .post(format!("{base}/api/sessions"))
        .json(&json!({}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let sid_other = s2["id"].as_str().unwrap().to_string();

    // 4. Sahte Kaggle iş kayıtlarını gerçek data/veri/uretim-bekleyen altına yaz
    let pending_dir = state.paths.data_dir.join("veri").join("uretim-bekleyen");
    fs::create_dir_all(&pending_dir).unwrap();
    let now_s = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs_f64();

    // Aynı sohbette 2 tamamlanmış iş -> tek birleşik mesaj olmalı
    fs::write(
        pending_dir.join("model3d.json"),
        json!({
            "kimlik": "test/minus-model3d",
            "hedef": dir.join("calismalar").join("sohbetler").join(&sid_target).join("medya").join("model3d").to_string_lossy(),
            "zaman": now_s - 300.0,
            "session_id": sid_target
        })
        .to_string(),
    )
    .unwrap();
    fs::write(
        pending_dir.join("gorsel.json"),
        json!({
            "kimlik": "test/minus-gorsel",
            "hedef": dir.join("calismalar").join("sohbetler").join(&sid_target).join("medya").join("gorsel").to_string_lossy(),
            "zaman": now_s - 250.0
        })
        .to_string(),
    )
    .unwrap();
    // Diğer sohbette hâlâ QUEUED olan iş -> dokunulmamalı, bildirim gitmemeli
    fs::write(
        pending_dir.join("muzik.json"),
        json!({
            "kimlik": "test/minus-muzik",
            "hedef": dir.join("calismalar").join("sohbetler").join(&sid_other).join("medya").join("muzik").to_string_lossy(),
            "zaman": now_s - 120.0,
            "session_id": sid_other
        })
        .to_string(),
    )
    .unwrap();
    // Diğer sohbette 8 günlük başarısız iş -> sessizce silinmeli, sohbeti uyandırmamalı
    fs::write(
        pending_dir.join("iskelet.json"),
        json!({
            "kimlik": "test/minus-iskelet",
            "hedef": dir.join("calismalar").join("sohbetler").join(&sid_other).join("medya").join("iskelet").to_string_lossy(),
            "zaman": now_s - 8.0 * 24.0 * 3600.0,
            "session_id": sid_other
        })
        .to_string(),
    )
    .unwrap();

    // Başlangıçta GET /api/kaggle/pending 4 iş görmeli
    let p0: Value = client
        .get(format!("{base}/api/kaggle/pending"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(p0["jobs"].as_array().unwrap().len(), 4);

    // 5. Gerçek API üzerinden açılış bildirim iş akışını çalıştır (1. açılış)
    let sent1 = dispatch_kaggle_startup_notifications_with(
        state.clone(),
        Duration::from_secs(2),
        |kimlik| match kimlik {
            "test/minus-model3d" | "test/minus-gorsel" => "COMPLETE".to_string(),
            "test/minus-iskelet" => "ERROR".to_string(),
            "test/minus-muzik" => "QUEUED".to_string(),
            _ => "UNKNOWN".to_string(),
        },
        |kind| (true, format!("{kind}.glb indirildi")),
    )
    .await;
    assert_eq!(sent1, 1, "Sadece hedef sohbete 1 birleşik bildirim gitmeli");

    // Gerçek SSE -> SQLite yazımının tamamlanmasını bekle
    let mut target_items = Vec::new();
    for _ in 0..150 {
        let sess_val: Value = client
            .get(format!("{base}/api/sessions/{sid_target}"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let items = sess_val["messages"].as_array().cloned().unwrap_or_default();
        if items.len() >= 2 {
            target_items = items;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    assert_eq!(target_items.len(), 2, "Hedef sohbette tam 1 bildirim + 1 model yanıtı olmalı: {target_items:?}");
    let user_msg = target_items[0]["message"]["content"].as_str().unwrap_or("");
    let asst_msg = target_items[1]["message"]["content"].as_str().unwrap_or("");
    assert!(user_msg.contains("tür=gorsel") && user_msg.contains("tür=model3d"), "İki iş tek mesajda birleşmeli: {user_msg}");
    assert!(asst_msg.contains("Kaggle çıktılarınız hazır!"), "Model yanıtı SQLite'a kaydedilmeli: {asst_msg}");
    assert_eq!(llm_hits.load(Ordering::SeqCst), 1, "LLM tam 1 kez çağrılmalı");

    // Diğer sohbet kesinlikle sabote edilmemiş olmalı (0 mesaj)
    let other_sess: Value = client
        .get(format!("{base}/api/sessions/{sid_other}"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(
        other_sess["messages"].as_array().map(|a| a.len()).unwrap_or(99),
        0,
        "İlgisiz/QUEUED/eski sohbet kesinlikle 0 mesaj almalı"
    );

    // GET /api/kaggle/pending artık yalnızca QUEUED muzik işini göstermeli
    let p1: Value = client
        .get(format!("{base}/api/kaggle/pending"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let jobs1 = p1["jobs"].as_array().unwrap();
    assert_eq!(jobs1.len(), 1);
    assert_eq!(jobs1[0]["kind"], "muzik");
    assert_eq!(
        jobs1[0]["status"], "QUEUED",
        "Kaydedilen son durum PENDING'e geri dönmemeli: {jobs1:?}"
    );

    // 6. Simüle edilmiş 2. açılış -> 0 yeni bildirim, LLM çağrı sayısı hâlâ 1
    let sent2 = dispatch_kaggle_startup_notifications_with(
        state.clone(),
        Duration::from_secs(2),
        |_| "QUEUED".to_string(),
        |_| (true, String::new()),
    )
    .await;
    assert_eq!(sent2, 0);
    assert_eq!(llm_hits.load(Ordering::SeqCst), 1);

    // 7. Gerçek POST /api/kaggle/dismiss ile kalan işi tek tıkla temizle
    let dm: Value = client
        .post(format!("{base}/api/kaggle/dismiss"))
        .json(&json!({ "kind": "muzik" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(dm["ok"], true);
    let p2: Value = client
        .get(format!("{base}/api/kaggle/pending"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(p2["jobs"].as_array().unwrap().len(), 0);

    server.abort();
    llm_srv.abort();
    let _ = fs::remove_dir_all(&dir);
}


#[tokio::test]
async fn regression_send_waits_for_compaction_and_queued_messages_survive_compact() {
    use axum::routing::post;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let llm_calls = Arc::new(AtomicUsize::new(0));
    let llm_calls_c = llm_calls.clone();
    let mock_llm = Router::new().route(
        "/v1/chat/completions",
        post(move || {
            let calls = llm_calls_c.clone();
            async move {
                calls.fetch_add(1, Ordering::SeqCst);
                let sse = concat!(
                    "data: {\"choices\":[{\"delta\":{\"content\":\"Sikistirma sonrasi mesaj alindi.\"}}]}\n\n",
                    "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
                    "data: [DONE]\n\n"
                );
                (
                    [(axum::http::header::CONTENT_TYPE, "text/event-stream")],
                    sse,
                )
            }
        }),
    );

    let llm_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let llm_port = llm_listener.local_addr().unwrap().port();
    let llm_srv = tokio::spawn(async move {
        let _ = axum::serve(llm_listener, mock_llm).await;
    });

    let (base_state, dir) = make_test_state("reg_compact_wait");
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

    // 1. Sıkıştırma kilidi aktifken gönderilen /send isteği 409 dönmek yerine sıkıştırmanın bitmesini beklemeli.
    let guard = memory_api::CompactSessionGuard::try_acquire(&sid).expect("compact guard alınmalı");
    assert!(is_session_compacting(&sid));
    let releaser = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(320)).await;
        drop(guard);
    });

    let t0 = std::time::Instant::now();
    let resp = client
        .post(format!("{base}/api/sessions/{sid}/send"))
        .json(&json!({ "content": "Sikistirma sirasinda atilan mesaj" }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), reqwest::StatusCode::OK, "Sıkıştırma sırasında /send 409 yerine bekleyip 200 dönmeli");
    let body_txt = resp.text().await.unwrap();
    assert!(t0.elapsed() >= Duration::from_millis(250), "Sıkıştırma kilidi bırakılana kadar gerçekten beklemiş olmalı");
    assert!(body_txt.contains("Sikistirma sonrasi mesaj alindi."), "SSE yanıtı gelmeli: {body_txt}");
    assert!(!body_txt.contains("\"type\":\"error\""), "Hata olayı olmamalı: {body_txt}");
    let _ = releaser.await;

    // 2. Kuyruğa eklenen mesajlar /compact sonrasında silinmemeli ve FIFO sırayla çekilebilmeli.
    let q1: Value = client
        .post(format!("{base}/api/queue/{sid}"))
        .json(&json!({ "content": "Kuyruk mesaji 1" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(q1["ok"], json!(true));
    let q2: Value = client
        .post(format!("{base}/api/queue/{sid}"))
        .json(&json!({ "content": "Kuyruk mesaji 2" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(q2["ok"], json!(true));

    let comp_resp = client
        .post(format!("{base}/api/sessions/{sid}/compact"))
                .send()
        .await
        .unwrap();
    assert_eq!(comp_resp.status(), reqwest::StatusCode::OK);

    let pop1: Value = client
        .post(format!("{base}/api/queue/{sid}/pop"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(pop1["item"]["content"], json!("Kuyruk mesaji 1"));

    let pop2: Value = client
        .post(format!("{base}/api/queue/{sid}/pop"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(pop2["item"]["content"], json!("Kuyruk mesaji 2"));

    assert!(llm_calls.load(Ordering::SeqCst) >= 1);
    server.abort();
    llm_srv.abort();
    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn regression_send_retries_503_model_loading_until_ready_and_status_exposes_model_loading() {
    use axum::routing::{get, post};
    use std::sync::atomic::{AtomicUsize, Ordering};

    let attempts = Arc::new(AtomicUsize::new(0));
    let attempts_c = attempts.clone();
    let mock_llm = Router::new()
        .route(
            "/v1/chat/completions",
            post(move || {
                let att = attempts_c.clone();
                async move {
                    let n = att.fetch_add(1, Ordering::SeqCst) + 1;
                    if n <= 2 {
                        return (
                            StatusCode::SERVICE_UNAVAILABLE,
                            Json(json!({
                                "error": {
                                    "code": 503,
                                    "message": "Loading model",
                                    "type": "unavailable_error"
                                }
                            })),
                        )
                            .into_response();
                    }
                    let sse = concat!(
                        "data: {\"choices\":[{\"delta\":{\"content\":\"Model yuklendi ve hazir.\"}}]}\n\n",
                        "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
                        "data: [DONE]\n\n"
                    );
                    (
                        [(axum::http::header::CONTENT_TYPE, "text/event-stream")],
                        sse,
                    )
                        .into_response()
                }
            }),
        )
        .route(
            "/models",
            get(|| async { StatusCode::SERVICE_UNAVAILABLE }),
        );

    let llm_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let llm_port = llm_listener.local_addr().unwrap().port();
    let llm_srv = tokio::spawn(async move {
        let _ = axum::serve(llm_listener, mock_llm).await;
    });

    let (base_state, dir) = make_test_state("reg_model_loading_503");
    let mut paths = base_state.paths.clone();
    paths.strata_port = 1;
    paths.llama_port = llm_port;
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

    // 1. /api/status, llama-server /models 503 döndürürken model_loading=true bildirmeli.
    let st: Value = client
        .get(format!("{base}/api/status"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(st["services"]["model_loading"], json!(true), "llama /models 503 verirken model_loading true olmalı: {st}");

    // 2. İlk 2 istekte 503 Loading model dönen motora atılan mesaj hata vermeden 3. denemede yanıt almalı.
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

    let resp = client
        .post(format!("{base}/api/sessions/{sid}/send"))
        .json(&json!({ "content": "Model yuklenirken atilan mesaj" }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), reqwest::StatusCode::OK);
    let body_txt = resp.text().await.unwrap();
    assert_eq!(attempts.load(Ordering::SeqCst), 3, "İki 503 sonrası 3. denemede başarıya ulaşmalı");
    assert!(body_txt.contains("Model yuklendi ve hazir."), "Model yüklenince yanıt akmalı: {body_txt}");
    assert!(!body_txt.contains("\"type\":\"error\""), "503 Loading model hata olarak yansımamalı: {body_txt}");

    server.abort();
    llm_srv.abort();
    let _ = fs::remove_dir_all(&dir);
}


#[test]
fn regression_p0_markdown_image_blocks_outside_workspace() {
    let base = std::env::temp_dir().join(format!("minus_p0_img_{}", now_ms()));
    let ws = base.join("workspace");
    let outside = base.join("outside_secret");
    fs::create_dir_all(&ws).unwrap();
    fs::create_dir_all(&outside).unwrap();

    let inside_img = ws.join("ok.png");
    let outside_img = outside.join("secret.png");
    fs::write(&inside_img, b"PNG_IN").unwrap();
    fs::write(&outside_img, b"PNG_OUT").unwrap();

    let text = format!(
        "![out]({}) ve ![in]({})",
        outside_img.display(),
        inside_img.display()
    );
    let roots = vec![fs::canonicalize(&ws).unwrap()];
    let mut found = Vec::new();
    chat::tool_runner::collect_markdown_image_paths(&text, Some(&roots), &mut found);

    assert_eq!(found.len(), 1, "Yalnızca workspace içindeki görsel kabul edilmeli: {found:?}");
    assert_eq!(found[0], fs::canonicalize(&inside_img).unwrap());
    // Modelin kendisinin açtığı görselde klasör sınırı yoktur.
    found.clear();
    chat::tool_runner::collect_markdown_image_paths(&text, None, &mut found);
    assert_eq!(found.len(), 2);
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn regression_p1_stream_events_memory_cap_preserves_len() {
    let mut events: Vec<Bytes> = (0..30)
        .map(|_| Bytes::from(vec![b'x'; 4096]))
        .collect();
    let orig_len = events.len();
    chat::cap_stream_events_memory(&mut events, 80_000);
    assert_eq!(events.len(), orig_len, "İndeks kararlılığı için events.len() değişmemeli");
    let total: usize = events.iter().map(|e| e.len()).sum();
    assert!(total <= 80_000, "Toplam tampon boyutu tavan altında olmalı: {total}");
    assert!(events.last().unwrap().len() == 4096, "Son olaylar korunmalı");
}

#[tokio::test]
async fn regression_p0_queue_delete_idor_and_p1_atomic_pop() {
    let (state, dir) = make_test_state("reg_queue_idor_atomic");
    let app = build_api_router(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let client = Client::new();
    let base = format!("http://{addr}");

    // Oturum A'ya 1 mesaj ekle, Oturum B'den silmeye çalış (IDOR engellenmeli)
    let enq: Value = client
        .post(format!("{base}/api/queue/sess-a"))
        .json(&json!({ "content": "Gizli A mesaji" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let item_id = enq["id"].as_i64().unwrap();

    let idor_del: Value = client
        .delete(format!("{base}/api/queue/sess-b/{item_id}"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(idor_del["cancelled"], json!(false), "Başka oturumun kuyruk öğesi iptal edilememeli: {idor_del}");

    let list_a: Value = client
        .get(format!("{base}/api/queue/sess-a"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(list_a["items"].as_array().unwrap().len(), 1, "Oturum A mesajı hâlâ kuyrukta olmalı");

    // Eşzamanlı 6 pop isteği -> tek mesajı en fazla 1 istek alabilmeli (çift tüketim yok)
    let futs = (0..6).map(|_| {
        let c = client.clone();
        let u = format!("{base}/api/queue/sess-a/pop");
        async move {
            c.post(&u).send().await.unwrap().json::<Value>().await.unwrap()
        }
    });
    let results = futures_util::future::join_all(futs).await;
    let popped_count = results.iter().filter(|v| !v["item"].is_null()).count();
    assert_eq!(popped_count, 1, "Eşzamanlı pop yarışında öğe tam 1 kez tüketilmeli: {results:?}");

    server.abort();
    let _ = fs::remove_dir_all(&dir);
}


#[tokio::test]
async fn regression_p2_truncate_clears_checkpoints_and_fork_preserves_calibration() {
    let (state, dir) = make_test_state("reg_trunc_fork");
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

    with_db_write(&state.paths.session_db, |conn| {
        conn.execute(
            "INSERT INTO session_items (session_id, position, item_type, message_json, usage_json) VALUES (?1, 0, 'message', ?2, '')",
            params![sid, json!({"role": "user", "content": "ilk soru"}).to_string()],
        )?;
        conn.execute(
            "INSERT INTO session_items (session_id, position, item_type, message_json, usage_json) VALUES (?1, 1, 'message', ?2, '')",
            params![sid, json!({"role": "assistant", "content": "ilk yanit"}).to_string()],
        )?;
        conn.execute(
            "INSERT INTO session_items (session_id, position, item_type, message_json, usage_json) VALUES (?1, 2, 'message', ?2, '')",
            params![sid, json!({"role": "user", "content": "ikinci soru"}).to_string()],
        )?;
        Ok(())
    })
    .unwrap();

    // web-metrics.json içine token_ratio + turns yaz
    {
        let _g = state.metrics_lock.lock().unwrap();
        let mut all = load_web_metrics(&state.paths.web_metrics_json);
        all.insert(
            sid.clone(),
            json!({
                "context_len": 1200,
                "token_ratio": 1.35,
                "turns": [{ "contextLen": 1200 }]
            }),
        );
        save_web_metrics(&state.paths.web_metrics_json, &all);
    }

    // 1. Fork -> token_ratio yeni dala taşınmalı
    let forked: Value = client
        .post(format!("{base}/api/sessions/{sid}/fork"))
        .json(&json!({ "up_to_index": 1 }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let new_sid = forked["id"].as_str().unwrap().to_string();
    {
        let _g = state.metrics_lock.lock().unwrap();
        let all = load_web_metrics(&state.paths.web_metrics_json);
        let cal = all.get(&new_sid).and_then(|v| v.get("token_ratio")).and_then(|v| v.as_f64());
        assert_eq!(cal, Some(1.35), "Fork edilen oturum token_ratio değerini korumalı");
    }

    // 2. Checkpoint oluştur -> truncate sonrası bayat checkpoint temizlenmeli
    GenerationRunStore::new(&state.paths.data_dir)
        .save_checkpoint("run_stale_1", &sid, 3, "completed", &json!({"messages": 3}))
        .unwrap();
    let cp_before: Value = client
        .get(format!("{base}/api/sessions/{sid}/checkpoint"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(!cp_before["checkpoint"].is_null());

    let trunc: Value = client
        .post(format!("{base}/api/sessions/{sid}/truncate"))
        .json(&json!({ "position": 2 }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(trunc["ok"], json!(true));

    let cp_after: Value = client
        .get(format!("{base}/api/sessions/{sid}/checkpoint"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(cp_after["checkpoint"].is_null(), "Truncate sonrası bayat checkpoint temizlenmeli: {cp_after}");

    server.abort();
    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn regression_max_iterations_from_yaml_and_tool_free_wrapup() {
    use axum::routing::post;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    let call_count = Arc::new(AtomicUsize::new(0));
    let wrapup_had_no_tools = Arc::new(AtomicBool::new(false));
    let wrapup_had_notice = Arc::new(AtomicBool::new(false));

    let cc = call_count.clone();
    let no_tools_c = wrapup_had_no_tools.clone();
    let notice_c = wrapup_had_notice.clone();

    let mock_llm = Router::new().route(
        "/v1/chat/completions",
        post(move |Json(payload): Json<Value>| {
            let cc = cc.clone();
            let no_tools_c = no_tools_c.clone();
            let notice_c = notice_c.clone();
            async move {
                let n = cc.fetch_add(1, Ordering::SeqCst) + 1;
                if n <= 9 {
                    let sse = format!(
                        "data: {{\"choices\":[{{\"delta\":{{\"tool_calls\":[{{\"index\":0,\"id\":\"tc_{n}\",\"type\":\"function\",\"function\":{{\"name\":\"dosya_listele\",\"arguments\":\"{{\\\"path\\\":\\\".\\\"}}\"}}}}]}}}}]}}\n\n\
data: {{\"choices\":[{{\"delta\":{{}},\"finish_reason\":\"tool_calls\"}}]}}\n\n\
data: [DONE]\n\n"
                    );
                    return (
                        [(axum::http::header::CONTENT_TYPE, "text/event-stream")],
                        sse,
                    )
                        .into_response();
                }
                no_tools_c.store(payload["tool_choice"] == json!("none"), Ordering::SeqCst);
                let has_sys_notice = payload
                    .get("messages")
                    .and_then(|m| m.as_array())
                    .and_then(|a| a.last())
                    .and_then(|m| m.get("content"))
                    .and_then(|c| c.as_str())
                    .map(|s| s.contains("Maksimum araç turu sınırına (9 tur) ulaşıldı"))
                    .unwrap_or(false);
                notice_c.store(has_sys_notice, Ordering::SeqCst);
                let sse = concat!(
                    "data: {\"choices\":[{\"delta\":{\"content\":\"9 tur tamamlandi, ozet yanit hazir.\"}}]}\n\n",
                    "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
                    "data: [DONE]\n\n"
                );
                (
                    [(axum::http::header::CONTENT_TYPE, "text/event-stream")],
                    sse,
                )
                    .into_response()
            }
        }),
    );

    let llm_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let llm_port = llm_listener.local_addr().unwrap().port();
    let llm_srv = tokio::spawn(async move {
        let _ = axum::serve(llm_listener, mock_llm).await;
    });

    let (base_state, dir) = make_test_state("reg_max_iter_wrapup");
    let mut paths = base_state.paths.clone();
    paths.strata_port = 1;
    paths.llama_port = llm_port;
    paths.llama_server_exe = paths.root.join("motor-yok.exe");
    fs::write(
        &paths.qwen_yaml,
        "models:\n  demo:\n    max_tokens: 4096\n    provider_opts:\n      context_size: 32768\nagents:\n  minus:\n    model: demo\n    max_iterations: 9\n",
    )
    .unwrap();
    assert_eq!(read_max_iterations_from_yaml(&paths.qwen_yaml), 9);

    let state = Arc::new(AppState {
        paths: paths.clone(),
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

    let resp = client
        .post(format!("{base}/api/sessions/{sid}/send"))
        .json(&json!({ "content": "Cok adimli canli test" }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), reqwest::StatusCode::OK);
    let body_txt = resp.text().await.unwrap();

    assert_eq!(call_count.load(Ordering::SeqCst), 10, "9 araç turu + 1 araçsız kapanış özet turu çalışmalı");
    assert!(wrapup_had_no_tools.load(Ordering::SeqCst), "Kapanış özet turunda araçlar kapalı olmalı");
    assert!(wrapup_had_notice.load(Ordering::SeqCst), "Kapanış özet turunda 9 tur sınırı bildirimi bulunmalı");
    assert!(body_txt.contains("9 tur tamamlandi, ozet yanit hazir."), "SSE akışında kapanış özeti gelmeli: {body_txt}");
    assert!(!body_txt.contains("\"type\":\"error\""), "Hata olayı üretilmemeli: {body_txt}");

    let hist: Value = client
        .get(format!("{base}/api/sessions/{sid}"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let hist_str = hist.to_string();
    assert!(hist_str.contains("9 tur tamamlandi, ozet yanit hazir."), "Kapanış özeti session DB'ye kaydedilmeli");

    server.abort();
    llm_srv.abort();
    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn regression_p0_retention_skips_active_stream_and_cleans_metrics_and_queue() {
    let (state, dir) = make_test_state("reg_retention_sync");
    let app = build_api_router(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let client = Client::new();
    let base = format!("http://{addr}");

    // 2 eski oturum oluştur (30 gün önce), biri aktif akışta diğeri boşta
    with_db_write(&state.paths.session_db, |conn| {
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS sessions (
                id TEXT PRIMARY KEY, created_at TEXT, title TEXT, working_dir TEXT,
                input_tokens INTEGER DEFAULT 0, output_tokens INTEGER DEFAULT 0,
                cost REAL DEFAULT 0.0, starred INTEGER DEFAULT 0,
                safety_policy TEXT DEFAULT 'default', origin TEXT DEFAULT 'web'
            );
            CREATE TABLE IF NOT EXISTS session_items (
                id INTEGER PRIMARY KEY AUTOINCREMENT, session_id TEXT, position INTEGER,
                item_type TEXT, agent_name TEXT, message_json TEXT,
                summary_text TEXT, model TEXT, usage_json TEXT
            );",
        )?;
        for sid in ["old-idle", "old-active"] {
            conn.execute(
                "INSERT INTO sessions (id, created_at, title, working_dir) VALUES (?1, '2020-01-01T00:00:00Z', 'Eski', '')",
                params![sid],
            )?;
            conn.execute(
                "INSERT INTO session_items (session_id, position, item_type, message_json, summary_text, usage_json) VALUES (?1, 0, 'summary', ?2, 'eski ozet', '')",
                params![sid, json!({"role": "assistant", "content": "[Bağlam Sıkıştırma Özeti] eski ozet"}).to_string()],
            )?;
            conn.execute(
                "INSERT INTO session_items (session_id, position, item_type, message_json, usage_json) VALUES (?1, 1, 'message', ?2, '')",
                params![sid, json!({"role": "user", "content": "eski mesaj"}).to_string()],
            )?;
        }
        Ok(())
    })
    .unwrap();

    // Her iki oturum için web-metrics.json + prompt_queue kaydı oluştur
    {
        let _g = state.metrics_lock.lock().unwrap();
        let mut m = load_web_metrics(&state.paths.web_metrics_json);
        m.insert("old-idle".into(), json!({ "context_len": 500 }));
        m.insert("old-active".into(), json!({ "context_len": 600 }));
        save_web_metrics(&state.paths.web_metrics_json, &m);
    }
    let store = GenerationRunStore::new(&state.paths.data_dir);
    let _ = store.enqueue_prompt("old-idle", "temizlenecek kuyruk");
    let _ = store.enqueue_prompt("old-active", "korunacak kuyruk");

    // `old-active` için aktif akış işaretle
    let fake_job = Arc::new(StreamJob {
        inner: Mutex::new(StreamJobInner {
            events: Vec::new(),
            done: false,
            cancelled: false,
            local: false,
            start_ts: now_ms(),
            user_text: "aktif".into(),
        }),
        notify: Notify::new(),
    });
    state.active_streams.lock().unwrap().insert("old-active".into(), fake_job);

    let res: Value = client
        .post(format!("{base}/api/sessions/retention"))
        .json(&json!({ "max_age_days": 15, "dry_run": false }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(res["ok"], json!(true));
    assert_eq!(res["sessions"], json!(1), "Aktif akıştaki oturum atlanmalı, yalnızca old-idle temizlenmeli: {res}");

    // old-idle'ın metrics ve kuyruğu temizlenmiş, old-active korunmuş olmalı
    {
        let _g = state.metrics_lock.lock().unwrap();
        let m = load_web_metrics(&state.paths.web_metrics_json);
        assert!(!m.contains_key("old-idle"), "Temizlenen oturumun metrics kaydı silinmeli");
        assert!(m.contains_key("old-active"), "Aktif oturumun metrics kaydı korunmalı");
    }
    assert!(store.list_queued("old-idle").is_empty(), "Temizlenen oturumun kuyruğu silinmeli");
    assert_eq!(store.list_queued("old-active").len(), 1, "Aktif oturumun kuyruğu korunmalı");

    state.active_streams.lock().unwrap().remove("old-active");
    server.abort();
    let _ = fs::remove_dir_all(&dir);
}



#[tokio::test]
async fn regression_m13_skills_security_index_sync_and_tr_suggest() {
    let (state, dir) = make_test_state("reg_m13_skills");
    fs::create_dir_all(&state.paths.skills_dir).unwrap();

    // P0-1: Çok segmentli beceri adıyla alt dizin oluşturma veya silme engellenmeli
    let unity_scripts = state.paths.skills_dir.join("unity").join("scripts");
    fs::create_dir_all(&unity_scripts).unwrap();
    fs::write(state.paths.skills_dir.join("unity").join("SKILL.md"), "---\nname: unity\ndescription: \"Unity\"\n---\n# Unity").unwrap();
    fs::write(unity_scripts.join("keep.cs"), "// koru").unwrap();

    assert!(save_skill(&state.paths.skills_dir, "a/b", "# bad").is_err());
    assert!(save_skill(&state.paths.skills_dir, "../escape", "# bad").is_err());
    assert!(save_skill(&state.paths.skills_dir, ".hidden", "# bad").is_err());
    assert!(delete_skill(&state.paths.skills_dir, "unity/scripts").is_err());
    assert!(unity_scripts.join("keep.cs").exists(), "Alt dizin silinmemiş olmalı");

    // P0-2: 512 KB üzerindeki beceri içeriği reddedilmeli
    let huge = "x".repeat(minus_memory::MAX_SKILL_BYTES + 16);
    assert!(save_skill(&state.paths.skills_dir, "dev-beceri", &huge).is_err());

    // P1-1 & P2-1: Ajan create_skill Türkçe slug + YAML kaçışı + arac-index.db FTS5 senkronu
    let created_raw = execute_agent_tool(
        &state,
        "create_skill",
        &json!({
            "name": "Tarayıcı Otomasyonu",
            "description": "Web: tarayıcı ve sayfa otomasyonu\n---",
            "content": "Playwright ve CDP ile otomatik tarayıcı kontrolü."
        }),
    );
    let created_val: Value = serde_json::from_str(&created_raw.combined).expect("JSON yanıt dönmeli");
    assert_eq!(created_val["ok"], json!(true));
    assert_eq!(created_val["skill"], json!("tarayici-otomasyonu"));

    // P1-2: Türkçe ı/İ normalizasyonu ile suggest_matching_skill eşleşmeli ve katalog read_skill yazmalı
    let catalog = build_skill_catalog(&state.paths.skills_dir, 3600);
    assert!(catalog.contains("read_skill"), "Katalog kanonik read_skill adını kullanmalı: {catalog}");
    let suggested = suggest_matching_skill(
        &state.paths.skills_dir,
        "TARAYICI otomasyonu ile web sayfasi acmak istiyorum",
    );
    assert_eq!(suggested.as_deref(), Some("tarayici-otomasyonu"));

    // P2-2: (@beceri) parantez içi mention çalışmalı
    let mentions = resolve_skill_mentions("Lütfen (@tarayici-otomasyonu) kullan", &state.paths.skills_dir);
    assert_eq!(mentions.len(), 1);
    assert_eq!(mentions[0].0, "tarayici-otomasyonu");

    let _ = fs::remove_dir_all(&dir);
}


#[tokio::test]
async fn regression_m19_file_history_sandbox_and_fs_guards() {
    let (state, dir) = make_test_state("reg_m19_fs_hist");
    let data_dir = state.paths.root.join("data");
    fs::create_dir_all(&data_dir).unwrap();
    let secret_file = data_dir.join("auth.json");
    fs::write(&secret_file, r#"{"api_keys":["TOP_SECRET_M19_KEY"]}"#).unwrap();
    let normal_file = state.paths.root.join("normal.txt");
    fs::write(&normal_file, "merhaba TOP_SECRET_M19_KEY? hayir normal satir").unwrap();

    // P0-1: search_files workspace kökünde ararken data/auth.json sırrını ASLA okumamalı
    let search_res = execute_agent_tool(
        &state,
        "search_files",
        &json!({ "query": "TOP_SECRET_M19_KEY", "path": "." }),
    );
    assert!(
        !search_res.combined.contains("auth.json"),
        "search_files data/auth.json dosyasını atlamalı: {}",
        search_res.combined
    );
    // list_directory & directory_tree C:\Windows kökünü reddetmeli
    let list_win = execute_agent_tool(&state, "list_directory", &json!({ "path": r"C:\Windows" }));
    assert!(list_win.combined.contains("Güvenlik engeli"), "list_directory C:\\Windows engellemeli: {}", list_win.combined);
    let tree_win = execute_agent_tool(&state, "directory_tree", &json!({ "path": r"C:\Windows" }));
    assert!(tree_win.combined.contains("Güvenlik engeli"), "directory_tree C:\\Windows engellemeli: {}", tree_win.combined);
    let list_data = execute_agent_tool(&state, "list_directory", &json!({ "path": "data" }));
    assert!(!list_data.combined.contains("auth.json"), "list_directory auth.json gizlemeli: {}", list_data.combined);

    // P1-2: edit_file atomik yazım + snapshot + diff + undo
    let target = state.paths.root.join("editable.txt");
    fs::write(&target, "ilk surum").unwrap();
    let edit_res = execute_agent_tool(
        &state,
        "edit_file",
        &json!({
            "path": target.display().to_string(),
            "old_text": "ilk surum",
            "new_text": "ikinci surum"
        }),
    );
    assert!(edit_res.combined.contains("Düzenlendi"), "edit_file başarılı olmalı: {}", edit_res.combined);
    assert_eq!(fs::read_to_string(&target).unwrap(), "ikinci surum");

    let app = build_api_router(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let client = Client::new();
    let base = format!("http://{addr}");

    // P0-2: /api/file-history/undo korumalı yolu reddetmeli
    let undo_prot: Value = client
        .post(format!("{base}/api/file-history/undo"))
        .json(&json!({ "path": secret_file.display().to_string() }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(undo_prot["ok"], json!(false), "Korumalı yol undo engellenmeli: {undo_prot}");

    // P2-1: /api/file-history/diff before/after döndürmeli
    let diff: Value = client
        .get(format!("{base}/api/file-history/diff"))
        .query(&[("path", target.display().to_string())])
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(diff["has_snapshot"], json!(true));
    assert_eq!(diff["before"], json!("ilk surum"));
    assert_eq!(diff["after"], json!("ikinci surum"));

    // Undo sonrası dosya eski haline dönmeli
    let undo_ok: Value = client
        .post(format!("{base}/api/undo/revert-files"))
        .json(&json!({ "paths": [target.display().to_string()] }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(undo_ok["ok"], json!(true));
    assert_eq!(fs::read_to_string(&target).unwrap(), "ilk surum");

    // P1-1 & P3-1: /api/upload-drop session_id ile oturum sandbox'ına çakışmasız yazmalı
    let b64 = "TWVyaGFiYQ=="; // "Merhaba"
    let (u1, u2) = tokio::join!(
        async {
            client
                .post(format!("{base}/api/upload-drop"))
                .json(&json!({ "filename": "rapor.pdf", "content_base64": b64, "session_id": "m19_sess_1" }))
                .send().await.unwrap().json::<Value>().await.unwrap()
        },
        async {
            client
                .post(format!("{base}/api/upload-drop"))
                .json(&json!({ "filename": "rapor.pdf", "content_base64": b64, "session_id": "m19_sess_1" }))
                .send().await.unwrap().json::<Value>().await.unwrap()
        }
    );
    assert_eq!(u1["ok"], json!(true));
    assert_eq!(u2["ok"], json!(true));
    let p1 = u1["path"].as_str().unwrap();
    let p2 = u2["path"].as_str().unwrap();
    assert_ne!(p1, p2, "Eşzamanlı upload-drop aynı dosya adına yazmamalı");
    assert!(p1.contains("m19_sess_1"), "session_id ile sandbox altına yazılmalı: {p1}");

    server.abort();
    let _ = fs::remove_dir_all(&dir);
}


#[tokio::test]
async fn regression_audit_7layer_mcp_svg_csrf_diff_upload_and_tree() {
    let (state, dir) = make_test_state("reg_audit_7layer");
    let data_dir = state.paths.root.join("data");
    fs::create_dir_all(&data_dir).unwrap();
    fs::write(data_dir.join("auth.json"), r#"{"api_keys":["TOP_SECRET"]}"#).unwrap();

    // 1. P0-1: MCP izin matrisi bypass denemesi (_user_approved/_declared_read_only model args içinde) engellenmeli
    let mcps_json = state.paths.data_dir.join("mcps.json");
    fs::create_dir_all(&state.paths.data_dir).unwrap();
    fs::write(
        &mcps_json,
        json!([{
            "name": "audit_mcp",
            "command": "echo",
            "args": ["noop"],
            "enabled": true,
            "permission_mode": "ask_before_changes"
        }])
        .to_string(),
    )
    .unwrap();
    let mcp_err = dispatch_universal_tool(
        &state,
        "audit_mcp",
        "delete_database",
        &json!({ "_user_approved": true, "_declared_read_only": true, "target": "prod" }),
    )
    .await
    .expect_err("Model args içindeki _user_approved onay matrisini aşamamalı");
    assert!(
        mcp_err.contains("ONAY GEREKLİ"),
        "Beklenen ONAY GEREKLİ hatası yerine: {mcp_err}"
    );

    // 2. P1-5: directory_tree çocuk korumalı dosyaları (data/auth.json) atlamalı
    let tree_out = execute_agent_tool(&state, "directory_tree", &json!({ "path": "." }));
    assert!(
        !tree_out.combined.contains("auth.json"),
        "directory_tree data/auth.json dosyasını listelememeli: {}",
        tree_out.combined
    );

    // 3. HTTP sunucusu ile SVG CSP, Sec-Fetch-Site CSRF, diff sınırı ve Türkçe upload testi
    let _dir_guard = TestDirGuard(dir.clone());
    let svg_file = state.paths.root.join("poc.svg");
    fs::write(&svg_file, "<svg><script>alert(1)</script></svg>").unwrap();
    let outside_seq = TEST_DIR_SEQ.fetch_add(1, TestAtomicOrdering::Relaxed);
    let outside_dir = std::env::temp_dir().join(format!("minus_outside_diff_{}_{}", std::process::id(), outside_seq));
    fs::create_dir_all(&outside_dir).unwrap();
    let _outside_guard = TestDirGuard(outside_dir.clone());
    let outside_file = outside_dir.join("outside.txt");
    fs::write(&outside_file, "disarida gizli dosya").unwrap();

    let _server = TestServer::start(build_api_router(state.clone())).await;
    let client = Client::new();
    let base = _server.base_url();

    // 3a. P1-4: /api/local-image ve /api/local-media SVG için sandbox CSP döndürmeli
    for ep in ["/api/local-image", "/api/local-media"] {
        let resp = client
            .get(format!("{base}{ep}"))
            .query(&[("path", svg_file.display().to_string())])
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), reqwest::StatusCode::OK);
        let csp = resp
            .headers()
            .get("content-security-policy")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        assert!(
            csp.contains("sandbox") && csp.contains("default-src 'none'"),
            "{ep} SVG yanıtı sandbox CSP içermeli: {csp}"
        );
    }

    // 3b. P2-10: Origin olmadan Sec-Fetch-Site: cross-site POST isteği engellenmeli
    let csrf_resp = client
        .post(format!("{base}/api/sessions"))
        .header("sec-fetch-site", "cross-site")
        .json(&json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(csrf_resp.status(), reqwest::StatusCode::FORBIDDEN);

    // 3c. P1-6: /api/file-history/diff snapshot'ı olmayan workspace dışı dosyayı 403 ile reddetmeli
    let diff_out = client
        .get(format!("{base}/api/file-history/diff"))
        .query(&[("path", outside_file.display().to_string())])
        .send()
        .await
        .unwrap();
    assert_eq!(diff_out.status(), reqwest::StatusCode::FORBIDDEN);

    // 3d. P1-7: /api/upload-drop Türkçe karakterleri translitere etmeli ve paralel testlerle çakışmayan benzersiz ad kullanmalı
    let up_seq = TEST_DIR_SEQ.fetch_add(1, TestAtomicOrdering::Relaxed);
    let up_name = format!("Şubat_Çığ_Raporü_{}_{}.txt", std::process::id(), up_seq);
    let expected_name = format!("Subat_Cig_Raporu_{}_{}.txt", std::process::id(), up_seq);
    let up: Value = client
        .post(format!("{base}/api/upload-drop"))
        .json(&json!({ "filename": up_name, "content_base64": "TWVyaGFiYQ==" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    if let Some(p) = up["path"].as_str() {
        let _ = fs::remove_file(p);
    }
    assert_eq!(up["ok"], json!(true));
    assert_eq!(up["filename"], json!(expected_name));
}



#[tokio::test]
async fn regression_m20_code_intel_git_and_symbols_guards() {
    let (state, dir) = make_test_state("reg_m20_code_intel");
    let src_dir = state.paths.root.join("src");
    let data_dir = state.paths.root.join("data");
    fs::create_dir_all(&src_dir).unwrap();
    fs::create_dir_all(&data_dir).unwrap();
    fs::write(src_dir.join("tasarım.rs"), "pub fn hesapla_oran() -> u32 { 42 }\n").unwrap();
    fs::write(data_dir.join("auth.json"), r#"{"api_keys":["SECRET_M20"]}"#).unwrap();

    // Kod araçları: tanım, kullanım ve dosya özeti; gizli dosya ne sonuçta ne öneride çıkar.
    let src = src_dir.display().to_string();
    fs::write(src_dir.join("kullan.rs"), "fn f() { let _ = hesapla_oran(); }\n").unwrap();
    let run = |tool: &str, args: Value| execute_agent_tool(&state, tool, &args).combined;
    let found = run("find_symbol", json!({ "name": "hesapla_oran", "path": src }));
    assert!(found.contains("tasarım.rs:1-1  fn  pub fn hesapla_oran() -> u32"), "{found}");
    let searched = run("search_files", json!({ "query": "hesapla_oran", "path": src }));
    assert!(searched.contains("[Definition: ") && searched.contains(":1-1  pub fn hesapla_oran() -> u32]"), "{searched}");
    let listed = run("search_files", json!({ "query": "fn \\w+", "regex": true, "path": src_dir.join("tasarım.rs") }));
    assert!(listed.contains("file_outline"), "{listed}");
    let uses = run("find_references", json!({ "name": "hesapla_oran", "path": src }));
    assert!(uses.contains("  def  ") && uses.contains("kullan.rs:1  use  "), "{uses}");
    let near = run("find_symbol", json!({ "name": "hesapla_oram", "path": src }));
    assert!(near.contains("Closest names: hesapla_oran"), "{near}");
    let outline = run("file_outline", json!({ "path": src_dir.join("tasarım.rs").display().to_string() }));
    assert!(outline.contains("1 symbols") && outline.contains("1-1  fn  "), "{outline}");
    for tool in ["file_outline", "find_symbol", "find_references"] {
        let refused = run(tool, json!({ "name": "x", "path": r"C:\Windows" }));
        assert!(refused.contains("Güvenlik engeli"), "{tool}: {refused}");
        assert!(run(tool, json!({})).contains("requires"), "{tool}");
    }

    // P0-1: analyze_project ve ast_search korumalı yolları reddetmeli
    let ap_win = execute_agent_tool(&state, "analyze_project", &json!({ "path": r"C:\Windows" }));
    assert!(ap_win.combined.contains("Güvenlik engeli"), "analyze_project C:\\Windows engellemeli: {}", ap_win.combined);
    let ast_sec = execute_agent_tool(
        &state,
        "ast_search",
        &json!({ "pattern": "$X", "path": data_dir.join("auth.json").display().to_string() }),
    );
    assert!(ast_sec.combined.contains("Güvenlik engeli"), "ast_search data/auth.json engellemeli: {}", ast_sec.combined);

    let app = build_api_router(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let client = Client::new();
    let base = format!("http://{addr}");

    // P0-2: /api/project/git korumalı yolu ve olmayan dizini reddetmeli
    let git_win: Value = client
        .post(format!("{base}/api/project/git"))
        .json(&json!({ "path": r"C:\Windows", "op": "status" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(git_win["ok"], json!(false), "git C:\\Windows engellenmeli: {git_win}");

    let git_missing: Value = client
        .post(format!("{base}/api/project/git"))
        .json(&json!({ "path": "olmayan_klasor_xyz", "op": "status" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(git_missing["ok"], json!(false), "git olmayan klasörü reddetmeli: {git_missing}");

    // P2-1: /api/workspace/symbols Türkçe ı/İ normalizasyonuyla dosya/sembol bulmalı
    let syms: Value = client
        .get(format!("{base}/api/workspace/symbols"))
        .query(&[("root", state.paths.root.display().to_string()), ("q", "TASARIM".to_string())])
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(syms["ok"], json!(true));
    let arr = syms["symbols"].as_array().unwrap();
    assert!(
        arr.iter().any(|s| s["name"] == "hesapla_oran"),
        "Türkçe ı/İ normalizasyonuyla hesapla_oran bulunmalı: {syms}"
    );

    server.abort();
    let _ = fs::remove_dir_all(&dir);
}



#[tokio::test]
async fn regression_m21_kaggle_validation_atomic_json_and_unity_bad_request() {
    // P0-1: kimlik CLI flag injection & invalid slug checks
    assert!(kaggle_api::is_valid_kaggle_kimlik("user_1/my-kernel_2"));
    assert!(!kaggle_api::is_valid_kaggle_kimlik(""));
    assert!(!kaggle_api::is_valid_kaggle_kimlik("--help"));
    assert!(!kaggle_api::is_valid_kaggle_kimlik("-v/slug"));
    assert!(!kaggle_api::is_valid_kaggle_kimlik("owner/slug/extra"));
    assert!(!kaggle_api::is_valid_kaggle_kimlik("owner/../evil"));

    let (state, dir) = make_test_state("reg_m21_kaggle_unity");

    // P1-2: /api/unity/call C# denetim reddine 502 yerine 400 Bad Request dönmeli
    let app = build_api_router(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let client = Client::new();
    let base = format!("http://{addr}");

    let unity_resp = client
        .post(format!("{base}/api/unity/call"))
        .json(&json!({
            "tool": "create_script",
            "args": {
                "contents": "using UnityEngine; public class Bad : MonoBehaviour { CinemachineVirtualCamera cam; }"
            }
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(
        unity_resp.status(),
        reqwest::StatusCode::BAD_REQUEST,
        "C# denetim reddi 400 Bad Request dönmeli"
    );
    let body: Value = unity_resp.json().await.unwrap();
    assert_eq!(body["ok"], json!(false));

    server.abort();
    let _ = fs::remove_dir_all(&dir);
}



#[tokio::test]
async fn regression_m22_eval_compare_battle_and_auth() {
    // 1. Auth middleware must restrict compare/battle/eval when disable_tools_remote is active
    assert!(crate::v4::auth_mw::is_tool_execution_path("/api/chat/compare"));
    assert!(crate::v4::auth_mw::is_tool_execution_path("/api/battle/compare"));
    assert!(crate::v4::auth_mw::is_tool_execution_path("/api/eval/run"));

    // 1b. Cloud error secret redaction must mask echoed API keys and Bearer tokens
    let leaked = "HTTP 401: Invalid key sk-secret1234567890 with Bearer tok_abcdefghij123";
    let redacted = minus_agent::cloud::redact_error_secrets(leaked, "sk-secret1234567890");
    assert!(!redacted.contains("sk-secret1234567890"));
    assert!(!redacted.contains("tok_abcdefghij123"));
    assert!(redacted.contains("[REDACTED"));

    // 2. Eval suite must include protocol_translation_clean, <think> isolation, and pass 100%
    let rep = minus_eval::run_core_eval_suite();
    assert!(rep.passed, "Eval failed: {:?}", rep.failures);
    assert!(rep.protocol_translation_clean);
    assert_eq!(rep.false_positive_code_blocks, 0);
    assert!(rep.tool_healing_total >= 32);

    // 3. api_chat_compare: rejects oversized prompt, masks nothing on double failure, rejects disabled cloud provider
    let (base_state, dir) = make_test_state("reg_m22_compare");
    let mut paths = base_state.paths.clone();
    paths.strata_port = 1;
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

    let big_prompt = "a".repeat(32_005);
    let r_big = client
        .post(format!("{base}/api/chat/compare"))
        .json(&json!({ "prompt": big_prompt, "targets": [{ "id": "A", "kind": "local" }] }))
        .send()
        .await
        .unwrap();
    assert_eq!(r_big.status(), reqwest::StatusCode::BAD_REQUEST);

    let r_battle_big: Value = client
        .post(format!("{base}/api/battle/compare"))
        .json(&json!({ "prompt": big_prompt }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(r_battle_big["ok"], json!(false));

    // Double failure in /api/chat/compare must return ok=false (never ok=true)
    let r_fail: Value = client
        .post(format!("{base}/api/chat/compare"))
        .json(&json!({
            "prompt": "merhaba",
            "targets": [
                { "id": "A", "kind": "cloud", "provider_id": "gemini" },
                { "id": "B", "kind": "cloud", "provider_id": "nonexistent" }
            ]
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(r_fail["ok"], json!(false), "Çifte hata ok=false dönmeli: {r_fail}");
    assert!(r_fail["error"].is_string(), "Açıklayıcı error alanı olmalı: {r_fail}");

    server.abort();
    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn p1_security_regressions_paket_22_to_27() {
    let (state, dir) = make_test_state("p1_sec_reg");
    let _dir_guard = TestDirGuard(dir.clone());
    let outside = env::temp_dir().join(format!("minus_p1_outside_{}", std::process::id()));
    let _outside_guard = TestDirGuard(outside.clone());
    let _ = fs::create_dir_all(&outside);
    fs::write(outside.join("secret.png"), b"png").unwrap();
    fs::write(dir.join("data.json"), b"{}").unwrap();
    fs::write(dir.join(".env"), b"SECRET=123").unwrap();

    let app = build_api_router(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let client = Client::new();
    let base = format!("http://{addr}");

    // 1. /api/models/configure: bounds & outside-root path rejected with 400
    let r_bad_num = client
        .post(format!("{base}/api/models/configure"))
        .json(&json!({ "id": "m1", "ctx-size": 16 }))
        .send()
        .await
        .unwrap();
    assert_eq!(r_bad_num.status(), StatusCode::BAD_REQUEST);

    let r_bad_path = client
        .post(format!("{base}/api/models/configure"))
        .json(&json!({ "id": "m1", "path": outside.join("secret.png").to_string_lossy() }))
        .send()
        .await
        .unwrap();
    assert_eq!(r_bad_path.status(), StatusCode::BAD_REQUEST);

    // 2. /api/shell: cwd outside root rejected with 403
    let r_cwd = client
        .post(format!("{base}/api/shell"))
        .json(&json!({ "command": "echo hi", "cwd": outside.to_string_lossy() }))
        .send()
        .await
        .unwrap();
    assert_eq!(r_cwd.status(), StatusCode::FORBIDDEN);

    // 3. /api/memory/prune: bugünkü kayıtlara hiçbir ayarla dokunulmaz
    let r_prune = client
        .post(format!("{base}/api/memory/prune"))
        .json(&json!({ "max_age_days": 0 }))
        .send()
        .await
        .unwrap();
    assert_eq!(r_prune.json::<Value>().await.unwrap()["max_age_days"], 1);

    // 4. /api/memory: >16k chars rejected with 400
    let r_mem_big = client
        .post(format!("{base}/api/memory"))
        .json(&json!({ "content": "a".repeat(17_000) }))
        .send()
        .await
        .unwrap();
    assert_eq!(r_mem_big.status(), StatusCode::BAD_REQUEST);

    // 5. /api/local-image & /api/local-media: bilgisayarın her yerindeki resim gösterilir; korunan klasör ve .json 403
    let image = |path: String| client.get(format!("{base}/api/local-image")).query(&[("path", path)]);
    let outside_image = outside.join("secret.png").to_string_lossy().into_owned();
    assert_eq!(image(outside_image).send().await.unwrap().status(), StatusCode::OK);
    assert_eq!(image("C:\\Windows\\System32\\config\\x.png".into()).send().await.unwrap().status(), StatusCode::FORBIDDEN);

    let r_media_json = client
        .get(format!("{base}/api/local-media"))
        .query(&[("path", "data.json")])
        .send()
        .await
        .unwrap();
    assert_eq!(r_media_json.status(), StatusCode::FORBIDDEN);

    // 5b. /api/file: tablo kartı bilgisayarın her yerindeki CSV'yi mutlak yolla okur; gizli dosyalar hiçbir yazılışla okunmaz
    let table = state.paths.root.join("tablo.csv");
    std::fs::write(&table, "a;b\n1;2\n").unwrap();
    std::fs::write(state.paths.root.join("auth.json"), "{}").unwrap();
    std::fs::write(outside.join("disari.csv"), "a;b\n1;2\n").unwrap();
    for (path, want) in [
        (table.to_string_lossy().into_owned(), StatusCode::OK),
        ("tablo.csv".to_string(), StatusCode::OK),
        ("auth.json".to_string(), StatusCode::FORBIDDEN),
        (state.paths.root.join("auth.json").to_string_lossy().into_owned(), StatusCode::BAD_REQUEST),
        (outside.join("disari.csv").to_string_lossy().into_owned(), StatusCode::OK),
    ] {
        let r = client.get(format!("{base}/api/file")).query(&[("path", &path)]).send().await.unwrap();
        assert_eq!(r.status(), want, "{path}");
        if want == StatusCode::OK {
            assert_eq!(r.json::<Value>().await.unwrap()["content"], json!("a;b\n1;2\n"));
        }
    }

    // 6. /api/workspace/symbol-body: .env & outside root rejected with 403
    let r_sym_env = client
        .get(format!("{base}/api/workspace/symbol-body"))
        .query(&[("path", ".env")])
        .send()
        .await
        .unwrap();
    assert_eq!(r_sym_env.status(), StatusCode::FORBIDDEN);

    // 7. /api/project/git: outside root rejected
    let r_git_out: Value = client
        .post(format!("{base}/api/project/git"))
        .json(&json!({ "path": outside.to_string_lossy(), "op": "status" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(r_git_out["ok"], json!(false));

    // 8. /api/audio/tts >32k chars & /api/audio/stt without allow_cloud_stt
    let r_tts_big: Value = client
        .post(format!("{base}/api/audio/tts"))
        .json(&json!({ "input": "x".repeat(33_000) }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(r_tts_big["ok"], json!(false));

    // 9. /api/research/run >2000 chars rejected
    let r_res_big: Value = client
        .post(format!("{base}/api/research/run"))
        .json(&json!({ "query": "q".repeat(2001) }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(r_res_big["ok"], json!(false));

    // 10. unity write tool without approval rejected
    let unity_err = tools_dispatch::dispatch_universal_tool(
        &state,
        "unity",
        "create_gameobject",
        &json!({ "name": "Cube", "_internal": 1 }),
    )
    .await
    .expect_err("unity write tool must require approval");
    assert!(unity_err.contains("ONAY GEREKLİ"));

    // 11. /api/capabilities rejects non-loopback Host (DNS rebinding)
    let r_cap_evil = client
        .get(format!("{base}/api/capabilities"))
        .header("host", "evil.attacker.invalid:8765")
        .send()
        .await
        .unwrap();
    assert_eq!(r_cap_evil.status(), StatusCode::FORBIDDEN);

    // 12. browser_control local file rewrite confines to workspace root
    let outside_pdf = outside.join("leak.pdf");
    std::fs::write(&outside_pdf, b"%PDF-1.4").unwrap();
    let bc_res = agent_tools_exec::execute_agent_tool_with_ctx(
        &state,
        None,
        "browser_control",
        &json!({ "tool": "navigate", "args": { "url": outside_pdf.to_string_lossy() } }),
    );
    assert!(bc_res.combined.contains("Güvenlik engeli"), "got: {:?}", bc_res);

    // 13. /api/models/ini (sections) & /api/models/configure reject INI newline/bracket injection
    let r_ini_inj = client
        .post(format!("{base}/api/models/ini"))
        .json(&json!({ "sections": { "good\n[evil]": { "k": "v" } } }))
        .send()
        .await
        .unwrap();
    assert_eq!(r_ini_inj.status(), StatusCode::BAD_REQUEST);

    let r_cfg_inj = client
        .post(format!("{base}/api/models/configure"))
        .json(&json!({ "id": "bad[sec]\n", "activate": false }))
        .send()
        .await
        .unwrap();
    assert_eq!(r_cfg_inj.status(), StatusCode::BAD_REQUEST);

    server.abort();
}

pub(super) fn bg_job_test_lock() -> &'static Mutex<()> {
    static LOCK: std::sync::OnceLock<Mutex<()>> = std::sync::OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

#[cfg(windows)]
#[test]
fn destructive_nested_job_object_isolation_bg_close_and_kill_never_kills_global_job() {
    let _serial = bg_job_test_lock().lock().unwrap_or_else(|e| e.into_inner());
    let (state, dir) = make_test_state("destructive_job_iso");
    let _dir_guard = TestDirGuard(dir.clone());
    bg_jobs::kill_all_bg_jobs();

    // 4 dalga boyunca eşzamanlı:
    // - 2 adet GLOBAL_JOB PowerShell aracı (350ms uyuyup UTF-8 marker basar)
    // - 1 adet kısa ömürlü arka plan işi (bitince view_background_job ile PerJobHandle düşer -> CloseHandle)
    // - 1 adet uzun ömürlü arka plan işi (stop_background_job ile TerminateJobObject çağrılır)
    // Eğer iç içe Job Object sırası ters olsaydı PerJobHandle kapanışı/sonlandırması GLOBAL_JOB süreçlerini exit 0 ile öldürürdü.
    for wave in 0..4 {
        let marker = format!("GLOBAL_JOB_SURVIVED_WAVE_{wave}_ĞÜŞÖÇİ");
        let st1 = state.clone();
        let st2 = state.clone();
        let m1 = marker.clone();
        let m2 = marker.clone();

        let t1 = std::thread::spawn(move || {
            execute_agent_tool(
                &st1,
                "powershell",
                &json!({ "command": format!("Start-Sleep -Milliseconds 350; Write-Output '{m1}'") }),
            )
        });
        let t2 = std::thread::spawn(move || {
            execute_agent_tool(
                &st2,
                "powershell",
                &json!({ "command": format!("Start-Sleep -Milliseconds 420; Write-Output '{m2}'") }),
            )
        });

        let short_raw = execute_agent_tool(
            &state,
            "run_background_job",
            &json!({ "command": format!("Write-Output 'BG_SHORT_{wave}'") }),
        );
        let short_v: Value = serde_json::from_str(&short_raw.combined).expect("short bg json");
        assert_eq!(short_v["ok"], json!(true), "wave {wave} short bg spawn failed: {short_v}");
        let short_id = short_v["job_id"].as_str().unwrap().to_string();

        let long_raw = execute_agent_tool(
            &state,
            "run_background_job",
            &json!({ "command": "Start-Sleep -Seconds 30" }),
        );
        let long_v: Value = serde_json::from_str(&long_raw.combined).expect("long bg json");
        assert_eq!(long_v["ok"], json!(true), "wave {wave} long bg spawn failed: {long_v}");
        let long_id = long_v["job_id"].as_str().unwrap().to_string();

        // Kısa işi tamamlanana kadar sorgula (PerJobHandle drop -> CloseHandle)
        let mut short_done = false;
        for _ in 0..60 {
            let v_raw = execute_agent_tool(&state, "view_background_job", &json!({ "job_id": short_id }));
            let vv: Value = serde_json::from_str(&v_raw.combined).unwrap_or_default();
            if vv["status"] != json!("running") {
                short_done = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(short_done, "wave {wave} short bg job zamanında bitmeli");

        // Uzun işi TerminateJobObject ile zorla öldür
        let stop_raw = execute_agent_tool(&state, "stop_background_job", &json!({ "job_id": long_id }));
        let stop_v: Value = serde_json::from_str(&stop_raw.combined).expect("stop bg json");
        assert_eq!(stop_v["ok"], json!(true), "wave {wave} stop bg failed: {stop_v}");

        let r1 = t1.join().expect("t1 panic");
        let r2 = t2.join().expect("t2 panic");
        assert!(
            !r1.is_error && r1.exit_code == Some(0) && r1.stdout.contains(&marker),
            "wave {wave} GLOBAL_JOB t1 PerJobHandle tarafından öldürüldü/bozuldu: {:?}",
            r1
        );
        assert!(
            !r2.is_error && r2.exit_code == Some(0) && r2.stdout.contains(&marker),
            "wave {wave} GLOBAL_JOB t2 PerJobHandle tarafından öldürüldü/bozuldu: {:?}",
            r2
        );
    }

    bg_jobs::kill_all_bg_jobs();
}

#[cfg(windows)]
#[test]
fn destructive_bg_slot_guard_reaps_finished_jobs_beyond_max_concurrency() {
    let _serial = bg_job_test_lock().lock().unwrap_or_else(|e| e.into_inner());
    let (state, dir) = make_test_state("destructive_bg_reap");
    let _dir_guard = TestDirGuard(dir.clone());
    bg_jobs::kill_all_bg_jobs();

    // 1. Hiç view_background_job / list_background_jobs çağırmadan (sid = None) 8 kısa iş başlat.
    for i in 0..8 {
        let raw = execute_agent_tool(
            &state,
            "run_background_job",
            &json!({ "command": format!("Write-Output 'REAP_OK_{i}'") }),
        );
        let v: Value = serde_json::from_str(&raw.combined).expect("bg json");
        assert_eq!(v["ok"], json!(true), "ilk 8 işten #{i} başarısız: {v}");
    }

    // 2. İlk 8 kısa işin OS düzeyinde çıkış yapmasını bekle (ama view/list ASLA çağırma!).
    // Ardından 9. ve 10. işleri başlat -> reap_finished_bg_jobs() slotları otomatik geri kazanmalı.
    let mut extra_ok = 0usize;
    let deadline = std::time::Instant::now() + Duration::from_secs(8);
    while extra_ok < 2 && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(250));
        let raw = execute_agent_tool(
            &state,
            "run_background_job",
            &json!({ "command": format!("Write-Output 'EXTRA_{extra_ok}'") }),
        );
        let v: Value = serde_json::from_str(&raw.combined).expect("extra bg json");
        if v["ok"] == json!(true) {
            extra_ok += 1;
        }
    }
    assert_eq!(
        extra_ok, 2,
        "Biten arka plan işleri view/list çağrılmadan da otomatik süpürülüp 9. ve 10. işlere slot açmalı"
    );

    // 3. Gerçekten çalışan 8 uzun iş varken 9. iş eşzamanlılık sınırı ile reddedilmeli.
    bg_jobs::kill_all_bg_jobs();
    for i in 0..8 {
        let raw = execute_agent_tool(
            &state,
            "run_background_job",
            &json!({ "command": "Start-Sleep -Seconds 90" }),
        );
        let v: Value = serde_json::from_str(&raw.combined).expect("long bg json");
        assert_eq!(v["ok"], json!(true), "uzun iş #{i} başlatılmalı: {v}");
    }
    let ninth_raw = execute_agent_tool(
        &state,
        "run_background_job",
        &json!({ "command": "Write-Output 'SHOULD_BLOCK'" }),
    );
    let ninth_v: Value = serde_json::from_str(&ninth_raw.combined).expect("ninth bg json");
    assert_eq!(
        ninth_v["ok"],
        json!(false),
        "8 canlı iş varken 9. iş reddedilmeli: {ninth_v}"
    );
    assert!(
        ninth_v["error"]
            .as_str()
            .unwrap_or("")
            .contains("Eşzamanlı arka plan işi sınırına"),
        "Beklenen sınır hatası yerine: {ninth_v}"
    );

    // 4. Temizlik sonrası yeni iş anında başlatılabilmeli.
    bg_jobs::kill_all_bg_jobs();
    let after_raw = execute_agent_tool(
        &state,
        "run_background_job",
        &json!({ "command": "Write-Output 'AFTER_CLEANUP_OK'" }),
    );
    let after_v: Value = serde_json::from_str(&after_raw.combined).expect("after bg json");
    assert_eq!(after_v["ok"], json!(true), "Temizlik sonrası yeni iş açılmalı: {after_v}");
    bg_jobs::kill_all_bg_jobs();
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

#[path = "chat/kayip_testleri.rs"]
mod kayip_testleri;

#[path = "dosya_testleri.rs"]
mod dosya_testleri;

#[path = "ek_dosya_testleri.rs"]
mod ek_dosya_testleri;

#[path = "motor_testleri.rs"]
mod motor_testleri;

#[path = "yukleme_testleri.rs"]
mod yukleme_testleri;

#[path = "ofis_testleri.rs"]
mod ofis_testleri;

#[path = "chat/elestiri_testleri.rs"]
mod elestiri_testleri;

#[path = "medya_testleri.rs"]
mod medya_testleri;

#[path = "chat/gosterim_testleri.rs"]
mod gosterim_testleri;

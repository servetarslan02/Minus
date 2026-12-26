use super::*;
use std::collections::HashSet;

fn make_test_state(tag: &str) -> (Arc<AppState>, PathBuf) {
    let dir = env::temp_dir().join(format!(
        "minus_app_test_{}_{}_{}",
        tag,
        std::process::id(),
        now_ms()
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
    paths.logs_dir = dir.join("logs");

    let state = Arc::new(AppState {
        paths,
        http: Client::new(),
        metrics_lock: Mutex::new(()),
        supervisor: ProcessSupervisor::new(),
        agent_proc: Mutex::new(None),
        llama_proc: Mutex::new(None),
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
    assert!(!is_protected_windows_path(Path::new(r"C:\Users\serve\Minus\notes.txt")));
}

#[test]
fn tools_fs_blocks_traversal_and_supports_read_write_edit() {
    let (state, dir) = make_test_state("fs");

    let blocked = try_exec_fs_tool(
        &state,
        "dosya_yaz",
        &json!({ "path": r"C:\Users\..\Windows\jarvis_should_not_write.txt", "content": "x" }),
    )
    .expect("dosya_yaz sonuc donmeli");
    assert!(blocked.contains("Güvenlik engeli"), "Beklenmeyen sonuc: {blocked}");

    let wrote = try_exec_fs_tool(
        &state,
        "dosya_yaz",
        &json!({ "path": "ornek.txt", "content": "satir1\ntekrar\ntekrar\nsatir4\n" }),
    )
    .expect("dosya_yaz sonuc donmeli");
    assert!(wrote.contains("Yazıldı:"), "Beklenmeyen yazma sonucu: {wrote}");

    let ranged = try_exec_fs_tool(
        &state,
        "dosya_oku",
        &json!({ "path": "ornek.txt", "start_line": 2, "end_line": 3 }),
    )
    .expect("dosya_oku sonuc donmeli");
    assert!(ranged.contains("2: tekrar"));
    assert!(ranged.contains("3: tekrar"));
    assert!(!ranged.contains("satir1"));

    let ambig = try_exec_fs_tool(
        &state,
        "dosya_duzenle",
        &json!({ "path": "ornek.txt", "old_text": "tekrar", "new_text": "yeni" }),
    )
    .expect("dosya_duzenle sonuc donmeli");
    assert!(ambig.contains("2 kez geçti"), "Belirsizlik engeli beklendi: {ambig}");

    let edited = try_exec_fs_tool(
        &state,
        "dosya_duzenle",
        &json!({ "path": "ornek.txt", "old_text": "tekrar", "new_text": "yeni", "replace_all": true }),
    )
    .expect("dosya_duzenle sonuc donmeli");
    assert!(edited.contains("2 değişiklik"), "Beklenmeyen duzenleme sonucu: {edited}");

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
        "fetch_content",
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
        "jarvis",
        "qwen3",
        "İlk soru",
        &[],
        "İlk yanıt",
        "düşünme",
        10,
        20,
    );
    let loaded = load_recent_session_messages(&state.paths.session_db, "sess_1", 10);
    assert_eq!(loaded.len(), 2);
    assert_eq!(loaded[0]["role"], "user");
    assert_eq!(loaded[0]["content"], "İlk soru");
    assert_eq!(loaded[1]["role"], "assistant");
    assert_eq!(loaded[1]["content"], "İlk yanıt");
    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn router_ping_unique_sessions_and_shell_guard() {
    let (state, dir) = make_test_state("router");
    let app = build_api_router(state);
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

    let _ = client
        .post(format!("{base}/api/remote/config"))
        .json(&json!({ "disable_tools_remote": false }))
        .send()
        .await;

    server.abort();
    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn router_security_headers_and_origin_csrf_guard() {
    let (state, dir) = make_test_state("sec_csrf");
    let app = build_api_router(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let client = Client::new();
    let base = format!("http://{addr}");

    let ping_resp = client.get(format!("{base}/api/ping")).send().await.unwrap();
    assert_eq!(ping_resp.status(), reqwest::StatusCode::OK);
    assert!(
        ping_resp.headers().contains_key("content-security-policy"),
        "CSP başlığı her yanıtta eklenmeli"
    );
    assert_eq!(
        ping_resp
            .headers()
            .get("x-content-type-options")
            .and_then(|v| v.to_str().ok()),
        Some("nosniff")
    );

    // Kötü niyetli dış Origin ile POST isteği 403 ile engellenmeli
    let evil_origin = format!("https://{}", "attacker.invalid");
    let blocked = client
        .post(format!("{base}/api/sessions"))
        .header("Origin", evil_origin)
        .json(&json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(blocked.status(), reqwest::StatusCode::FORBIDDEN);

    // Loopback Origin ile POST isteği başarılı olmalı
    let ok_resp = client
        .post(format!("{base}/api/sessions"))
        .header("Origin", format!("http://127.0.0.1:{}", addr.port()))
        .json(&json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(ok_resp.status(), reqwest::StatusCode::OK);

    server.abort();
    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn router_local_image_preview_enforces_whitelist_and_serves_png() {
    let (state, dir) = make_test_state("local_img");
    let png_bytes: &[u8] = &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 0];
    fs::write(dir.join("sample.png"), png_bytes).unwrap();
    fs::write(dir.join("secret.txt"), b"gizli metin").unwrap();

    let app = build_api_router(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let client = Client::new();
    let base = format!("http://{addr}");

    // Geçerli PNG sunulmalı
    let ok = client
        .get(format!("{base}/api/local-image?path=sample.png"))
        .send()
        .await
        .unwrap();
    assert_eq!(ok.status(), reqwest::StatusCode::OK);
    assert_eq!(
        ok.headers().get("content-type").and_then(|v| v.to_str().ok()),
        Some("image/png")
    );
    assert_eq!(ok.bytes().await.unwrap().as_ref(), png_bytes);

    // Görsel olmayan uzantı engellenmeli (403)
    let forbidden = client
        .get(format!("{base}/api/local-image?path=secret.txt"))
        .send()
        .await
        .unwrap();
    assert_eq!(forbidden.status(), reqwest::StatusCode::FORBIDDEN);

    // Olmayan dosya 404, boş path 400 dönmeli
    let missing = client
        .get(format!("{base}/api/local-image?path=yok.png"))
        .send()
        .await
        .unwrap();
    assert_eq!(missing.status(), reqwest::StatusCode::NOT_FOUND);

    let empty = client
        .get(format!("{base}/api/local-image?path="))
        .send()
        .await
        .unwrap();
    assert_eq!(empty.status(), reqwest::StatusCode::BAD_REQUEST);

    server.abort();
    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn router_session_full_lifecycle_metrics_and_persistent_compaction() {
    let (state, dir) = make_test_state("sess_life");
    let state_ref = state.clone();
    let app = build_api_router(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let client = Client::new();
    let base = format!("http://{addr}");

    // 1. Oturum oluştur, adlandır ve yıldızla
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

    let renamed: Value = client
        .post(format!("{base}/api/sessions/{sid}/rename"))
        .json(&json!({ "title": "Strata Test Oturumu" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(renamed["ok"], json!(true));

    let starred: Value = client
        .post(format!("{base}/api/sessions/{sid}/star"))
        .json(&json!({ "starred": true }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(starred["ok"], json!(true));

    // 2. 6 tur mesaj kaydet + kalıcı context_len yaz
    for i in 1..=6 {
        save_direct_turn_to_session_db(
            &state_ref.paths.session_db,
            &sid,
            "jarvis",
            "qwen3",
            &format!("Soru {i}"),
            &[],
            &format!("Yanıt {i}"),
            "",
            100 * i,
            40 * i,
        );
    }
    persist_session_context_len(&state_ref, &sid, 24_680);

    // 3. Listede başlık, yıldız ve context_len doğru dönmeli
    let listed: Value = client
        .get(format!("{base}/api/sessions"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let found = listed["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == sid)
        .expect("Oturum listede bulunmalı");
    assert_eq!(found["title"], json!("Strata Test Oturumu"));
    assert_eq!(found["starred"], json!(1));
    assert_eq!(found["context_len"], json!(24_680));

    // 4. Kademe 2 kalıcı sıkıştırma: son 4 öğeyi koruyup öncekileri tek özetle değiştir
    let compacted_count = persist_compacted_summary_to_db(
        &state_ref.paths.session_db,
        &sid,
        "jarvis",
        "qwen3",
        4,
        "Önceki turların kalıcı özeti.",
    )
    .expect("Kalıcı sıkıştırma başarılı olmalı");
    assert!(compacted_count > 0, "En az bir eski mesaj sıkıştırılmalı");
    let loaded_after = load_recent_session_messages(&state_ref.paths.session_db, &sid, 20);
    assert_eq!(loaded_after.len(), 5, "1 özet + 4 son mesaj kalmalı");
    assert!(loaded_after[0]["content"]
        .as_str()
        .unwrap_or("")
        .contains("Önceki turların kalıcı özeti"));

    // 5. Oturumu sil
    let del: Value = client
        .delete(format!("{base}/api/sessions/{sid}"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(del["ok"], json!(true));

    server.abort();
    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn router_notes_skills_memory_todos_and_tools_schema_crud() {
    let (state, dir) = make_test_state("crud_all");
    // Memory DB tablosunu hazırla
    let _ = with_db_write(&state.paths.memory_db, |conn| {
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS memory_items (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                memory_type TEXT, category TEXT, content TEXT, normalized_content TEXT,
                keywords TEXT, importance REAL, confidence REAL, status TEXT,
                valid_from TEXT, created_at TEXT, updated_at TEXT
            );",
        )
    });

    let app = build_api_router(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let client = Client::new();
    let base = format!("http://{addr}");

    // Notlar CRUD
    let note_save: Value = client
        .post(format!("{base}/api/notes"))
        .json(&json!({ "name": "mimari", "content": "# Mimari\nRust + React" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(note_save["ok"], json!(true));
    let note_name = note_save["name"].as_str().unwrap();
    let note_get: Value = client
        .get(format!("{base}/api/notes/{note_name}"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(note_get["content"], json!("# Mimari\nRust + React"));

    // Beceriler (Skills) CRUD
    let sk_save: Value = client
        .post(format!("{base}/api/skills/test_beceri"))
        .json(&json!({ "content": "Test becerisi yönergesi" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(sk_save["ok"], json!(true));
    let sk_list: Value = client
        .get(format!("{base}/api/skills"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(sk_list["skills"]
        .as_array()
        .unwrap()
        .iter()
        .any(|s| s["name"] == "test_beceri"));
    let sk_del: Value = client
        .delete(format!("{base}/api/skills/test_beceri"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(sk_del["ok"], json!(true));

    // Hafıza (Memory) CRUD
    let mem_add: Value = client
        .post(format!("{base}/api/memory"))
        .json(&json!({ "content": "Kullanıcı Rust testlerini seviyor", "category": "tercih", "keywords": "rust,test", "importance": 0.9 }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(mem_add["ok"], json!(true));
    let mem_id = mem_add["id"].as_i64().unwrap();
    let mem_list: Value = client
        .get(format!("{base}/api/memory?q=rust"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(mem_list["items"].as_array().unwrap().len(), 1);
    let mem_del: Value = client
        .delete(format!("{base}/api/memory/{mem_id}"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(mem_del["ok"], json!(true));

    // Oturum bazlı Todo CRUD
    let todo_add: Value = client
        .post(format!("{base}/api/todos"))
        .json(&json!({ "session_id": "s_todo_1", "aciklama": "Entegrasyon testi ekle" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(todo_add["ok"], json!(true));
    let todo_id = todo_add["item"]["id"].as_str().unwrap().to_string();

    let todo_upd: Value = client
        .post(format!("{base}/api/todos/update"))
        .json(&json!({ "session_id": "s_todo_1", "id": todo_id, "durum": "bitti" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(todo_upd["ok"], json!(true));
    assert_eq!(todo_upd["durum"], json!("bitti"));

    let todo_del: Value = client
        .post(format!("{base}/api/todos/delete"))
        .json(&json!({ "session_id": "s_todo_1", "id": todo_id }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(todo_del["ok"], json!(true));

    // Araç Şeması (Tools Schema) doğrulaması: boş parametre 400 dönmeli, /api/tools listeyi dönmeli
    let schema_bad = client
        .get(format!("{base}/api/tools/schema"))
        .send()
        .await
        .unwrap();
    assert_eq!(schema_bad.status(), reqwest::StatusCode::BAD_REQUEST);
    let tools_list: Value = client
        .get(format!("{base}/api/tools"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(tools_list.is_object(), "/api/tools JSON nesnesi dönmeli");

    server.abort();
    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn router_strata_slots_live_monitor_fidelity_no_double_count() {
    // 1. Sahte Strata kontrol sunucusu (HTML meta token + /api/monitor)
    let mock_strata = Router::new()
        .route(
            "/",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "text/html")],
                    "<html><head><meta name=\"strata-token\" content=\"tok_live_42\"></head></html>",
                )
            }),
        )
        .route(
            "/api/monitor",
            get(|headers: axum::http::HeaderMap| async move {
                let tok = headers.get("x-strata-token").and_then(|v| v.to_str().ok());
                if tok != Some("tok_live_42") {
                    return (StatusCode::UNAUTHORIZED, Json(json!({ "error": "unauthorized" }))).into_response();
                }
                Json(json!({
                    "phase": "generating",
                    "queue": { "running": 1, "waiting": 0 },
                    "context": { "usedTokens": 18420, "maxTokens": 262144 },
                    "prompt": { "done": 18000, "total": 18000, "cached": 12500 },
                    "generation": { "done": 420 },
                    "outputTps": 64.5,
                    "promptTps": 1420.0,
                    "requests": [{
                        "id": "req-99",
                        "state": "done",
                        "durationMs": 6800,
                        "tokensIn": 18000,
                        "tokensOut": 420,
                        "cachedTokens": 12500,
                        "hitRate": 0.694,
                        "tps": 64.5,
                        "promptTps": 1420.0
                    }]
                }))
                .into_response()
            }),
        );
    let strata_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let strata_port = strata_listener.local_addr().unwrap().port();
    let strata_srv = tokio::spawn(async move {
        let _ = axum::serve(strata_listener, mock_strata).await;
    });

    // 2. AppState'i sahte Strata portuna yönlendir
    let (state, dir) = make_test_state("strata_slots");
    let mut paths = state.paths.clone();
    paths.strata_port = strata_port;
    paths.llama_port = 1; // kapalı port
    let state = Arc::new(AppState {
        paths,
        http: Client::new(),
        metrics_lock: Mutex::new(()),
        supervisor: ProcessSupervisor::new(),
        agent_proc: Mutex::new(None),
        llama_proc: Mutex::new(None),
        active_streams: Mutex::new(HashMap::new()),
        live_metrics: Mutex::new(LiveMetrics::default()),
    });

    let app = build_api_router(state);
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

    assert_eq!(slots["ok"], json!(true));
    assert_eq!(slots["backend"], json!("strata"));
    assert_eq!(slots["is_processing"], json!(true));
    assert_eq!(slots["phase"], json!("writing"));
    assert_eq!(slots["n_ctx"], json!(262144));
    // Kritik doğrulama: usedTokens (18420) üzerine generated (420) tekrar eklenmemeli!
    assert_eq!(slots["n_past"], json!(18420));
    assert_eq!(slots["n_prompt_tokens_cache"], json!(12500));
    assert_eq!(slots["n_decoded"], json!(420));
    assert_eq!(slots["strata_live"]["prompt_done"], json!(18000));
    assert_eq!(slots["strata_last"]["hit_rate"], json!(0.694));
    assert_eq!(slots["log_metrics"]["write_tps"], json!(64.5));

    server.abort();
    strata_srv.abort();
    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn router_send_message_streams_reasoning_answer_and_recovers_from_context_overflow() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let overflow_attempts = Arc::new(AtomicUsize::new(0));
    let attempts_clone = overflow_attempts.clone();

    let mock_llm = Router::new()
        .route(
            "/",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "text/html")],
                    "<html><head><meta name=\"strata-token\" content=\"tok_llm_1\"></head></html>",
                )
            }),
        )
        .route(
            "/api/monitor",
            get(|| async {
                Json(json!({
                    "phase": "idle",
                    "context": { "usedTokens": 1000, "maxTokens": 8192 },
                    "requests": []
                }))
            }),
        )
        .route(
            "/v1/chat/completions",
            post(move |Json(req): Json<Value>| {
                let attempts = attempts_clone.clone();
                async move {
                    let req_str = req.to_string();
                    if req_str.contains("TASMA_TESTI") {
                        let prev = attempts.fetch_add(1, Ordering::SeqCst);
                        if prev == 0 {
                            return (
                                StatusCode::BAD_REQUEST,
                                "request (9500 tokens) exceeds the available context size (8192 tokens)",
                            )
                                .into_response();
                        }
                        let sse = concat!(
                            "data: {\"choices\":[{\"delta\":{\"content\":\"Sıkıştırma sonrası başarıyla yanıtlandı.\"},\"finish_reason\":null}]}\n\n",
                            "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}],\"usage\":{\"prompt_tokens\":900,\"completion_tokens\":12,\"total_tokens\":912}}\n\n",
                            "data: [DONE]\n\n"
                        );
                        return (
                            [(header::CONTENT_TYPE, "text/event-stream")],
                            sse,
                        )
                            .into_response();
                    }

                    let sse = concat!(
                        "data: {\"choices\":[{\"delta\":{\"content\":\"<think>Adım adım analiz</think>Merhaba Minus!\"},\"finish_reason\":null}]}\n\n",
                        "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}],\"usage\":{\"prompt_tokens\":1200,\"completion_tokens\":25,\"total_tokens\":1225}}\n\n",
                        "data: [DONE]\n\n"
                    );
                    ([(header::CONTENT_TYPE, "text/event-stream")], sse).into_response()
                }
            }),
        );

    let llm_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let llm_port = llm_listener.local_addr().unwrap().port();
    let llm_srv = tokio::spawn(async move {
        let _ = axum::serve(llm_listener, mock_llm).await;
    });

    let (base_state, dir) = make_test_state("send_sse");
    let mut paths = base_state.paths.clone();
    paths.strata_port = llm_port;
    paths.llama_port = 1;
    let state = Arc::new(AppState {
        paths,
        http: Client::new(),
        metrics_lock: Mutex::new(()),
        supervisor: ProcessSupervisor::new(),
        agent_proc: Mutex::new(None),
        llama_proc: Mutex::new(None),
        active_streams: Mutex::new(HashMap::new()),
        live_metrics: Mutex::new(LiveMetrics::default()),
    });
    let state_ref = state.clone();

    let app = build_api_router(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let client = Client::new();
    let base = format!("http://{addr}");

    // Alt Test A: Normal akış (<think> + yanıt + usage + SQLite & context_len kalıcılığı)
    let s1: Value = client
        .post(format!("{base}/api/sessions"))
        .json(&json!({}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let sid1 = s1["id"].as_str().unwrap().to_string();

    let sse_body = client
        .post(format!("{base}/api/sessions/{sid1}/send"))
        .json(&json!({ "content": "Merhaba", "direct_llama": true }))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();

    assert!(sse_body.contains("\"type\":\"agent_meta\""), "agent_meta bekleniyordu: {sse_body}");
    assert!(sse_body.contains("\"type\":\"stream_started\""));
    assert!(sse_body.contains("\"type\":\"agent_choice_reasoning\"") && sse_body.contains("Adım adım analiz"));
    assert!(sse_body.contains("\"type\":\"agent_choice\"") && sse_body.contains("Merhaba Minus!"));
    assert!(sse_body.contains("\"type\":\"token_usage\"") && sse_body.contains("\"context_length\":1225"));
    assert!(sse_body.contains("\"type\":\"stream_stopped\""));
    assert!(sse_body.contains("data: [DONE]"));

    let saved_msgs = load_recent_session_messages(&state_ref.paths.session_db, &sid1, 10);
    assert_eq!(saved_msgs.len(), 2);
    assert_eq!(saved_msgs[1]["content"], json!("Merhaba Minus!"));
    let metrics_map = load_web_metrics(&state_ref.paths.web_metrics_json);
    assert_eq!(metrics_map[&sid1]["context_len"], json!(1225));

    // Alt Test B: Bağlam taşması (HTTP 400) -> otomatik sıkıştırma ve 1x yeniden deneme
    let s2: Value = client
        .post(format!("{base}/api/sessions"))
        .json(&json!({}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let sid2 = s2["id"].as_str().unwrap().to_string();
    for i in 0..4 {
        save_direct_turn_to_session_db(
            &state_ref.paths.session_db,
            &sid2,
            "jarvis",
            "qwen3",
            &format!("Eski uzun soru {i}: {}", "veri ".repeat(200)),
            &[],
            &format!("Eski uzun yanıt {i}: {}", "cevap ".repeat(200)),
            "",
            500,
            500,
        );
    }

    let overflow_sse = client
        .post(format!("{base}/api/sessions/{sid2}/send"))
        .json(&json!({ "content": "TASMA_TESTI devam et", "direct_llama": true }))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();

    assert_eq!(overflow_attempts.load(Ordering::SeqCst), 2, "Overflow sonrası otomatik 2. deneme yapılmalı");
    assert!(
        overflow_sse.contains("\"type\":\"context_compacted\"") && overflow_sse.contains("\"reason\":\"overflow_retry\""),
        "overflow_retry olayı yayınlanmalı: {overflow_sse}"
    );
    assert!(
        overflow_sse.contains("Sıkıştırma sonrası başarıyla yanıtlandı."),
        "İkinci denemedeki yanıt kullanıcıya ulaşmalı: {overflow_sse}"
    );

    server.abort();
    llm_srv.abort();
    let _ = fs::remove_dir_all(&dir);
}

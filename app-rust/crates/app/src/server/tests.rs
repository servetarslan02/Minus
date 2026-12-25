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
                output_tokens INTEGER DEFAULT 0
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

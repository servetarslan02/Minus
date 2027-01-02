//! Model, motor ve bulut sınamaları.

use super::*;

#[tokio::test]
pub(super) async fn real_strata_native_instances_discovery_and_malformed_monitor_chaos() {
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
pub(super) fn compute_strata_context_fill_matches_strata_app_js_exactly() {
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
pub(super) async fn full_context_is_summarized_by_the_model_and_survives_reload() {
    let (events, requests, history) = send_into_long_chat("compact_auto", 24, false).await;
    assert_compacted(&events, &requests, &history, "auto");
}

/// Motorun diske yazdığı sohbet, yeniden açılan Minus aynı metni gönderirse işe yarar; ilk farklı karakterden
/// sonrası yeniden okunur.
#[tokio::test]
pub(super) async fn restarted_app_sends_the_same_text_the_engine_kept() {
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
pub(super) async fn a_model_that_only_thinks_is_asked_once_for_its_answer() {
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

#[tokio::test]
pub(super) async fn overflow_reported_by_the_engine_compacts_and_retries() {
    let (events, requests, history) = send_into_long_chat("compact_overflow", 9, true).await;
    assert_compacted(&events, &requests, &history, "overflow_retry");
    assert!(!events.contains("\"type\":\"error\""), "{events}");
}

#[tokio::test]
pub(super) async fn regression_p0_retention_skips_active_stream_and_cleans_metrics_and_queue() {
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

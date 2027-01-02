//! Sohbet, oturum ve akış sınamaları.

use super::*;

#[test]
pub(super) fn extract_message_content_text_and_sqlite_roundtrip() {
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
pub(super) async fn router_ping_unique_sessions_and_shell_guard() {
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
pub(super) async fn real_concurrency_mid_stream_stop_reattach_and_double_send_race() {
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
pub(super) async fn real_session_truncate_regenerate_and_manual_compact_endpoints() {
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

#[tokio::test]
pub(super) async fn stopping_during_the_summary_leaves_the_history_untouched() {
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

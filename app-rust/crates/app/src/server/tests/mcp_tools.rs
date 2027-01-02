//! MCP, araç ve tarayıcı sınamaları.

use super::*;

#[test]
pub(super) fn agent_tools_exec_blocks_self_kill() {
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
pub(super) async fn dispatch_universal_tool_fetch_content_blocks_non_http() {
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

#[tokio::test]
pub(super) async fn a_model_without_eyes_finishes_the_turn_after_a_tool_image_is_refused() {
    let chat = LongChat::with_engine("kor-motor", 0, blind_engine().await).await;
    review_off(&chat.state);
    let path = chat.dir.join("resim.png");
    image::RgbImage::from_pixel(32, 32, image::Rgb([9, 9, 200])).save(&path).unwrap();
    let reply = chat.send(&format!("YOL={} dosyasına bak", path.display())).await;
    assert!(chat.requests().iter().any(|r| r["messages"].to_string().contains("image_url")), "{reply}");
    assert!(reply.contains("yazıyla sürdürdüm") && !reply.contains("\"type\":\"error\""), "{reply}");
}

#[tokio::test]
pub(super) async fn old_tool_output_is_pruned_before_a_summary_and_stays_pruned_after_restart() {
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
pub(super) async fn a_shortened_text_sent_back_reaches_no_tool() {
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
pub(super) async fn real_mcp_crud_and_unknown_server_error_handling() {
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

#[tokio::test]
pub(super) async fn disabled_mcp_is_blocked_in_dispatch_and_list_and_args_extract_works() {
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
pub(super) async fn disabled_mcp_blocks_builtin_fallback_and_pool_http_endpoints_survive_hammer() {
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
pub(super) async fn cloud_providers_crud_masking_and_anthropic_full_tool_loop_parity() {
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
        minus_agent::cloud::mutate_cloud_providers(&state.paths.data_dir, |list| { *list = raw; Ok(()) }).unwrap();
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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
pub(super) async fn tool_contract_is_english_only() {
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

#[tokio::test]
pub(super) async fn regression_max_iterations_from_yaml_and_tool_free_wrapup() {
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

/// Tek kaynaktaki her araç adı modele sunulan şemada ya da katalogda vardır.
#[test]
fn every_tool_name_is_offered_to_the_model() {
    let schema = builtin_agent_tools_schema().to_string();
    let catalog = include_str!("../agent/tool_catalog.rs");
    for name in minus_core::tool_names::ALL {
        let offered = schema.contains(&format!("\"name\":\"{name}\"")) || catalog.contains(&format!("tool::{}", name.to_uppercase()));
        assert!(offered, "{name} şemada yok");
    }
}

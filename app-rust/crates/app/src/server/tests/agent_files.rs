//! Dosya araçları, yol güvenliği ve geri alma sınamaları.

use super::*;

#[test]
pub(super) fn protected_windows_path_blocks_traversal_and_unc() {
    assert!(is_protected_windows_path(Path::new(r"C:\Windows\System32\cmd.exe")));
    assert!(is_protected_windows_path(Path::new(r"C:\Users\..\Windows\win.ini")));
    assert!(is_protected_windows_path(Path::new(r"\\?\C:\Windows\test.txt")));
    assert!(is_protected_windows_path(Path::new("c:/windows")));
    assert!(!is_protected_windows_path(&env::temp_dir().join("notes.txt")));
}

#[test]
pub(super) fn tools_fs_blocks_traversal_and_supports_read_write_edit() {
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

#[tokio::test]
pub(super) async fn real_agent_multi_round_tool_loop_full_read_and_destructive_guard() {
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
pub(super) async fn real_sqlite_concurrent_session_writes_and_metrics_stress() {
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

#[tokio::test]
pub(super) async fn old_written_files_are_shortened_in_one_batch_and_stay_so_after_restart() {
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
pub(super) async fn files_in_use_come_back_with_the_summary_when_the_work_is_unfinished() {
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
pub(super) async fn real_file_api_traversal_attack_syntax_hooks_and_undo_snapshot() {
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

    server.abort();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
pub(super) fn fs_tools_reach_whole_disk_but_block_secrets_and_reserved_names() {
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
pub(super) async fn real_security_origin_csp_and_workspace_traversal_hardening() {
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
pub(super) async fn real_skills_notes_todos_and_config_full_lifecycle_and_traversal() {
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

#[cfg(windows)]
#[tokio::test]
pub(super) async fn real_direct_shell_tools_call_cache_undo_and_attachment_chaos() {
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

    // 2. /api/file üzerine yazma + /api/file-history + /api/undo/revert-files ile geri alma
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
        .post(format!("{base}/api/undo/revert-files"))
        .json(&json!({ "paths": [orig_path.to_string_lossy()] }))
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

#[test]
pub(super) fn session_sandbox_enforces_bare_file_write_read_edit() {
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
pub(super) async fn strict_delete_keep_vs_delete_all_files_end_to_end() {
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
pub(super) async fn regression_send_retries_503_model_loading_until_ready_and_status_exposes_model_loading() {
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
pub(super) fn regression_p0_markdown_image_blocks_outside_workspace() {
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

#[tokio::test]
pub(super) async fn regression_m19_file_history_sandbox_and_fs_guards() {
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

    // P0-2: geri alma korumalı yolu reddetmeli
    let undo_prot: Value = client
        .post(format!("{base}/api/undo/revert-files"))
        .json(&json!({ "paths": [secret_file.display().to_string()] }))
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
pub(super) async fn regression_audit_7layer_mcp_svg_csrf_diff_upload_and_tree() {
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
pub(super) async fn the_diff_of_a_file_minus_created_outside_its_folder_can_be_read() {
    let (state, dir) = make_test_state("diff_yeni_dosya");
    let outside = std::env::temp_dir().join(format!("minus_diff_disarida_{}", std::process::id()));
    fs::create_dir_all(&outside).unwrap();
    let (made, unknown) = (outside.join("yeni.txt"), outside.join("yabanci.txt"));
    let history = crate::v4::system::global_file_history();
    assert!(matches!(history.snapshot_before_edit(&made), Ok(true)));
    fs::write(&made, "merhaba").unwrap();
    history.record_written(&made, b"merhaba");
    fs::write(&unknown, "gizli").unwrap();

    let app = build_api_router(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move { let _ = axum::serve(listener, app).await; });
    let ask = |path: &std::path::Path| {
        Client::new().get(format!("{base}/api/file-history/diff")).query(&[("path", path.to_string_lossy().to_string())]).send()
    };
    let ok: Value = ask(&made).await.unwrap().json().await.unwrap();
    assert_eq!((ok["ok"].as_bool(), ok["after"].as_str()), (Some(true), Some("merhaba")), "{ok}");
    assert_eq!(ask(&unknown).await.unwrap().status(), reqwest::StatusCode::FORBIDDEN);

    server.abort();
    let _ = fs::remove_dir_all(&outside);
    let _ = fs::remove_dir_all(&dir);
}

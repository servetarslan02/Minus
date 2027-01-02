//! Güvenlik ve gerileme sınamaları.

use super::*;

#[tokio::test]
pub(super) async fn destructive_chat_and_sessions_full_api_audit() {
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
pub(super) async fn destructive_compact_full_lifecycle_and_edge_cases() {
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
pub(super) async fn regression_send_waits_for_compaction_and_queued_messages_survive_compact() {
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
pub(super) async fn regression_p0_queue_delete_idor_and_p1_atomic_pop() {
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
pub(super) async fn regression_p2_truncate_clears_checkpoints_and_fork_preserves_calibration() {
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
pub(super) async fn regression_m20_code_intel_git_and_symbols_guards() {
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
pub(super) async fn regression_m22_compare_and_auth() {
    // 1. Auth middleware must restrict compare when disable_tools_remote is active
    assert!(crate::v4::auth_mw::is_tool_execution_path("/api/chat/compare"));

    // 1b. Cloud error secret redaction must mask echoed API keys and Bearer tokens
    let leaked = "HTTP 401: Invalid key sk-secret1234567890 with Bearer tok_abcdefghij123";
    let redacted = minus_agent::cloud::redact_error_secrets(leaked, "sk-secret1234567890");
    assert!(!redacted.contains("sk-secret1234567890"));
    assert!(!redacted.contains("tok_abcdefghij123"));
    assert!(redacted.contains("[REDACTED"));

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
pub(super) async fn p1_security_regressions_paket_22_to_27() {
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

    // 8. /api/audio/tts çok uzun metni geri çevirir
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

    // 13. /api/models/configure reject INI newline/bracket injection
    let r_cfg_inj = client
        .post(format!("{base}/api/models/configure"))
        .json(&json!({ "id": "bad[sec]\n", "activate": false }))
        .send()
        .await
        .unwrap();
    assert_eq!(r_cfg_inj.status(), StatusCode::BAD_REQUEST);

    server.abort();
}

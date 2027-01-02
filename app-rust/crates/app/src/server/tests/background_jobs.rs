//! Arka plan işleri ve zamanlama sınamaları.

use super::*;

#[cfg(windows)]
#[test]
pub(super) fn real_background_job_lifecycle_live_stdout_and_kill() {
    let _serial = bg_job_test_lock().locked();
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
pub(super) async fn real_scheduled_tasks_queue_checkpoint_and_maintenance_full_cycle() {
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
pub(super) async fn real_kaggle_startup_notification_full_http_pipeline() {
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
pub(super) async fn regression_m21_kaggle_validation_atomic_json_and_unity_bad_request() {
    // P0-1: kimlik CLI flag injection & invalid slug checks
    assert!(kaggle_api::is_valid_kaggle_kimlik("user_1/my-kernel_2"));
    assert!(!kaggle_api::is_valid_kaggle_kimlik(""));
    assert!(!kaggle_api::is_valid_kaggle_kimlik("--help"));
    assert!(!kaggle_api::is_valid_kaggle_kimlik("-v/slug"));
    assert!(!kaggle_api::is_valid_kaggle_kimlik("owner/slug/extra"));
    assert!(!kaggle_api::is_valid_kaggle_kimlik("owner/../evil"));

    let (state, dir) = make_test_state("reg_m21_kaggle_unity");

    // Unity'ye giden hatalı C# sunucuya hiç ulaşmadan reddedilir.
    let args = json!({ "contents": "using UnityEngine; public class Bad : MonoBehaviour { CinemachineVirtualCamera cam; }" });
    let refused = mcp_call::invoke(&state, "unity", "create_script", &args).await.unwrap_err();
    assert!(refused.starts_with("KOD DENETIMI"), "{refused}");
    let _ = fs::remove_dir_all(&dir);
}

#[cfg(windows)]
#[test]
pub(super) fn destructive_nested_job_object_isolation_bg_close_and_kill_never_kills_global_job() {
    let _serial = bg_job_test_lock().locked();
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
pub(super) fn destructive_bg_slot_guard_reaps_finished_jobs_beyond_max_concurrency() {
    let _serial = bg_job_test_lock().locked();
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

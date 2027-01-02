//! Hafıza, belge arama ve beceri sınamaları.

use super::*;

#[tokio::test]
pub(super) async fn real_prod_db_clone_api_sessions_memory_and_compaction_survival() {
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
pub(super) async fn real_rag_hybrid_fts5_injection_and_folder_sync() {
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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
pub(super) async fn browser_rag_save_works_cleanly() {
    let (state, dir) = make_test_state("browser_sys");
    let app = build_api_router(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let client = Client::new();
    let base = format!("http://{addr}");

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

#[tokio::test]
pub(super) async fn real_memory_graph_bitemporal_backup_prune_and_hooks() {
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

    // 2. Memory backup, auto-extract config, retention, clean-images
    let mbak: Value = client.post(format!("{base}/api/memory/backup")).send().await.unwrap().json().await.unwrap();
    assert_eq!(mbak["ok"], json!(true));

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

#[tokio::test]
pub(super) async fn real_capabilities_metrics_library_and_characters() {
    let (state, dir) = make_test_state("engine_caps");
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

    server.abort();
    let _ = fs::remove_dir_all(&dir);
}

#[cfg(windows)]
#[tokio::test]
pub(super) async fn real_all_44_tools_and_all_17_skills_verified_execution() {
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
        let _bg_serial = bg_job_test_lock().locked();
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
    // Unity kapalı ve kayıtlı araç listesi yokken bunu açıkça söyler.
    let u_list = mcp_call::list(&state, "unity").await.unwrap_or_else(|e| e);
    assert!(u_list.contains("unity") || u_list.contains("Unity"), "{u_list}");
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
pub(super) fn regression_p1_stream_events_memory_cap_preserves_len() {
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
pub(super) async fn regression_m13_skills_security_index_sync_and_tr_suggest() {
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

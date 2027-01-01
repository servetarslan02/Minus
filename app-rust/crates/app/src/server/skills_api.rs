use super::*;
pub(super) async fn api_skills(
    State(state): State<Arc<AppState>>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let compact = matches!(
        q.get("compact").or_else(|| q.get("meta_only")).map(String::as_str),
        Some("1" | "true" | "yes")
    );
    let dir = state.paths.skills_dir.clone();
    match tokio::task::spawn_blocking(move || {
        let mut list = list_skills(&dir);
        if compact {
            for item in &mut list {
                if let Some(obj) = item.as_object_mut() {
                    obj.remove("content");
                }
            }
        }
        let skipped: Vec<Value> =
            minus_memory::skipped_skills(&dir).into_iter().map(|(name, reason)| json!({ "name": name, "reason": reason })).collect();
        json!({ "skills": list, "skipped": skipped })
    })
    .await
    {
        Ok(body) => Json(body).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": format!("Beceri listeleme görevi başarısız: {e}") })),
        )
            .into_response(),
    }
}

pub(super) async fn api_save_skill(
    State(state): State<Arc<AppState>>,
    AxumPath(name): AxumPath<String>,
    Json(body): Json<Value>,
) -> Response {
    let content = body
        .get("content")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let state_bg = state.clone();
    let name_bg = name.clone();
    match tokio::task::spawn_blocking(move || {
        save_skill(&state_bg.paths.skills_dir, &name_bg, &content)?;
        let clean = name_bg.trim();
        let skill_md = state_bg.paths.skills_dir.join(clean).join("SKILL.md");
        let index_synced = match minus_memory::upsert_skill_index(
            &state_bg.paths.arac_index_db,
            clean,
            &skill_md,
            &content,
        ) {
            Ok(()) => true,
            Err(e) => {
                eprintln!("[minus] skill index upsert hatası ({clean}): {e}");
                false
            }
        };
        let cache_db = tool_cache_db_path(&state_bg);
        let _ = tool_cache::invalidate_ns(&cache_db, "api_skills");
        let _ = tool_cache::invalidate_ns(&cache_db, "agent_tools");
        Ok::<bool, String>(index_synced)
    })
    .await
    {
        Ok(Ok(index_synced)) => {
            Json(json!({ "ok": true, "name": name.trim(), "index_synced": index_synced })).into_response()
        }
        Ok(Err(e)) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": format!("Beceri kaydetme görevi başarısız: {e}") })),
        )
            .into_response(),
    }
}

pub(super) async fn api_delete_skill(
    State(state): State<Arc<AppState>>,
    AxumPath(name): AxumPath<String>,
) -> Response {
    let state_bg = state.clone();
    let name_bg = name.clone();
    match tokio::task::spawn_blocking(move || {
        let deleted = delete_skill(&state_bg.paths.skills_dir, &name_bg)
            .map_err(|e| e.to_string())?;
        if !deleted {
            return Ok::<Option<bool>, String>(None);
        }
        let clean = name_bg.trim();
        let index_synced = match minus_memory::delete_skill_index(&state_bg.paths.arac_index_db, clean) {
            Ok(()) => true,
            Err(e) => {
                eprintln!("[minus] skill index silme hatası ({clean}): {e}");
                false
            }
        };
        let cache_db = tool_cache_db_path(&state_bg);
        let _ = tool_cache::invalidate_ns(&cache_db, "api_skills");
        let _ = tool_cache::invalidate_ns(&cache_db, "agent_tools");
        Ok(Some(index_synced))
    })
    .await
    {
        Ok(Ok(Some(index_synced))) => {
            Json(json!({ "ok": true, "deleted": name.trim(), "index_synced": index_synced })).into_response()
        }
        Ok(Ok(None)) => (StatusCode::NOT_FOUND, Json(json!({ "error": "Bulunamadı" }))).into_response(),
        Ok(Err(e)) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": format!("Beceri silme görevi başarısız: {e}") })),
        )
            .into_response(),
    }
}

#[cfg(test)]
mod skills_api_live_e2e_tests {
    use super::*;

    #[tokio::test]
    async fn live_http_skills_crud_compact_and_ntfs_junction_rejection() {
        let tmp = std::env::temp_dir().join(format!("minus_m13_live_e2e_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let skills_dir = tmp.join("data").join("beceriler");
        let outside_dir = tmp.join("outside_secret");
        fs::create_dir_all(&skills_dir).unwrap();
        fs::create_dir_all(&outside_dir).unwrap();
        fs::write(
            outside_dir.join("SKILL.md"),
            "---\nname: dis-link\ndescription: \"GIZLI DIS DOSYA\"\n---\n# TOP_SECRET\n",
        )
        .unwrap();

        // Gerçek Windows NTFS directory junction oluştur (admin yetkisi gerektirmez)
        #[cfg(windows)]
        {
            let junction_path = skills_dir.join("dis-link");
            let status = std::process::Command::new("cmd")
                .args([
                    "/C",
                    "mklink",
                    "/J",
                    &junction_path.to_string_lossy(),
                    &outside_dir.to_string_lossy(),
                ])
                .output();
            assert!(status.is_ok(), "mklink /J çalıştırılabilmeli");
        }

        let mut paths = AppPaths::from_env();
        paths.root = tmp.clone();
        paths.data_dir = tmp.join("data");
        paths.skills_dir = skills_dir.clone();
        paths.arac_index_db = tmp.join("data").join("arac-index.db");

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
        let srv = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let client = Client::new();
        let base = format!("{}://{addr}", "http");

        // 1. POST /api/skills/canli-test -> 200 OK, index_synced: true
        let body_md = "---\nname: canli-test\ndescription: \"Canlı HTTP test becerisi\"\n---\n# İçerik\nDetaylı gövde";
        let post_res: Value = client
            .post(format!("{base}/api/skills/canli-test"))
            .json(&json!({ "content": body_md }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(post_res["ok"], json!(true));
        assert_eq!(post_res["index_synced"], json!(true));

        // 2. GET /api/skills -> junction ('dis-link') KESİNLİKLE sızmamalı, 'canli-test' tam içerikle dönmeli
        let full_res: Value = client
            .get(format!("{base}/api/skills"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let full_arr = full_res["skills"].as_array().unwrap();
        assert_eq!(full_arr.len(), 1, "NTFS junction sızmamalı: {full_arr:?}");
        assert_eq!(full_arr[0]["name"], json!("canli-test"));
        assert!(full_arr[0]["content"].as_str().unwrap().contains("Detaylı gövde"));

        // 3. GET /api/skills?compact=1 -> content alanı çıkarılmış olmalı
        let compact_res: Value = client
            .get(format!("{base}/api/skills?compact=1"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let compact_arr = compact_res["skills"].as_array().unwrap();
        assert_eq!(compact_arr.len(), 1);
        assert!(compact_arr[0].get("content").is_none(), "compact=1 content dönmemeli");
        assert_eq!(compact_arr[0]["description"], json!("Canlı HTTP test becerisi"));

        // 4. Junction üzerinden @mention ve katalog okunamamalı
        assert!(resolve_skill_mentions("@dis-link ile bak", &skills_dir).is_empty());
        assert!(!build_skill_catalog(&skills_dir, 6000).contains("dis-link"));

        // 5. DELETE /api/skills/canli-test -> 200 OK, index_synced: true
        let del_res: Value = client
            .delete(format!("{base}/api/skills/canli-test"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(del_res["ok"], json!(true));
        assert_eq!(del_res["index_synced"], json!(true));

        srv.abort();
        #[cfg(windows)]
        {
            let _ = fs::remove_dir(skills_dir.join("dis-link"));
        }
        let _ = fs::remove_dir_all(&tmp);
    }
}


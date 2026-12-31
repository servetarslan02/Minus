use super::*;
pub(super) async fn api_memory_list(
    State(state): State<Arc<AppState>>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let search = q.get("q").cloned().unwrap_or_default();
    let cat = q.get("category").cloned().unwrap_or_default();
    let workspace = q.get("workspace").cloned().unwrap_or_default();
    let raw_limit = q
        .get("limit")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(200);
    let limit = if raw_limit == 0 { 0 } else { raw_limit.clamp(1, 500) };
    let res = tokio::task::spawn_blocking(move || {
    let items = if limit == 0 {
        Vec::new()
    } else if workspace == "__global__" {
        let mut raw = list_memories_scoped(&state.paths.memory_db, &search, &cat, "", limit.saturating_mul(2).min(500));
        raw.retain(|it| it.get("workspace").and_then(|v| v.as_str()).unwrap_or("").trim().is_empty());
        raw.truncate(limit);
        raw
    } else {
        list_memories_scoped(&state.paths.memory_db, &search, &cat, &workspace, limit)
    };

    let mut memory_items_count: i64 = items.len() as i64;
    let mut episodes_count: i64 = 0;
    let mut categories: Vec<Value> = Vec::new();
    let mut episodes: Vec<Value> = Vec::new();

    if state.paths.memory_db.exists()
        && let Ok(conn) = open_sqlite_ro(&state.paths.memory_db)
    {
        let has_items = conn
            .query_row(
                "SELECT 1 FROM sqlite_master WHERE type='table' AND name='memory_items' LIMIT 1",
                [],
                |_| Ok(true),
            )
            .unwrap_or(false);
        if has_items {
            if let Ok(c) = conn.query_row(
                "SELECT COUNT(*) FROM memory_items WHERE status = 'active'",
                [],
                |r| r.get::<_, i64>(0),
            ) {
                memory_items_count = c;
            }
            if let Ok(mut stmt) = conn.prepare(
                "SELECT category, COUNT(*) FROM memory_items WHERE status = 'active' GROUP BY category ORDER BY COUNT(*) DESC",
            ) && let Ok(rows) = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0).unwrap_or_else(|_| "genel".into()),
                    r.get::<_, i64>(1).unwrap_or(0),
                ))
            }) {
                for (c_name, cnt) in rows.flatten() {
                    categories.push(json!({ "category": c_name, "count": cnt }));
                }
            }
        }
        let has_episodes = conn
            .query_row(
                "SELECT 1 FROM sqlite_master WHERE type='table' AND name='episodes' LIMIT 1",
                [],
                |_| Ok(true),
            )
            .unwrap_or(false);
        if has_episodes {
            if let Ok(c) = conn.query_row("SELECT COUNT(*) FROM episodes", [], |r| r.get::<_, i64>(0)) {
                episodes_count = c;
            }
            let ep_cols: Vec<String> = conn
                .prepare("PRAGMA table_info(episodes)")
                .ok()
                .and_then(|mut s| s.query_map([], |r| r.get::<_, String>(1)).ok().map(|rs| rs.flatten().collect()))
                .unwrap_or_default();
            let ev_expr = if ep_cols.iter().any(|c| c == "event_date") {
                "COALESCE(event_date, '')"
            } else {
                "''"
            };
            let ep_sql = format!(
                "SELECT id, COALESCE(title, ''), COALESCE(summary, ''), {ev_expr}, COALESCE(created_at, '') FROM episodes ORDER BY id DESC LIMIT 100"
            );
            if let Ok(mut stmt) = conn.prepare(&ep_sql)
                && let Ok(rows) = stmt.query_map([], |r| {
                    Ok(json!({
                        "id": r.get::<_, i64>(0).unwrap_or(0),
                        "title": r.get::<_, String>(1).unwrap_or_default(),
                        "summary": r.get::<_, String>(2).unwrap_or_default(),
                        "event_date": r.get::<_, String>(3).unwrap_or_default(),
                        "created_at": r.get::<_, String>(4).unwrap_or_default(),
                    }))
                })
            {
                for row in rows.flatten() {
                    episodes.push(row);
                }
            }
        }
    }

    let mut sessions_count: i64 = 0;
    if state.paths.session_db.exists()
        && let Ok(conn) = open_sqlite_ro(&state.paths.session_db)
        && let Ok(c) = conn.query_row("SELECT COUNT(*) FROM sessions", [], |r| r.get::<_, i64>(0))
    {
        sessions_count = c;
    }

    let size_mb = fs::metadata(&state.paths.memory_db)
        .map(|m| ((m.len() as f64 / (1024.0 * 1024.0)) * 100.0).round() / 100.0)
        .unwrap_or(0.0);

    let mut backups: Vec<Value> = Vec::new();
    if let Some(mem_dir) = state.paths.memory_db.parent() {
        for sub in ["yedekler", "backups"] {
            let backup_dir = mem_dir.join(sub);
            if let Ok(rd) = fs::read_dir(&backup_dir) {
                for ent in rd.flatten() {
                    let name = ent.file_name().to_string_lossy().to_string();
                    let meta = ent.metadata().ok();
                    let sz_mb = meta
                        .as_ref()
                        .map(|m| {
                            let bytes = if m.is_file() {
                                m.len()
                            } else if m.is_dir() {
                                fs::metadata(ent.path().join("minus-memory.db"))
                                    .map(|bm| bm.len())
                                    .unwrap_or(0)
                            } else {
                                0
                            };
                            ((bytes as f64 / (1024.0 * 1024.0)) * 100.0).round() / 100.0
                        })
                        .unwrap_or(0.0);
                    let modified = meta
                        .and_then(|m| m.modified().ok())
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|d| d.as_secs() as i64)
                        .unwrap_or(0);
                    backups.push(json!({
                        "name": name,
                        "dir": sub,
                        "size_mb": sz_mb,
                        "modified": modified
                    }));
                }
            }
        }
        backups.sort_by(|a, b| {
            b.get("modified")
                .and_then(|v| v.as_i64())
                .unwrap_or(0)
                .cmp(&a.get("modified").and_then(|v| v.as_i64()).unwrap_or(0))
                .then_with(|| {
                    b.get("name")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .cmp(a.get("name").and_then(|v| v.as_str()).unwrap_or(""))
                })
        });
    }

    let (active_edges, superseded_edges) = minus_memory::memory_edge_stats(&state.paths.memory_db);
    let mut workspaces: Vec<String> = Vec::new();
    if state.paths.memory_db.exists()
        && let Ok(conn) = open_sqlite_ro(&state.paths.memory_db)
        && let Ok(mut st) = conn.prepare(
            "SELECT DISTINCT TRIM(workspace) FROM memory_items WHERE status = 'active' AND workspace IS NOT NULL AND TRIM(workspace) != '' ORDER BY 1 LIMIT 50",
        )
        && let Ok(rows) = st.query_map([], |r| r.get::<_, String>(0))
    {
        workspaces = rows.flatten().collect();
    }

    json!({
        "items": items,
        "count": items.len(),
        "workspaces": workspaces,
        "stats": {
            "memory_items": memory_items_count,
            "episodes": episodes_count,
            "sessions": sessions_count,
            "active_edges": active_edges,
            "superseded_edges": superseded_edges,
            "size_mb": size_mb
        },
        "categories": categories,
        "episodes": episodes,
        "backups": backups
    })
    })
    .await;
    match res {
        Ok(v) => Json(v).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": format!("Bellek listeleme görevi başarısız: {e}") })),
        )
            .into_response(),
    }
}

pub(super) async fn api_memory_add(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Response {
    const MAX_MEMORY_CONTENT_CHARS: usize = 16_000;
    let raw_content = body.get("content").and_then(|v| v.as_str()).unwrap_or("").trim();
    if raw_content.is_empty() {
        return (StatusCode::BAD_REQUEST, Json(json!({ "ok": false, "error": "İçerik boş" }))).into_response();
    }
    if raw_content.chars().count() > MAX_MEMORY_CONTENT_CHARS {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": format!("İçerik en fazla {MAX_MEMORY_CONTENT_CHARS} karakter olabilir.") })),
        )
            .into_response();
    }
    let content = minus_browser::redact_sensitive_text(raw_content);
    let raw_cat = body.get("category").and_then(|v| v.as_str()).unwrap_or("genel").trim();
    let category = truncate_utf8_chars(if raw_cat.is_empty() { "genel" } else { raw_cat }, 64);
    let keywords = truncate_utf8_chars(body.get("keywords").and_then(|v| v.as_str()).unwrap_or("").trim(), 512);
    let raw_imp = body.get("importance").and_then(|v| v.as_f64()).unwrap_or(0.8);
    let importance = if raw_imp.is_finite() { raw_imp.clamp(0.0, 1.0) } else { 0.8 };
    let workspace = truncate_utf8_chars(body.get("workspace").and_then(|v| v.as_str()).unwrap_or("").trim(), 256);
    let db = state.paths.memory_db.clone();
    let content_for_db = content.clone();
    let res = tokio::task::spawn_blocking(move || {
        add_memory_scoped(&db, &content_for_db, &category, &keywords, importance, &workspace)
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));
    match res {
        Ok(id) => {
            crate::v4::extras::spawn_memory_embedding_for_id(
                state.http.clone(),
                state.paths.data_dir.clone(),
                state.paths.memory_db.clone(),
                id,
                content,
            );
            Json(json!({ "ok": true, "id": id })).into_response()
        }
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "ok": false, "error": e }))).into_response(),
    }
}

pub(super) async fn api_memory_del(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<i64>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let workspace = q.get("workspace").map(|s| s.trim().to_string()).unwrap_or_default();
    let db = state.paths.memory_db.clone();
    let res = tokio::task::spawn_blocking(move || -> Result<usize, String> {
        if !workspace.is_empty() && db.exists() {
            let conn = open_sqlite_ro(&db).map_err(|e| e.to_string())?;
            let row_ws: Option<String> = conn
                .query_row(
                    "SELECT COALESCE(workspace, '') FROM memory_items WHERE id = ?1",
                    params![id],
                    |r| r.get(0),
                )
                .ok();
            if let Some(ws) = row_ws
                && !ws.is_empty()
                && !ws.eq_ignore_ascii_case(&workspace)
            {
                return Err("WORKSPACE_MISMATCH".to_string());
            }
        }
        delete_memory(&db, id)
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));
    match res {
        Ok(deleted) => {
            Json(json!({ "ok": true, "deleted": deleted })).into_response()
        }
        Err(e) if e == "WORKSPACE_MISMATCH" => (
            StatusCode::FORBIDDEN,
            Json(json!({ "ok": false, "error": "Bu bellek kaydı farklı bir çalışma alanına ait." })),
        )
            .into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "ok": false, "error": e }))).into_response(),
    }
}

pub(super) async fn api_memory_context(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Response {
    let query = body.get("query").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let workspace = body.get("workspace").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    let raw_limit = body.get("limit").and_then(|v| v.as_u64()).unwrap_or(5);
    if raw_limit == 0 {
        return Json(json!({ "ok": true, "items": [], "count": 0 })).into_response();
    }
    let limit = raw_limit.clamp(1, 50) as usize;
    let db = state.paths.memory_db.clone();
    match tokio::task::spawn_blocking(move || {
        minus_memory::build_auto_context_scoped(&db, &query, &workspace, limit)
    })
    .await
    {
        Ok(items) => Json(json!({ "ok": true, "items": items, "count": items.len() })).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": format!("Bellek bağlam görevi başarısız: {e}") })),
        )
            .into_response(),
    }
}

pub(super) async fn api_memory_backup(State(state): State<Arc<AppState>>) -> Response {
    let db_path = state.paths.memory_db.clone();
    let backup_dir = db_path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("yedekler");
    let res = tokio::task::spawn_blocking(move || backup_memory_db(&db_path, &backup_dir))
        .await
        .unwrap_or_else(|e| Err(e.to_string()));
    match res {
        Ok(path) => Json(json!({ "ok": true, "path": path })).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "ok": false, "error": e }))).into_response(),
    }
}

pub(super) async fn api_memory_consolidate(State(state): State<Arc<AppState>>) -> Response {
    let db_path = state.paths.memory_db.clone();
    let res = tokio::task::spawn_blocking(move || minus_memory::consolidate_memories(&db_path))
        .await
        .unwrap_or_else(|e| Err(e.to_string()));
    match res {
        Ok(v) => Json(v).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": e })),
        )
            .into_response(),
    }
}

pub(super) async fn api_memory_episodic_list(
    State(state): State<Arc<AppState>>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let workspace = q.get("workspace").cloned().unwrap_or_default();
    let limit = q
        .get("limit")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(50)
        .clamp(1, 200);
    let db_path = state.paths.memory_db.clone();
    let runs = tokio::task::spawn_blocking(move || {
        minus_memory::list_episodic_runs(&db_path, &workspace, limit)
    })
    .await
    .unwrap_or_default();
    Json(json!({ "ok": true, "runs": runs, "count": runs.len() })).into_response()
}

pub(super) async fn api_memory_episodic_to_skill(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<i64>,
) -> Response {
    let db_path = state.paths.memory_db.clone();
    let skills_dir = state.paths.skills_dir.clone();
    let res = tokio::task::spawn_blocking(move || {
        minus_memory::episodic_run_to_skill(&db_path, &skills_dir, id)
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));
    match res {
        Ok(v) => Json(v).into_response(),
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": e })),
        )
            .into_response(),
    }
}

pub(super) async fn api_memory_prune(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Response {
    let max_age_days = body.get("max_age_days").and_then(|v| v.as_i64()).unwrap_or(30).max(0);
    let dry_run = body.get("dry_run").and_then(|v| v.as_bool()).unwrap_or(false);
    if max_age_days == 0 && !dry_run {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({
                "ok": false,
                "error": "max_age_days == 0 ile toplu silme için dry_run: true kullanılmalı veya max_age_days >= 1 verilmelidir."
            })),
        )
            .into_response();
    }
    let raw_imp = body.get("max_importance").and_then(|v| v.as_f64()).unwrap_or(0.4);
    let max_importance = if raw_imp.is_finite() { raw_imp.clamp(0.0, 1.0) } else { 0.4 };
    let db = state.paths.memory_db.clone();
    if dry_run {
        let would_delete = tokio::task::spawn_blocking(move || -> i64 {
            if !db.exists() {
                return 0;
            }
            let Ok(conn) = open_sqlite_ro(&db) else {
                return 0;
            };
            conn.query_row(
                "SELECT COUNT(*) FROM memory_items WHERE status = 'active' AND importance <= ?1 AND datetime(COALESCE(updated_at, created_at)) <= datetime('now', ?2)",
                params![max_importance, format!("-{max_age_days} days")],
                |r| r.get::<_, i64>(0),
            )
            .unwrap_or(0)
        })
        .await;
        let would_delete = match would_delete {
            Ok(n) => n,
            Err(e) => {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({ "ok": false, "error": format!("Bellek budama önizleme hatası: {e}") })),
                )
                    .into_response();
            }
        };
        return Json(json!({
            "ok": true,
            "dry_run": true,
            "would_delete": would_delete,
            "deleted": 0,
            "max_age_days": max_age_days,
            "max_importance": max_importance
        }))
        .into_response();
    }
    let deleted = match tokio::task::spawn_blocking(move || prune_old_memories(&db, max_age_days, max_importance)).await {
        Ok(n) => n,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "ok": false, "error": format!("Bellek budama görevi başarısız: {e}") })),
            )
                .into_response();
        }
    };
    Json(json!({ "ok": true, "dry_run": false, "deleted": deleted, "max_age_days": max_age_days, "max_importance": max_importance })).into_response()
}

pub(super) async fn api_memory_session_start(State(state): State<Arc<AppState>>) -> Response {
    let db = state.paths.memory_db.clone();
    match tokio::task::spawn_blocking(move || build_session_start_context(&db)).await {
        Ok(context) => Json(json!({ "ok": true, "context": context })).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": format!("Oturum başlangıç bağlamı oluşturulamadı: {e}") })),
        )
            .into_response(),
    }
}

pub(super) async fn api_memory_prompt_hook(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Response {
    let prompt = body.get("prompt").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let use_hybrid = body.get("hybrid").and_then(|v| v.as_bool()).unwrap_or(false);
    let (context, used_embedding) = if use_hybrid && prompt.trim().chars().count() >= 12 {
        let safe_prompt = truncate_utf8_chars(&minus_browser::redact_sensitive_text(&prompt), 2000);
        let q_emb: Option<Vec<f32>> = if safe_prompt.trim().is_empty() {
            None
        } else {
            tokio::time::timeout(
                Duration::from_millis(2500),
                fetch_embeddings_smart(&state.http, &state.paths.data_dir, &[safe_prompt]),
            )
            .await
            .ok()
            .and_then(|(mut vecs, _)| vecs.as_mut().and_then(|v| v.pop()))
        };
        let has_emb = q_emb.is_some();
        let db = state.paths.memory_db.clone();
        let ctx = match tokio::task::spawn_blocking(move || {
            build_prompt_context_hybrid(&db, &prompt, q_emb.as_deref())
        })
        .await
        {
            Ok(c) => c,
            Err(e) => {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({ "ok": false, "error": format!("Hibrit prompt bağlam görevi başarısız: {e}") })),
                )
                    .into_response();
            }
        };
        (ctx, has_emb)
    } else {
        let db = state.paths.memory_db.clone();
        let ctx = match tokio::task::spawn_blocking(move || build_prompt_context(&db, &prompt)).await {
            Ok(c) => c,
            Err(e) => {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({ "ok": false, "error": format!("Prompt bağlam görevi başarısız: {e}") })),
                )
                    .into_response();
            }
        };
        (ctx, false)
    };
    Json(json!({ "ok": true, "context": context, "used_embedding": used_embedding })).into_response()
}

pub(super) async fn api_sessions_retention(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Response {
    let max_age_days = match body.get("max_age_days") {
        None | Some(Value::Null) => 15,
        Some(v) => match v.as_i64() {
            Some(d) if (1..=3650).contains(&d) => d,
            _ => {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({ "ok": false, "error": "max_age_days 1 ile 3650 arasında pozitif bir tam sayı olmalıdır." })),
                )
                    .into_response();
            }
        },
    };
    let dry_run = body.get("dry_run").and_then(|v| v.as_bool()).unwrap_or(true);
    let mut skip_ids: std::collections::HashSet<String> = {
        let map = state.active_streams.lock().unwrap_or_else(|e| e.into_inner());
        map.iter()
            .filter_map(|(sid, job)| {
                let done = job.inner.lock().map(|g| g.done).unwrap_or(true);
                if !done { Some(sid.clone()) } else { None }
            })
            .collect()
    };
    if let Some(lock) = COMPACT_IN_FLIGHT.get() {
        for sid in lock.lock().unwrap_or_else(|e| e.into_inner()).iter() {
            skip_ids.insert(sid.clone());
        }
    }
    let session_db = state.paths.session_db.clone();
    let backup_dir = session_db
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("yedekler");
    let state_clean = state.clone();
    let res = tokio::task::spawn_blocking(move || {
        let out = minus_memory::retention_clean_sessions_excluding(
            &session_db,
            &backup_dir,
            max_age_days,
            dry_run,
            &skip_ids,
        );
        if !dry_run
            && let Some(ids) = out.get("cleaned_ids").and_then(|v| v.as_array())
            && !ids.is_empty()
        {
            let mut m_guard = state_clean.metrics_lock.lock().unwrap_or_else(|e| e.into_inner());
            let mut metrics = load_web_metrics(&state_clean.paths.web_metrics_json);
            let mut metrics_changed = false;
            for id_val in ids {
                if let Some(sid) = id_val.as_str() {
                    chat::invalidate_session_prefix_cache(sid);
                    cleanup_session_generation_runs(&state_clean.paths.data_dir, sid);
                    if metrics.remove(sid).is_some() {
                        metrics_changed = true;
                    }
                }
            }
            if metrics_changed {
                save_web_metrics(&state_clean.paths.web_metrics_json, &metrics);
            }
            let _ = &mut *m_guard;
        }
        out
    })
    .await;
    match res {
        Ok(v) => Json(v).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": format!("Oturum saklama görevi başarısız: {e}") })),
        )
            .into_response(),
    }
}

pub(super) async fn api_sessions_clean_images(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Response {
    let max_age_hours = match body.get("max_age_hours") {
        None | Some(Value::Null) => 24.0,
        Some(v) => match v.as_f64() {
            Some(h) if h.is_finite() && (0.0..=87_600.0).contains(&h) => h,
            _ => {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({ "ok": false, "error": "max_age_hours 0 ile 87600 arasında geçerli bir sayı olmalıdır." })),
                )
                    .into_response();
            }
        },
    };
    let session_id = body.get("session_id").and_then(|v| v.as_str()).map(ToString::to_string);
    let sid_for_inv = session_id.clone();
    let session_db = state.paths.session_db.clone();
    let res = tokio::task::spawn_blocking(move || {
        let out = clean_old_images(&session_db, max_age_hours, session_id.as_deref());
        if let Some(ref sid) = sid_for_inv {
            chat::invalidate_session_prefix_cache(sid);
        } else {
            chat::clear_all_session_prefix_caches();
        }
        out
    })
    .await;
    match res {
        Ok(v) => Json(v).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": format!("Görsel temizleme görevi başarısız: {e}") })),
        )
            .into_response(),
    }
}

static COMPACT_IN_FLIGHT: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<String>>> = std::sync::OnceLock::new();

pub(super) fn is_session_compacting(sid: &str) -> bool {
    let Some(lock) = COMPACT_IN_FLIGHT.get() else {
        return false;
    };
    lock.lock().unwrap_or_else(|e| e.into_inner()).contains(sid)
}

pub(super) struct CompactSessionGuard {
    sid: String,
}

impl CompactSessionGuard {
    pub(super) fn try_acquire(sid: &str) -> Option<Self> {
        let lock = COMPACT_IN_FLIGHT.get_or_init(|| std::sync::Mutex::new(std::collections::HashSet::new()));
        let mut g = lock.lock().unwrap_or_else(|e| e.into_inner());
        if g.insert(sid.to_string()) {
            Some(Self { sid: sid.to_string() })
        } else {
            None
        }
    }
}

impl Drop for CompactSessionGuard {
    fn drop(&mut self) {
        if let Some(lock) = COMPACT_IN_FLIGHT.get() {
            let mut g = lock.lock().unwrap_or_else(|e| e.into_inner());
            g.remove(&self.sid);
        }
    }
}

pub(super) async fn api_compact_session(
    State(state): State<Arc<AppState>>,
    AxumPath(sid): AxumPath<String>,
    body: Option<Json<Value>>,
) -> Response {
    // TOCTOU yarış koruması: önce sıkıştırma kilidini al, ardından aktif akışı kontrol et.
    // Böylece `api_send_message` ile `api_compact_session` arasında kilit boşluğu kalmaz.
    let Some(_compact_guard) = CompactSessionGuard::try_acquire(&sid) else {
        return Json(json!({
            "ok": true,
            "compacted": false,
            "already_compacting": true,
            "reason": "Bu oturum için sıkıştırma zaten devam ediyor."
        }))
        .into_response();
    };
    {
        let map = state.active_streams.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(job) = map.get(&sid) {
            let running = !job.inner.lock().unwrap_or_else(|e| e.into_inner()).done;
            if running {
                return (
                    StatusCode::CONFLICT,
                    Json(json!({
                        "ok": false,
                        "compacted": false,
                        "error": "Oturumda aktif akış varken bağlam sıkıştırılamaz."
                    })),
                )
                    .into_response();
            }
        }
    }
    chat::invalidate_session_prefix_cache(&sid);
    let raw_keep_recent = body
        .as_ref()
        .and_then(|b| b.get("keep_recent"))
        .and_then(|v| v.as_u64())
        .unwrap_or(6);
    if raw_keep_recent == 0 {
        return Json(json!({
            "ok": true,
            "compacted": false,
            "reason": "keep_recent en az 1 olmalıdır."
        }))
        .into_response();
    }
    let keep_recent = raw_keep_recent.clamp(1, 100) as usize;
    let max_chars = body
        .as_ref()
        .and_then(|b| b.get("max_chars"))
        .and_then(|v| v.as_u64())
        .unwrap_or(6000)
        .clamp(1200, 12000) as usize;

    let db_path = state.paths.session_db.clone();
    let sid_ro = sid.clone();
    let rows_res = tokio::task::spawn_blocking(move || -> Result<Vec<(i64, String)>, &'static str> {
        if !db_path.exists() {
            return Err("session.db bulunamadı.");
        }
        if !session_exists_in_db(&db_path, &sid_ro) {
            return Err("Oturum bulunamadı.");
        }
        let conn = open_sqlite_ro(&db_path).map_err(|_| "session.db açılamadı.")?;
        let mut stmt = conn
            .prepare("SELECT position, message_json FROM session_items WHERE session_id = ?1 AND item_type = 'message' ORDER BY position ASC")
            .map_err(|_| "Sorgu hazırlanamadı.")?;
        let out = stmt
            .query_map(params![sid_ro], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, Option<String>>(1)?.unwrap_or_default()))
            })
            .ok()
            .map(|it| it.flatten().collect())
            .unwrap_or_default();
        Ok(out)
    })
    .await
    .unwrap_or(Err("session.db okuma görevi başarısız."));
    let rows: Vec<(i64, String)> = match rows_res {
        Ok(r) => r,
        Err(msg) => {
            let status = if msg == "Oturum bulunamadı." {
                StatusCode::NOT_FOUND
            } else {
                StatusCode::INTERNAL_SERVER_ERROR
            };
            return (status, Json(json!({ "ok": false, "compacted": false, "error": msg }))).into_response();
        }
    };

    if rows.len() <= keep_recent {
        return Json(json!({
            "ok": true,
            "compacted": false,
            "reason": format!("Oturum zaten kısa ({} ≤ {} öğe).", rows.len(), keep_recent)
        }))
        .into_response();
    }

    let Some(plan) = plan_compact_split(&rows, keep_recent) else {
        return Json(json!({
            "ok": true,
            "compacted": false,
            "reason": format!("Sıkıştırılacak yeterli eski öğe yok ({} öğe).", rows.len())
        }))
        .into_response();
    };
    let (older_indices, kept_start_idx, preserved_user_idx) = match plan {
        CompactPlan::SplitAt(idx) => ((0..idx).collect::<Vec<_>>(), idx, None),
        CompactPlan::PreserveUser { user_idx, target } => (
            (0..target).filter(|&i| i != user_idx).collect::<Vec<_>>(),
            target,
            Some(user_idx),
        ),
    };
    let first_kept_pos = rows[kept_start_idx].0;
    let preserved_user_pos = preserved_user_idx.map(|i| rows[i].0);

    // Tüm rolleri (`user`, `assistant` + `tool_calls`, `tool`) koru; böylece özetleyici
    // hangi araçların çalıştırıldığını, hangi dosyaların okunduğunu/yazıldığını tam görür.
    let mut older_msgs: Vec<Value> = Vec::new();
    for &idx in &older_indices {
        if let Ok(v) = serde_json::from_str::<Value>(&rows[idx].1) {
            let role = v.get("role").and_then(|x| x.as_str()).unwrap_or("");
            let content = extract_message_content_text(&v);
            match role {
                "user" => {
                    if !content.trim().is_empty() {
                        older_msgs.push(json!({ "role": "user", "content": content }));
                    }
                }
                "assistant" => {
                    let tcs = v.get("tool_calls").and_then(|x| x.as_array()).filter(|a| !a.is_empty());
                    if tcs.is_some() || !content.trim().is_empty() {
                        let mut m = json!({ "role": "assistant", "content": content });
                        if let Some(arr) = tcs {
                            m["tool_calls"] = Value::Array(arr.clone());
                        }
                        older_msgs.push(m);
                    }
                }
                "tool" if !content.trim().is_empty() => {
                    let name = v.get("name").and_then(|x| x.as_str()).unwrap_or("tool");
                    older_msgs.push(json!({ "role": "tool", "name": name, "content": content }));
                }
                _ => {}
            }
        }
    }
    if older_msgs.is_empty() {
        return Json(json!({
            "ok": true,
            "compacted": false,
            "reason": "Özetlenecek anlamlı eski mesaj bulunamadı."
        }))
        .into_response();
    }
    // Oturumun aktif ajan planı (`session-todos`) varsa özetleyiciye ekle ki tamamlanan/kalan adımlar kaybolmasın.
    let todos_path = session_todos_path(&state, Some(&sid));
    let data_dir = state.paths.data_dir.clone();
    let qwen_yaml = state.paths.qwen_yaml.clone();
    let strata_port = state.paths.strata_port;
    let (todo_items, cloud_provider, strata_up, (active_model, agent_name, yaml_ctx)) = tokio::task::spawn_blocking(move || {
        let t = todos::load_todos(&todos_path);
        let cp = minus_agent::cloud::get_active_cloud_provider(&data_dir);
        let su = cp.is_none() && port_open(strata_port);
        let ym = read_active_model_from_yaml(&qwen_yaml);
        (t, cp, su, ym)
    })
    .await
    .unwrap_or((Vec::new(), None, false, (String::new(), String::new(), 0)));
    if !todo_items.is_empty() {
        let lines: Vec<String> = todo_items
            .iter()
            .take(20)
            .map(|it| {
                format!(
                    "- [{}] ({}) {}",
                    it.get("id").and_then(|v| v.as_str()).unwrap_or("?"),
                    it.get("durum").and_then(|v| v.as_str()).unwrap_or("bekliyor"),
                    it.get("aciklama").and_then(|v| v.as_str()).unwrap_or("")
                )
            })
            .collect();
        older_msgs.push(json!({
            "role": "assistant",
            "content": format!("[AKTİF AJAN PLANI DURUMU]\n{}", lines.join("\n"))
        }));
    }

    let llm_base = if let Some(ref cp) = cloud_provider {
        cp.resolved_base_url()
    } else if strata_up {
        state.paths.strata_base()
    } else {
        format!("http://127.0.0.1:{}", state.paths.llama_port)
    };
    let ctx_size = if let Some(ref cp) = cloud_provider {
        cp.context_size.max(8192)
    } else if strata_up {
        fetch_strata_loaded_ctx(&state.http, state.paths.strata_port)
            .await
            .filter(|&v| v > 0)
            .unwrap_or(yaml_ctx)
    } else {
        yaml_ctx
    };
    let model_opt = if let Some(ref cp) = cloud_provider {
        Some(cp.resolved_model())
    } else {
        body.as_ref()
            .and_then(|b| b.get("model"))
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .or_else(|| if active_model.is_empty() { None } else { Some(active_model.clone()) })
    };
    let cloud_key = cloud_provider.as_ref().map(|c| c.api_key.as_str());
    let transcript_budget = recommended_compaction_transcript_chars(ctx_size);
    let summary_input_msgs: Vec<Value> = if cloud_provider.is_some() {
        redact_messages_for_cloud(&older_msgs)
    } else {
        older_msgs.clone()
    };

    let (summary, source) = generate_summary_via_llm_with_budget(
        &state.http,
        &llm_base,
        cloud_key,
        model_opt.as_deref(),
        &summary_input_msgs,
        max_chars,
        transcript_budget,
    )
    .await;
    let summary_text = format!("[Bağlam Sıkıştırma Özeti]\n\n{summary}");
    let summary_msg = json!({ "role": "assistant", "content": summary_text });
    let est_tok = estimate_tokens(&summary_text);
    let mut measure_rows: Vec<&(i64, String)> = Vec::new();
    if let Some(u_idx) = preserved_user_idx {
        measure_rows.push(&rows[u_idx]);
    }
    let summary_row_pair = (0i64, summary_msg.to_string());
    measure_rows.push(&summary_row_pair);
    for r in &rows[kept_start_idx..] {
        measure_rows.push(r);
    }
    let measure_msgs = build_measure_messages(&measure_rows);
    // Bulut sağlayıcılarında fazladan ücretli API çağrısı yapma; yalnızca yerel motorda gerçek token ölç.
    let (new_context_len, token_source) = if cloud_provider.is_some() {
        (estimate_messages_tokens(&measure_msgs).max(1) as u64, "estimate")
    } else {
        match measure_messages_tokens_via_llm(
            &state.http,
            &llm_base,
            cloud_key,
            model_opt.as_deref(),
            &measure_msgs,
        )
        .await
        {
            Some(real_tok) => (
                real_tok,
                if strata_up { "strata" } else { "llama" },
            ),
            None => (estimate_messages_tokens(&measure_msgs).max(1) as u64, "estimate"),
        }
    };

    let st_write = state.clone();
    let sid_write = sid.clone();
    let summary_msg_str = summary_msg.to_string();
    let summary_clone = summary.clone();
    let older_msgs_clone = older_msgs.clone();
    let kept_rows_owned: Vec<(i64, String)> = rows[kept_start_idx..].to_vec();
    let (write_res, episode_id) = tokio::task::spawn_blocking(move || {
        let wr = apply_compacted_summary_tx(
            &st_write.paths.session_db,
            &sid_write,
            &agent_name,
            &active_model,
            &summary_msg_str,
            &summary_clone,
            first_kept_pos,
            preserved_user_pos,
        );
        let mut ep_id: Option<i64> = None;
        if wr.is_ok() && session_exists_in_db(&st_write.paths.session_db, &sid_write) {
            let removed_est_tok = estimate_messages_tokens(&older_msgs_clone);
            minus_agent::context::record_compaction_metric(
                "manual",
                removed_est_tok.saturating_sub(est_tok as u64),
            );
            chat::invalidate_session_prefix_cache(&sid_write);
            align_web_metrics_after_compact(&st_write, &sid_write, &kept_rows_owned, Some(new_context_len));
            ep_id = record_memory_episode(
                &st_write.paths.memory_db,
                &sid_write,
                &format!("Oturum Sıkıştırma: {sid_write}"),
                &summary_clone,
            )
            .ok();
        }
        (wr, ep_id)
    })
    .await
    .unwrap_or_else(|e| (Err(e.to_string()), None));

    if write_res.is_ok() {
        let compact_user_transcript: String = older_msgs
            .iter()
            .filter(|m| m.get("role").and_then(|v| v.as_str()) == Some("user"))
            .filter_map(|m| m.get("content").and_then(|v| v.as_str()))
            .collect::<Vec<_>>()
            .join("\n");
        let extract_input = if compact_user_transcript.chars().count() >= 25 {
            compact_user_transcript
        } else {
            summary.clone()
        };
        crate::v4::extras::spawn_background_memory_extraction(
            state.http.clone(),
            state.paths.data_dir.clone(),
            state.paths.memory_db.clone(),
            extract_input,
            summary.clone(),
        );
    }

    match write_res {
        Ok(()) => Json(json!({
            "ok": true,
            "compacted": true,
            "removed_items": older_indices.len(),
            "kept_items": rows.len() - older_indices.len(),
            "source": source,
            "summary": summary,
            "summary_tokens": est_tok,
            "new_context_len": new_context_len,
            "token_source": token_source,
            "episode_id": episode_id
        }))
        .into_response(),
        Err(e) => Json(json!({ "ok": false, "compacted": false, "error": e })).into_response(),
    }
}

pub(super) async fn api_notes_search(
    State(state): State<Arc<AppState>>,
    Query(q): Query<HashMap<String, String>>,
) -> Json<Value> {
    let query = q.get("q").or_else(|| q.get("query")).cloned().unwrap_or_default();
    let raw_limit = q.get("limit").and_then(|s| s.parse::<usize>().ok()).unwrap_or(15);
    if raw_limit == 0 {
        return Json(json!({ "ok": true, "count": 0, "items": [] }));
    }
    let limit = raw_limit.clamp(1, 50);
    let dir = state.paths.notes_dir.clone();
    let items = tokio::task::spawn_blocking(move || search_notes(&dir, &query, limit))
        .await
        .unwrap_or_default();
    Json(json!({ "ok": true, "count": items.len(), "items": items }))
}

pub(super) async fn api_sessions_search(
    State(state): State<Arc<AppState>>,
    Query(q): Query<HashMap<String, String>>,
) -> Json<Value> {
    let query = q
        .get("q")
        .or_else(|| q.get("query"))
        .cloned()
        .unwrap_or_default();
    let raw_limit = q.get("limit").and_then(|s| s.parse::<usize>().ok()).unwrap_or(15);
    if raw_limit == 0 {
        return Json(json!({ "ok": true, "count": 0, "items": [] }));
    }
    let limit = raw_limit.clamp(1, 50);
    let session_db = state.paths.session_db.clone();
    let items = tokio::task::spawn_blocking(move || {
        search_sessions_history(&session_db, &query, limit)
    })
    .await
    .unwrap_or_default();
    Json(json!({ "ok": true, "count": items.len(), "items": items }))
}

fn align_web_metrics_after_compact(
    state: &AppState,
    sid: &str,
    kept_rows: &[(i64, String)],
    new_context_len: Option<u64>,
) {
    let mut kept_asst_turns = 0usize;
    let mut in_asst = false;
    for (_, raw) in kept_rows {
        if let Ok(v) = serde_json::from_str::<Value>(raw) {
            match v.get("role").and_then(|x| x.as_str()) {
                Some("user") => in_asst = false,
                Some("assistant") if !in_asst => {
                    kept_asst_turns += 1;
                    in_asst = true;
                }
                _ => {}
            }
        }
    }
    let kept_starts_with_user = kept_rows
        .first()
        .map(|(_, r)| is_user_message_json(r))
        .unwrap_or(false);
    let summary_is_standalone_turn = kept_starts_with_user || kept_asst_turns == 0;
    let _g = state.metrics_lock.lock().unwrap_or_else(|e| e.into_inner());
    let mut all = load_web_metrics(&state.paths.web_metrics_json);
    let entry = all
        .entry(sid.to_string())
        .or_insert_with(|| json!({ "context_len": 0, "turns": [] }));
    if let Some(obj) = entry.as_object_mut() {
        let prev_turns = obj
            .get("turns")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        let tail_start = prev_turns.len().saturating_sub(kept_asst_turns);
        let mut aligned = Vec::with_capacity(kept_asst_turns + usize::from(summary_is_standalone_turn));
        if summary_is_standalone_turn {
            aligned.push(json!({}));
        }
        aligned.extend(prev_turns.into_iter().skip(tail_start));
        obj.insert("turns".into(), Value::Array(aligned));
        if let Some(ctx_len) = new_context_len {
            obj.insert("context_len".into(), json!(ctx_len as i64));
        }
        obj.insert("updated_at_ms".into(), json!(now_ms()));
    }
    save_web_metrics(&state.paths.web_metrics_json, &all);
}

/// Otomatik Kademe-2 sıkıştırmasını `session.db` içine kalıcı olarak yazar;
/// böylece sonraki turlarda eski şişkin mesajlar geri yüklenmez ve KV-cache korunur.
#[cfg(test)]
pub(super) fn persist_compacted_summary_to_db(
    session_db: &Path,
    sid: &str,
    agent_name: &str,
    active_model: &str,
    keep_recent: usize,
    summary: &str,
) -> Result<usize, String> {
    persist_compacted_summary_inner(None, session_db, sid, agent_name, active_model, keep_recent, summary, true)
}

pub(super) fn persist_compacted_summary_with_state(
    state: &AppState,
    sid: &str,
    agent_name: &str,
    active_model: &str,
    keep_recent: usize,
    summary: &str,
    invalidate_live_cache: bool,
) -> Result<usize, String> {
    persist_compacted_summary_inner(
        Some(state),
        &state.paths.session_db,
        sid,
        agent_name,
        active_model,
        keep_recent,
        summary,
        invalidate_live_cache,
    )
}

#[allow(clippy::too_many_arguments)]
fn persist_compacted_summary_inner(
    state_opt: Option<&AppState>,
    session_db: &Path,
    sid: &str,
    agent_name: &str,
    active_model: &str,
    keep_recent: usize,
    summary: &str,
    invalidate_live_cache: bool,
) -> Result<usize, String> {
    if !session_db.exists() || summary.trim().is_empty() {
        return Ok(0);
    }
    let Some(_compact_guard) = CompactSessionGuard::try_acquire(sid) else {
        return Ok(0);
    };
    let rows: Vec<(i64, String)> = {
        let conn = open_sqlite_ro(session_db).map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT position, message_json FROM session_items WHERE session_id = ?1 AND item_type = 'message' ORDER BY position ASC",
            )
            .map_err(|e| e.to_string())?;
        stmt.query_map(params![sid], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, Option<String>>(1)?.unwrap_or_default()))
        })
        .map_err(|e| e.to_string())?
        .flatten()
        .collect()
    };
    if rows.len() <= keep_recent {
        return Ok(0);
    }
    let Some(plan) = plan_compact_split(&rows, keep_recent) else {
        return Ok(0);
    };
    let (kept_start_idx, preserved_user_pos, removed_count) = match plan {
        CompactPlan::SplitAt(idx) => (idx, None, idx),
        CompactPlan::PreserveUser { user_idx, target } => (target, Some(rows[user_idx].0), target - 1),
    };
    let first_kept_pos = rows[kept_start_idx].0;
    let final_summary = {
        let goal_blk = open_sqlite_ro(session_db)
            .ok()
            .and_then(|conn| load_session_goal(&conn, sid))
            .map(|g| minus_agent::context::format_goal_lock_block(&g))
            .unwrap_or_default();
        if !goal_blk.is_empty() && !summary.contains(minus_agent::context::GOAL_LOCK_HEADER) {
            format!("{goal_blk}\n\n{summary}")
        } else {
            summary.to_string()
        }
    };
    let summary_text = format!("[Otomatik Bağlam Sıkıştırma Özeti]\n\n{final_summary}");
    let summary_msg = json!({ "role": "assistant", "content": summary_text });

    apply_compacted_summary_tx(
        session_db,
        sid,
        agent_name,
        active_model,
        &summary_msg.to_string(),
        &final_summary,
        first_kept_pos,
        preserved_user_pos,
    )?;
    if invalidate_live_cache {
        chat::invalidate_session_prefix_cache(sid);
    }
    if let Some(st) = state_opt {
        align_web_metrics_after_compact(st, sid, &rows[kept_start_idx..], None);
        let _ = record_memory_episode(
            &st.paths.memory_db,
            sid,
            &format!("Otomatik Sıkıştırma: {sid}"),
            summary,
        );
        crate::v4::extras::spawn_background_memory_extraction(
            st.http.clone(),
            st.paths.data_dir.clone(),
            st.paths.memory_db.clone(),
            summary.to_string(),
            summary.to_string(),
        );
    }
    Ok(removed_count)
}

pub(super) async fn api_sessions_compact_preview(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Json<Value> {
    let messages = body
        .get("messages")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    if messages.is_empty() {
        return Json(json!({
            "ok": true,
            "summary": "",
            "source": "empty",
            "estimated_tokens": 0,
            "token_source": "estimate"
        }));
    }
    let max_chars = body
        .get("max_chars")
        .and_then(|v| v.as_u64())
        .unwrap_or(1800)
        .clamp(200, 12000) as usize;
    let data_dir = state.paths.data_dir.clone();
    let qwen_yaml = state.paths.qwen_yaml.clone();
    let strata_port = state.paths.strata_port;
    let (cloud_provider, strata_up, (active_model, _, yaml_ctx)) = tokio::task::spawn_blocking(move || {
        let cp = minus_agent::cloud::get_active_cloud_provider(&data_dir);
        let su = cp.is_none() && port_open(strata_port);
        let ym = read_active_model_from_yaml(&qwen_yaml);
        (cp, su, ym)
    })
    .await
    .unwrap_or((None, false, (String::new(), String::new(), 0)));
    let llm_base = if let Some(ref cp) = cloud_provider {
        cp.resolved_base_url()
    } else if strata_up {
        state.paths.strata_base()
    } else {
        format!("http://127.0.0.1:{}", state.paths.llama_port)
    };
    let ctx_size = if let Some(ref cp) = cloud_provider {
        cp.context_size.max(8192)
    } else {
        yaml_ctx
    };
    let model_opt = if let Some(ref cp) = cloud_provider {
        Some(cp.resolved_model())
    } else {
        body.get("model")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .or(if active_model.is_empty() { None } else { Some(active_model) })
    };
    let cloud_key = cloud_provider.as_ref().map(|c| c.api_key.as_str());
    let transcript_budget = recommended_compaction_transcript_chars(ctx_size);
    let preview_input_msgs: Vec<Value> = if cloud_provider.is_some() {
        redact_messages_for_cloud(&messages)
    } else {
        messages.clone()
    };
    let (summary, source) = generate_summary_via_llm_with_budget(
        &state.http,
        &llm_base,
        cloud_key,
        model_opt.as_deref(),
        &preview_input_msgs,
        max_chars,
        transcript_budget,
    )
    .await;
    let preview_msgs = [json!({ "role": "assistant", "content": &summary })];
    let (tok_count, token_source) = if cloud_provider.is_some() {
        (estimate_tokens(&summary) as u64, "estimate")
    } else {
        match measure_messages_tokens_via_llm(
            &state.http,
            &llm_base,
            cloud_key,
            model_opt.as_deref(),
            &preview_msgs,
        )
        .await
        {
            Some(real_tok) => (
                real_tok,
                if port_open(state.paths.strata_port) {
                    "strata"
                } else {
                    "llama"
                },
            ),
            None => (estimate_tokens(&summary) as u64, "estimate"),
        }
    };
    Json(json!({
        "ok": true,
        "summary": summary,
        "source": source,
        "estimated_tokens": tok_count,
        "token_source": token_source
    }))
}

fn build_measure_messages(rows: &[&(i64, String)]) -> Vec<Value> {
    let mut out = Vec::new();
    let mut seen_tool_call_ids = std::collections::HashSet::<String>::new();
    for (_, raw) in rows {
        let Ok(v) = serde_json::from_str::<Value>(raw) else { continue };
        let role = v.get("role").and_then(|x| x.as_str()).unwrap_or("");
        let content = extract_message_content_text(&v);
        match role {
            "user" => {
                out.push(json!({ "role": "user", "content": content }));
            }
            "assistant" => {
                let mut msg = json!({ "role": "assistant", "content": content });
                if let Some(tcs) = v.get("tool_calls").and_then(|x| x.as_array())
                    && !tcs.is_empty()
                {
                    for tc in tcs {
                        if let Some(id) = tc.get("id").and_then(|x| x.as_str()) {
                            seen_tool_call_ids.insert(id.to_string());
                        }
                    }
                    msg["tool_calls"] = Value::Array(tcs.clone());
                }
                out.push(msg);
            }
            "tool" => {
                let tcid = v.get("tool_call_id").and_then(|x| x.as_str()).unwrap_or("");
                if !tcid.is_empty() && seen_tool_call_ids.contains(tcid) {
                    out.push(json!({
                        "role": "tool",
                        "tool_call_id": tcid,
                        "content": content
                    }));
                } else if !content.trim().is_empty() {
                    out.push(json!({ "role": "assistant", "content": content }));
                }
            }
            _ => {}
        }
    }
    out
}

async fn measure_messages_tokens_via_llm(
    http: &reqwest::Client,
    llm_base: &str,
    api_key: Option<&str>,
    model_opt: Option<&str>,
    messages: &[Value],
) -> Option<u64> {
    if messages.is_empty() {
        return Some(0);
    }
    let mut payload = json!({
        "messages": messages,
        "max_tokens": 1,
        "stream": false,
        "temperature": 0.0,
        "reasoning_effort": "none",
        "chat_template_kwargs": { "enable_thinking": false }
    });
    if let Some(m) = model_opt.filter(|s| !s.trim().is_empty()) {
        payload["model"] = json!(m);
    }
    let base = llm_base.trim_end_matches('/');
    if is_strata_url(base) {
        payload["cache_prompt"] = json!(true);
    }
    let url = format!("{base}/v1/chat/completions");
    let mut req = http
        .post(&url)
        .json(&payload)
        .timeout(std::time::Duration::from_secs(15));
    if let Some(key) = api_key.map(str::trim).filter(|s| !s.is_empty()) {
        req = req.bearer_auth(key);
    } else if is_strata_url(base)
        && let Some(key) = get_strata_api_key()
    {
        req = req.bearer_auth(key);
    }
    let resp = req.send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let body: Value = resp.json().await.ok()?;
    body.pointer("/usage/prompt_tokens")
        .and_then(|v| v.as_u64())
        .filter(|&n| n > 0)
}

#[derive(Debug, PartialEq, Eq)]
enum CompactPlan {
    SplitAt(usize),
    PreserveUser { user_idx: usize, target: usize },
}

fn is_user_message_json(raw: &str) -> bool {
    serde_json::from_str::<Value>(raw)
        .ok()
        .and_then(|v| v.get("role").and_then(|x| x.as_str()).map(|r| r == "user"))
        .unwrap_or(false)
}

fn is_tool_message_json(raw: &str) -> bool {
    serde_json::from_str::<Value>(raw)
        .ok()
        .and_then(|v| v.get("role").and_then(|x| x.as_str()).map(|r| r == "tool"))
        .unwrap_or(false)
}

fn advance_past_orphan_tools(rows: &[(i64, String)], mut idx: usize) -> usize {
    while idx < rows.len() && is_tool_message_json(&rows[idx].1) {
        idx += 1;
    }
    idx
}

/// Sıkıştırma sınırını en yakın `user` mesajına hizalar; tek aktif kullanıcı turunda ise
/// kullanıcı mesajını koruyup aradaki araç/asistan adımlarını sıkıştırır (yetim `tool` bırakmaz).
fn plan_compact_split(rows: &[(i64, String)], keep_recent: usize) -> Option<CompactPlan> {
    if rows.len() <= keep_recent || keep_recent == 0 {
        return None;
    }
    let target = rows.len() - keep_recent;
    if target > 0
        && is_user_message_json(&rows[target].1)
        && (0..target).any(|j| is_user_message_json(&rows[j].1))
    {
        return Some(CompactPlan::SplitAt(target));
    }
    if let Some(prev_user) = (1..=target).rev().find(|&i| is_user_message_json(&rows[i].1)) {
        let safe_target = advance_past_orphan_tools(rows, target);
        if rows.len().saturating_sub(prev_user) > keep_recent.saturating_mul(2)
            && safe_target > prev_user + 1
            && safe_target < rows.len()
        {
            return Some(CompactPlan::PreserveUser {
                user_idx: prev_user,
                target: safe_target,
            });
        }
        if (0..prev_user).any(|j| is_user_message_json(&rows[j].1)) {
            return Some(CompactPlan::SplitAt(prev_user));
        }
        if safe_target > prev_user + 1 && safe_target < rows.len() {
            return Some(CompactPlan::PreserveUser {
                user_idx: prev_user,
                target: safe_target,
            });
        }
        return None;
    }
    if let Some(next_user) = ((target + 1)..rows.len()).find(|&i| is_user_message_json(&rows[i].1)) {
        return Some(CompactPlan::SplitAt(next_user));
    }
    if is_user_message_json(&rows[0].1) {
        let safe_target = advance_past_orphan_tools(rows, target);
        return if safe_target > 1 && safe_target < rows.len() {
            Some(CompactPlan::PreserveUser { user_idx: 0, target: safe_target })
        } else {
            None
        };
    }
    let safe_target = advance_past_orphan_tools(rows, target);
    if safe_target < rows.len() {
        Some(CompactPlan::SplitAt(safe_target))
    } else {
        None
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_compacted_summary_tx(
    session_db: &Path,
    sid: &str,
    agent_name: &str,
    active_model: &str,
    summary_msg_json: &str,
    summary_text: &str,
    first_kept_pos: i64,
    preserved_user_pos: Option<i64>,
) -> Result<(), String> {
    if let Some(u_pos) = preserved_user_pos
        && first_kept_pos <= u_pos
    {
        return Err("Geçersiz sıkıştırma sınırı: korunan kullanıcı mesajı kept aralığıyla çakışıyor.".to_string());
    }
    with_db_write(session_db, |conn| {
        let tx = conn.transaction()?;
        let exists: bool = tx
            .query_row("SELECT 1 FROM sessions WHERE id = ?1 LIMIT 1", params![sid], |_| Ok(()))
            .is_ok();
        if !exists {
            return Err(rusqlite::Error::QueryReturnedNoRows);
        }
        let kept_still_there: bool = tx
            .query_row(
                "SELECT 1 FROM session_items WHERE session_id = ?1 AND position = ?2 LIMIT 1",
                params![sid, first_kept_pos],
                |_| Ok(()),
            )
            .is_ok();
        if !kept_still_there {
            return Err(rusqlite::Error::InvalidQuery);
        }
        if let Some(u_pos) = preserved_user_pos {
            let preserved_still_there: bool = tx
                .query_row(
                    "SELECT 1 FROM session_items WHERE session_id = ?1 AND position = ?2 LIMIT 1",
                    params![sid, u_pos],
                    |_| Ok(()),
                )
                .is_ok();
            if !preserved_still_there {
                return Err(rusqlite::Error::InvalidQuery);
            }
        }
        if let Some(u_pos) = preserved_user_pos {
            tx.execute(
                "DELETE FROM session_items WHERE session_id = ?1 AND position < ?2 AND position != ?3",
                params![sid, first_kept_pos, u_pos],
            )?;
        } else {
            tx.execute(
                "DELETE FROM session_items WHERE session_id = ?1 AND position < ?2",
                params![sid, first_kept_pos],
            )?;
        }
        tx.execute(
            "UPDATE session_items SET usage_json = '' WHERE session_id = ?1 AND position >= ?2",
            params![sid, first_kept_pos],
        )?;
        let summary_pos = if let Some(u_pos) = preserved_user_pos {
            if first_kept_pos - 1 > u_pos {
                first_kept_pos - 1
            } else {
                tx.execute(
                    "UPDATE session_items SET position = position + 1 WHERE session_id = ?1 AND position >= ?2",
                    params![sid, first_kept_pos],
                )?;
                u_pos + 1
            }
        } else if first_kept_pos <= 0 {
            tx.execute(
                "UPDATE session_items SET position = position + 1 WHERE session_id = ?1",
                params![sid],
            )?;
            0
        } else {
            first_kept_pos - 1
        };
        tx.execute(
            "INSERT INTO session_items (session_id, position, item_type, agent_name, message_json, summary_text, model, usage_json) VALUES (?1, ?2, 'message', ?3, ?4, ?5, ?6, '')",
            params![
                sid,
                summary_pos,
                agent_name,
                summary_msg_json,
                summary_text,
                active_model
            ],
        )?;
        tx.commit()
    })
    .map_err(|e| {
        if e.contains("no rows") || e.contains("QueryReturnedNoRows") {
            "Oturum artık mevcut değil; sıkıştırma iptal edildi.".to_string()
        } else if e.contains("InvalidQuery") || e.contains("Query is not read-only") {
            "Oturum sıkıştırma sırasında değişti; işlem güvenli şekilde iptal edildi.".to_string()
        } else {
            e
        }
    })
}

fn redact_messages_for_cloud(msgs: &[Value]) -> Vec<Value> {
    msgs.iter()
        .map(|m| {
            let mut cloned = m.clone();
            if let Some(c) = cloned.get("content").and_then(|v| v.as_str()) {
                cloned["content"] = Value::String(minus_browser::redact_sensitive_text(c));
            }
            if let Some(tcs) = cloned.get_mut("tool_calls").and_then(|v| v.as_array_mut()) {
                for tc in tcs {
                    if let Some(func) = tc.get_mut("function").and_then(|v| v.as_object_mut())
                        && let Some(args_str) = func.get("arguments").and_then(|v| v.as_str())
                    {
                        func.insert(
                            "arguments".to_string(),
                            Value::String(minus_browser::redact_sensitive_text(args_str)),
                        );
                    }
                }
            }
            cloned
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{plan_compact_split, redact_messages_for_cloud, CompactPlan};
    use serde_json::json;

    fn row(pos: i64, role: &str) -> (i64, String) {
        (pos, format!(r#"{{"role":"{role}","content":"x"}}"#))
    }

    #[test]
    fn redact_messages_for_cloud_masks_content_and_tool_call_arguments() {
        let fake_key = format!("sk-{}{}", "proj1234567890", "abcdefghij1234567890");
        let msgs = vec![json!({
            "role": "assistant",
            "content": format!("anahtar: {fake_key}"),
            "tool_calls": [{
                "id": "call_1",
                "type": "function",
                "function": {
                    "name": "http_get",
                    "arguments": format!(r#"{{"token":"{fake_key}"}}"#)
                }
            }]
        })];
        let redacted = redact_messages_for_cloud(&msgs);
        let c = redacted[0]["content"].as_str().unwrap();
        let a = redacted[0]["tool_calls"][0]["function"]["arguments"].as_str().unwrap();
        assert!(!c.contains(&fake_key), "content maskelenmeli: {c}");
        assert!(!a.contains(&fake_key), "tool_calls arguments maskelenmeli: {a}");
    }

    #[test]
    fn compact_split_aligns_backward_to_user_turn() {
        let rows = vec![
            row(0, "user"),
            row(1, "assistant"),
            row(2, "user"),
            row(3, "assistant"),
            row(4, "tool"),
            row(5, "assistant"),
            row(6, "tool"),
            row(7, "assistant"),
            row(8, "assistant"),
        ];
        assert_eq!(plan_compact_split(&rows, 6), Some(CompactPlan::SplitAt(2)));
    }

    #[test]
    fn compact_split_preserves_single_active_user_and_compacts_tool_bloat() {
        let rows = vec![
            row(0, "user"),
            row(1, "assistant"),
            row(2, "tool"),
            row(3, "assistant"),
            row(4, "tool"),
            row(5, "assistant"),
            row(6, "tool"),
            row(7, "assistant"),
            row(8, "assistant"),
        ];
        assert_eq!(
            plan_compact_split(&rows, 6),
            Some(CompactPlan::PreserveUser { user_idx: 0, target: 3 })
        );
    }

    #[test]
    fn compact_split_preserves_only_user_after_old_summary() {
        let rows = vec![
            row(0, "assistant"),
            row(1, "user"),
            row(2, "assistant"),
            row(3, "tool"),
            row(4, "assistant"),
            row(5, "tool"),
            row(6, "assistant"),
            row(7, "tool"),
            row(8, "assistant"),
            row(9, "assistant"),
        ];
        assert_eq!(
            plan_compact_split(&rows, 6),
            Some(CompactPlan::PreserveUser { user_idx: 1, target: 4 })
        );
    }

    #[test]
    fn compact_split_preserve_user_never_lands_on_orphan_tool() {
        let rows = vec![
            row(0, "user"),
            row(1, "assistant"),
            row(2, "tool"),
            row(3, "assistant"),
            row(4, "tool"), // target = 10 - 6 = 4 (tool!) -> 5'e kaymalı!
            row(5, "assistant"),
            row(6, "tool"),
            row(7, "assistant"),
            row(8, "tool"),
            row(9, "assistant"),
        ];
        assert_eq!(
            plan_compact_split(&rows, 6),
            Some(CompactPlan::PreserveUser { user_idx: 0, target: 5 })
        );
    }

    #[test]
    fn compact_split_aligns_forward_when_no_prior_user_after_zero() {
        let rows = vec![
            row(0, "user"),
            row(1, "assistant"),
            row(2, "tool"),
            row(3, "assistant"),
            row(4, "tool"),
            row(5, "assistant"),
            row(6, "user"),
            row(7, "assistant"),
        ];
        assert_eq!(plan_compact_split(&rows, 6), Some(CompactPlan::SplitAt(6)));
    }

    #[test]
    fn compact_split_never_collides_when_single_user_at_target_after_old_summary() {
        let rows = vec![
            row(0, "assistant"),
            row(1, "user"),
            row(2, "assistant"),
            row(3, "tool"),
            row(4, "assistant"),
            row(5, "tool"),
            row(6, "assistant"),
        ];
        assert_eq!(plan_compact_split(&rows, 6), None);
    }

    #[test]
    fn compact_split_trims_huge_active_user_turn_instead_of_keeping_all() {
        let mut rows = vec![row(0, "user"), row(1, "assistant"), row(2, "user")];
        for i in 3..25i64 {
            rows.push(row(i, if i % 2 == 1 { "assistant" } else { "tool" }));
        }
        // 25 öğe, prev_user=2 -> son tur 23 öğe (> keep_recent*2=12); target=19 (assistant)
        assert_eq!(
            plan_compact_split(&rows, 6),
            Some(CompactPlan::PreserveUser { user_idx: 2, target: 19 })
        );
    }

    #[test]
    fn compact_session_guard_rejects_concurrent_duplicate_lock() {
        let g1 = super::CompactSessionGuard::try_acquire("lock_test_sid");
        assert!(g1.is_some());
        assert!(super::is_session_compacting("lock_test_sid"));
        assert!(super::CompactSessionGuard::try_acquire("lock_test_sid").is_none());
        drop(g1);
        assert!(!super::is_session_compacting("lock_test_sid"));
        assert!(super::CompactSessionGuard::try_acquire("lock_test_sid").is_some());
    }

    #[test]
    fn compact_split_rejects_all_tool_tail_instead_of_orphaning_last_tool() {
        let rows = vec![
            row(0, "user"),
            row(1, "assistant"),
            row(2, "tool"),
            row(3, "tool"),
            row(4, "tool"),
            row(5, "tool"),
            row(6, "tool"),
            row(7, "tool"),
        ];
        // target=2 (tool), sonuna kadar tamamı tool -> yetim tool bırakmak yerine None dönmeli
        assert_eq!(plan_compact_split(&rows, 6), None);
    }
}


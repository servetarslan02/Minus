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
    let status = match q.get("status").map(String::as_str) {
        Some("archived") => "archived",
        Some("superseded") => "superseded",
        _ => "active",
    };
    let global_only = workspace == "__global__";
    let scope = if global_only { String::new() } else { workspace };
    let found = if limit > 0 && status == "active" && !search.trim().is_empty() {
        Some(crate::memory::search(&crate::memory::Memory::new(&state.paths), &search, &cat, &scope, limit).await)
    } else {
        None
    };
    let res = tokio::task::spawn_blocking(move || {
    let mut items = found.unwrap_or_else(|| {
        let needle = minus_memory::normalize_tr_lower(search.trim());
        let mut all = list_memories_scoped(&state.paths.memory_db, &cat, &scope, status, if limit == 0 { 0 } else { 5000 });
        all.retain(|m| needle.is_empty() || minus_memory::normalize_tr_lower(m["content"].as_str().unwrap_or("")).contains(&needle));
        all
    });
    if global_only {
        items.retain(|m| m["workspace"].as_str().unwrap_or("").trim().is_empty());
    }
    items.truncate(limit);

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
    let res = tokio::task::spawn_blocking(move || {
        add_memory_scoped(&db, &content, &category, &keywords, importance, &workspace)
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));
    match res {
        Ok(id) => {
            crate::memory::index_in_background(crate::memory::Memory::new(&state.paths));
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
    let res = tokio::task::spawn_blocking(move || -> Result<Vec<String>, String> {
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
        Ok(removed) => {
            let deleted = usize::from(!removed.is_empty());
            crate::memory::refresh_summary_in_background(crate::memory::Memory::new(&state.paths), deleted > 0);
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
    let items = crate::memory::search(&crate::memory::Memory::new(&state.paths), &query, "", &workspace, limit).await;
    let (db, used) = (state.paths.memory_db.clone(), items.clone());
    let _ = tokio::task::spawn_blocking(move || crate::memory::mark_used(&db, &used)).await;
    Json(json!({ "ok": true, "items": items, "count": items.len() })).into_response()
}

/// Kaydı arşive kaldırır (`archived: true`) ya da geri alır.
pub(super) async fn api_memory_archive(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<i64>,
    Json(body): Json<Value>,
) -> Response {
    let archived = body["archived"].as_bool().unwrap_or(true);
    let memory = crate::memory::Memory::new(&state.paths);
    let db = memory.db.clone();
    let result = tokio::task::spawn_blocking(move || minus_memory::set_memory_archived(&db, id, archived)).await.unwrap_or_else(|e| Err(e.to_string()));
    match result {
        Ok(true) => {
            crate::memory::index_in_background(memory.clone());
            crate::memory::refresh_summary_in_background(memory, false);
            Json(json!({ "ok": true, "id": id, "archived": archived })).into_response()
        }
        Ok(false) => (StatusCode::NOT_FOUND, Json(json!({ "ok": false, "error": "Kayıt bulunamadı ya da zaten bu durumda." }))).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "ok": false, "error": e }))).into_response(),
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

/// Önemi düşük ve uzun süredir kullanılmayan kayıtları arşive kaldırır; `dry_run` yalnızca sayar.
pub(super) async fn api_memory_prune(State(state): State<Arc<AppState>>, Json(body): Json<Value>) -> Response {
    let max_age_days = body["max_age_days"].as_i64().unwrap_or(30).clamp(1, 3650);
    let max_importance = body["max_importance"].as_f64().filter(|v| v.is_finite()).unwrap_or(0.4).clamp(0.0, 1.0);
    let dry_run = body["dry_run"].as_bool().unwrap_or(false);
    let db = state.paths.memory_db.clone();
    let result = tokio::task::spawn_blocking(move || prune_old_memories(&db, max_age_days, max_importance, dry_run)).await.unwrap_or_else(|e| Err(e.to_string()));
    match result {
        Ok(count) => Json(json!({
            "ok": true,
            "dry_run": dry_run,
            "would_archive": if dry_run { count } else { 0 },
            "archived": if dry_run { 0 } else { count },
            "max_age_days": max_age_days,
            "max_importance": max_importance
        }))
        .into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "ok": false, "error": e }))).into_response(),
    }
}

pub(super) async fn api_memory_session_start(State(state): State<Arc<AppState>>) -> Response {
    let db = state.paths.memory_db.clone();
    match tokio::task::spawn_blocking(move || build_session_start_context(&db, "")).await {
        Ok(context) => Json(json!({ "ok": true, "context": context })).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": format!("Oturum başlangıç bağlamı oluşturulamadı: {e}") })),
        )
            .into_response(),
    }
}

pub(super) async fn api_memory_prompt_hook(State(state): State<Arc<AppState>>, Json(body): Json<Value>) -> Response {
    let prompt = body["prompt"].as_str().unwrap_or("").to_string();
    let vector = crate::memory::query_vector(&crate::memory::Memory::new(&state.paths), &prompt).await;
    let used_embedding = vector.is_some();
    let db = state.paths.memory_db.clone();
    match tokio::task::spawn_blocking(move || build_prompt_context(&db, &prompt, "", vector.as_ref(), &|_| false).0).await {
        Ok(context) => Json(json!({ "ok": true, "context": context, "used_embedding": used_embedding })).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "ok": false, "error": e.to_string() }))).into_response(),
    }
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
            let cleaned: Vec<String> = ids.iter().filter_map(|id| id.as_str().map(str::to_string)).collect();
            forget_session_summaries(&state_clean.paths, &cleaned);
            let mut m_guard = state_clean.metrics_lock.lock().unwrap_or_else(|e| e.into_inner());
            let mut metrics = load_web_metrics(&state_clean.paths.web_metrics_json);
            let mut metrics_changed = false;
            let rag = RagStore::new(&state_clean.paths.data_dir);
            for id_val in ids {
                if let Some(sid) = id_val.as_str() {
                    let _ = rag.forget(&minus_rag::conversation_path(sid));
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
        let out = clean_old_images(&session_db, max_age_hours, session_id.as_deref(), minus_memory::Images::All);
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
    let (db, sid_check) = (state.paths.session_db.clone(), sid.clone());
    if !tokio::task::spawn_blocking(move || session_exists_in_db(&db, &sid_check)).await.unwrap_or(false) {
        return (StatusCode::NOT_FOUND, Json(json!({ "ok": false, "compacted": false, "error": "Oturum bulunamadı." }))).into_response();
    }
    match chat::compaction::compact_now(&state, &sid).await {
        Ok(Some(done)) => Json(json!({
            "ok": true,
            "compacted": true,
            "removed_items": done.removed,
            "kept_items": done.kept,
            "source": done.source,
            "summary": done.block,
            "new_context_len": done.context_len
        }))
        .into_response(),
        Ok(None) => Json(json!({ "ok": true, "compacted": false, "reason": "Sohbet henüz özetlenecek kadar uzun değil." })).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "ok": false, "compacted": false, "error": e }))).into_response(),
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

pub(super) fn redact_messages_for_cloud(msgs: &[Value]) -> Vec<Value> {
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
    use super::redact_messages_for_cloud;
    use serde_json::json;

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
    fn compact_session_guard_rejects_concurrent_duplicate_lock() {
        let g1 = super::CompactSessionGuard::try_acquire("lock_test_sid");
        assert!(g1.is_some());
        assert!(super::is_session_compacting("lock_test_sid"));
        assert!(super::CompactSessionGuard::try_acquire("lock_test_sid").is_none());
        drop(g1);
        assert!(!super::is_session_compacting("lock_test_sid"));
        assert!(super::CompactSessionGuard::try_acquire("lock_test_sid").is_some());
    }
}

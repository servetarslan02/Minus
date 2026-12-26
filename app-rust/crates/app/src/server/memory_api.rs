use super::*;
pub(super) async fn api_memory_list(
    State(state): State<Arc<AppState>>,
    Query(q): Query<HashMap<String, String>>,
) -> Json<Value> {
    let search = q.get("q").cloned().unwrap_or_default();
    let cat = q.get("category").cloned().unwrap_or_default();
    let res = tokio::task::spawn_blocking(move || {
    let items = list_memories(&state.paths.memory_db, &search, &cat, 200);

    let mut memory_items_count: i64 = items.len() as i64;
    let mut episodes_count: i64 = 0;
    let mut categories: Vec<Value> = Vec::new();
    let mut episodes: Vec<Value> = Vec::new();

    if state.paths.memory_db.exists() {
        if let Ok(conn) = open_sqlite_ro(&state.paths.memory_db) {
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
                ) {
                    if let Ok(rows) = stmt.query_map([], |r| {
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
                if let Ok(mut stmt) = conn.prepare(
                    "SELECT id, COALESCE(title, ''), COALESCE(summary, ''), COALESCE(event_date, ''), COALESCE(created_at, '') FROM episodes ORDER BY id DESC LIMIT 100",
                ) {
                    if let Ok(rows) = stmt.query_map([], |r| {
                        Ok(json!({
                            "id": r.get::<_, i64>(0).unwrap_or(0),
                            "title": r.get::<_, String>(1).unwrap_or_default(),
                            "summary": r.get::<_, String>(2).unwrap_or_default(),
                            "event_date": r.get::<_, String>(3).unwrap_or_default(),
                            "created_at": r.get::<_, String>(4).unwrap_or_default(),
                        }))
                    }) {
                        for row in rows.flatten() {
                            episodes.push(row);
                        }
                    }
                }
            }
        }
    }

    let mut sessions_count: i64 = 0;
    if state.paths.session_db.exists() {
        if let Ok(conn) = open_sqlite_ro(&state.paths.session_db) {
            if let Ok(c) = conn.query_row("SELECT COUNT(*) FROM sessions", [], |r| r.get::<_, i64>(0)) {
                sessions_count = c;
            }
        }
    }

    let size_mb = fs::metadata(&state.paths.memory_db)
        .map(|m| ((m.len() as f64 / (1024.0 * 1024.0)) * 100.0).round() / 100.0)
        .unwrap_or(0.0);

    let mut backups: Vec<Value> = Vec::new();
    if let Some(backup_dir) = state.paths.memory_db.parent().map(|p| p.join("yedekler")) {
        if let Ok(rd) = fs::read_dir(&backup_dir) {
            for ent in rd.flatten() {
                let name = ent.file_name().to_string_lossy().to_string();
                let meta = ent.metadata().ok();
                let sz_mb = meta
                    .as_ref()
                    .map(|m| {
                        if m.is_file() {
                            ((m.len() as f64 / (1024.0 * 1024.0)) * 100.0).round() / 100.0
                        } else {
                            0.0
                        }
                    })
                    .unwrap_or(0.0);
                let modified = meta
                    .and_then(|m| m.modified().ok())
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_secs() as i64)
                    .unwrap_or(0);
                backups.push(json!({
                    "name": name,
                    "size_mb": sz_mb,
                    "modified": modified
                }));
            }
            backups.sort_by(|a, b| {
                b.get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .cmp(a.get("name").and_then(|v| v.as_str()).unwrap_or(""))
            });
        }
    }

    json!({
        "items": items,
        "count": items.len(),
        "stats": {
            "memory_items": memory_items_count,
            "episodes": episodes_count,
            "sessions": sessions_count,
            "size_mb": size_mb
        },
        "categories": categories,
        "episodes": episodes,
        "backups": backups
    })
    })
    .await
    .unwrap_or_else(|_| json!({ "items": [], "count": 0, "stats": {}, "categories": [], "episodes": [], "backups": [] }));
    Json(res)
}

pub(super) async fn api_memory_add(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Response {
    let content = body.get("content").and_then(|v| v.as_str()).unwrap_or("").trim();
    if content.is_empty() {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "İçerik boş" }))).into_response();
    }
    let category = body.get("category").and_then(|v| v.as_str()).unwrap_or("genel");
    let keywords = body.get("keywords").and_then(|v| v.as_str()).unwrap_or("");
    let importance = body.get("importance").and_then(|v| v.as_f64()).unwrap_or(0.8);
    let workspace = body.get("workspace").and_then(|v| v.as_str()).unwrap_or("");
    match add_memory_scoped(&state.paths.memory_db, content, category, keywords, importance, workspace) {
        Ok(id) => Json(json!({ "ok": true, "id": id })).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e }))).into_response(),
    }
}

pub(super) async fn api_memory_del(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<i64>,
) -> Response {
    match delete_memory(&state.paths.memory_db, id) {
        Ok(deleted) => Json(json!({ "ok": true, "deleted": deleted })).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "ok": false, "error": e }))).into_response(),
    }
}

pub(super) async fn api_memory_context(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Json<Value> {
    let query = body.get("query").and_then(|v| v.as_str()).unwrap_or("");
    let limit = body.get("limit").and_then(|v| v.as_u64()).unwrap_or(5) as usize;
    let items = build_auto_context(&state.paths.memory_db, query, limit);
    Json(json!({ "ok": true, "items": items, "count": items.len() }))
}

pub(super) async fn api_memory_backup(State(state): State<Arc<AppState>>) -> Response {
    let backup_dir = state
        .paths
        .memory_db
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("yedekler");
    match backup_memory_db(&state.paths.memory_db, &backup_dir) {
        Ok(path) => Json(json!({ "ok": true, "path": path })).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "ok": false, "error": e }))).into_response(),
    }
}

pub(super) async fn api_memory_prune(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Json<Value> {
    let max_age_days = body.get("max_age_days").and_then(|v| v.as_i64()).unwrap_or(30);
    let max_importance = body.get("max_importance").and_then(|v| v.as_f64()).unwrap_or(0.4);
    let deleted = prune_old_memories(&state.paths.memory_db, max_age_days, max_importance);
    Json(json!({ "ok": true, "deleted": deleted, "max_age_days": max_age_days, "max_importance": max_importance }))
}

pub(super) async fn api_memory_session_start(State(state): State<Arc<AppState>>) -> Json<Value> {
    let context = build_session_start_context(&state.paths.memory_db);
    Json(json!({ "ok": true, "context": context }))
}

pub(super) async fn api_memory_prompt_hook(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Json<Value> {
    let prompt = body.get("prompt").and_then(|v| v.as_str()).unwrap_or("");
    let context = build_prompt_context(&state.paths.memory_db, prompt);
    Json(json!({ "ok": true, "context": context }))
}

pub(super) async fn api_sessions_retention(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Json<Value> {
    let max_age_days = body.get("max_age_days").and_then(|v| v.as_i64()).unwrap_or(15);
    let dry_run = body.get("dry_run").and_then(|v| v.as_bool()).unwrap_or(true);
    let backup_dir = state
        .paths
        .session_db
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("yedekler");
    Json(retention_clean_sessions(
        &state.paths.session_db,
        &backup_dir,
        max_age_days,
        dry_run,
    ))
}

pub(super) async fn api_sessions_clean_images(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Json<Value> {
    let max_age_hours = body.get("max_age_hours").and_then(|v| v.as_f64()).unwrap_or(24.0);
    let session_id = body.get("session_id").and_then(|v| v.as_str());
    Json(clean_old_images(
        &state.paths.session_db,
        max_age_hours,
        session_id,
    ))
}

pub(super) async fn api_compact_session(
    State(state): State<Arc<AppState>>,
    AxumPath(sid): AxumPath<String>,
    body: Option<Json<Value>>,
) -> Json<Value> {
    let keep_recent = body
        .as_ref()
        .and_then(|b| b.get("keep_recent"))
        .and_then(|v| v.as_u64())
        .unwrap_or(6) as usize;
    let max_chars = body
        .as_ref()
        .and_then(|b| b.get("max_chars"))
        .and_then(|v| v.as_u64())
        .unwrap_or(2200) as usize;

    if !state.paths.session_db.exists() {
        return Json(json!({ "ok": false, "compacted": false, "error": "session.db bulunamadı." }));
    }

    let rows: Vec<(i64, String)> = {
        let Ok(conn) = open_sqlite_ro(&state.paths.session_db) else {
            return Json(json!({ "ok": false, "compacted": false, "error": "session.db açılamadı." }));
        };
        let Ok(mut stmt) = conn.prepare(
            "SELECT position, message_json FROM session_items WHERE session_id = ?1 AND item_type = 'message' ORDER BY position ASC",
        ) else {
            return Json(json!({ "ok": false, "compacted": false, "error": "Sorgu hazırlanamadı." }));
        };
        stmt.query_map(params![sid], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, Option<String>>(1)?.unwrap_or_default()))
        })
        .ok()
        .map(|it| it.flatten().collect())
        .unwrap_or_default()
    };

    if rows.len() <= keep_recent {
        return Json(json!({
            "ok": true,
            "compacted": false,
            "reason": format!("Oturum zaten kısa ({} ≤ {} öğe).", rows.len(), keep_recent)
        }));
    }

    let split_idx = rows.len() - keep_recent;
    let older = &rows[..split_idx];
    let first_kept_pos = rows[split_idx].0;

    let mut older_msgs: Vec<Value> = Vec::new();
    for (_, raw) in older {
        if let Ok(v) = serde_json::from_str::<Value>(raw) {
            let role = v.get("role").and_then(|x| x.as_str()).unwrap_or("");
            let content = extract_message_content_text(&v);
            if (role == "user" || role == "assistant") && !content.trim().is_empty() {
                older_msgs.push(json!({ "role": role, "content": content }));
            }
        }
    }

    let llm_base = if port_open(state.paths.strata_port) {
        state.paths.strata_base()
    } else {
        format!("http://127.0.0.1:{}", state.paths.llama_port)
    };
    let (active_model, agent_name, _) = read_active_model_from_yaml(&state.paths.qwen_yaml);
    let model_opt = body
        .as_ref()
        .and_then(|b| b.get("model"))
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| if active_model.is_empty() { None } else { Some(active_model.clone()) });

    let (summary, source) =
        generate_summary_via_llm(&state.http, &llm_base, model_opt.as_deref(), &older_msgs, max_chars).await;
    let summary_text = format!("[Bağlam Sıkıştırma Özeti]\n\n{summary}");
    let summary_msg = json!({ "role": "assistant", "content": summary_text });
    let summary_pos = (first_kept_pos - 1).max(0);
    let est_tok = estimate_tokens(&summary_text);

    let write_res = with_db_write(&state.paths.session_db, |conn| {
        let tx = conn.transaction()?;
        tx.execute(
            "DELETE FROM session_items WHERE session_id = ?1 AND position < ?2",
            params![sid, first_kept_pos],
        )?;
        // Shift if summary_pos collides (e.g. first_kept_pos == 0)
        if first_kept_pos <= 0 {
            tx.execute(
                "UPDATE session_items SET position = position + 1 WHERE session_id = ?1",
                params![sid],
            )?;
        }
        tx.execute(
            "INSERT INTO session_items (session_id, position, item_type, agent_name, message_json, summary_text, model, usage_json) VALUES (?1, ?2, 'message', ?3, ?4, ?5, ?6, '')",
            params![
                sid,
                summary_pos,
                agent_name,
                summary_msg.to_string(),
                summary,
                active_model
            ],
        )?;
        tx.commit()
    });

    match write_res {
        Ok(()) => Json(json!({
            "ok": true,
            "compacted": true,
            "removed_items": older.len(),
            "kept_items": keep_recent,
            "source": source,
            "summary": summary,
            "summary_tokens": est_tok
        })),
        Err(e) => Json(json!({ "ok": false, "compacted": false, "error": e })),
    }
}

/// Otomatik Kademe-2 sıkıştırmasını `session.db` içine kalıcı olarak yazar;
/// böylece sonraki turlarda eski şişkin mesajlar geri yüklenmez ve KV-cache korunur.
pub(super) fn persist_compacted_summary_to_db(
    session_db: &Path,
    sid: &str,
    agent_name: &str,
    active_model: &str,
    keep_recent: usize,
    summary: &str,
) -> Result<usize, String> {
    if !session_db.exists() || summary.trim().is_empty() {
        return Ok(0);
    }
    let rows: Vec<i64> = {
        let conn = open_sqlite_ro(session_db).map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT position FROM session_items WHERE session_id = ?1 AND item_type = 'message' ORDER BY position ASC",
            )
            .map_err(|e| e.to_string())?;
        stmt.query_map(params![sid], |r| r.get::<_, i64>(0))
            .map_err(|e| e.to_string())?
            .flatten()
            .collect()
    };
    if rows.len() <= keep_recent {
        return Ok(0);
    }
    let split_idx = rows.len() - keep_recent;
    let first_kept_pos = rows[split_idx];
    let summary_text = format!("[Otomatik Bağlam Sıkıştırma Özeti]\n\n{summary}");
    let summary_msg = json!({ "role": "assistant", "content": summary_text });
    let summary_pos = (first_kept_pos - 1).max(0);

    with_db_write(session_db, |conn| {
        let tx = conn.transaction()?;
        tx.execute(
            "DELETE FROM session_items WHERE session_id = ?1 AND position < ?2",
            params![sid, first_kept_pos],
        )?;
        if first_kept_pos <= 0 {
            tx.execute(
                "UPDATE session_items SET position = position + 1 WHERE session_id = ?1",
                params![sid],
            )?;
        }
        tx.execute(
            "INSERT INTO session_items (session_id, position, item_type, agent_name, message_json, summary_text, model, usage_json) VALUES (?1, ?2, 'message', ?3, ?4, ?5, ?6, '')",
            params![
                sid,
                summary_pos,
                agent_name,
                summary_msg.to_string(),
                summary,
                active_model
            ],
        )?;
        tx.commit()
    })?;
    Ok(split_idx)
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
    let max_chars = body
        .get("max_chars")
        .and_then(|v| v.as_u64())
        .unwrap_or(1800) as usize;
    let llm_base = if port_open(state.paths.strata_port) {
        state.paths.strata_base()
    } else {
        format!("http://127.0.0.1:{}", state.paths.llama_port)
    };
    let (active_model, _, _) = read_active_model_from_yaml(&state.paths.qwen_yaml);
    let model_opt = body
        .get("model")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| if active_model.is_empty() { None } else { Some(active_model) });
    let (summary, source) = generate_summary_via_llm(&state.http, &llm_base, model_opt.as_deref(), &messages, max_chars).await;
    Json(json!({
        "ok": true,
        "summary": summary,
        "source": source,
        "estimated_tokens": estimate_tokens(&summary)
    }))
}


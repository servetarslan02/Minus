use super::*;
pub(super) async fn api_list_sessions(
    State(state): State<Arc<AppState>>,
    Query(q): Query<HashMap<String, String>>,
) -> Json<Value> {
    let query = q.get("q").cloned().unwrap_or_default();
    let limit = q
        .get("limit")
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(120);
    let res = tokio::task::spawn_blocking(move || {
    let running_ids: std::collections::HashSet<String> = {
        let map = state.active_streams.lock().unwrap_or_else(|e| e.into_inner());
        map.iter()
            .filter_map(|(sid, job)| {
                let inner = job.inner.lock().unwrap_or_else(|e| e.into_inner());
                if !inner.done {
                    Some(sid.clone())
                } else {
                    None
                }
            })
            .collect()
    };
    let mut out = Vec::new();
    if state.paths.session_db.exists() {
        let metrics_map = {
            let _g = state.metrics_lock.lock().unwrap_or_else(|e| e.into_inner());
            load_web_metrics(&state.paths.web_metrics_json)
        };
        if let Ok(conn) = open_sqlite_ro(&state.paths.session_db) {
            let sql = if query.is_empty() {
                "SELECT s.id, s.title, s.created_at, s.input_tokens, s.output_tokens, s.cost, s.working_dir, s.starred, s.safety_policy, s.origin, (SELECT COUNT(*) FROM session_items i WHERE i.session_id = s.id) AS item_count, (SELECT i.usage_json FROM session_items i WHERE i.session_id = s.id AND i.usage_json IS NOT NULL AND i.usage_json != '' ORDER BY i.position DESC LIMIT 1) AS last_usage_json FROM sessions s ORDER BY s.starred DESC, s.created_at DESC LIMIT ?1"
            } else {
                "SELECT s.id, s.title, s.created_at, s.input_tokens, s.output_tokens, s.cost, s.working_dir, s.starred, s.safety_policy, s.origin, (SELECT COUNT(*) FROM session_items i WHERE i.session_id = s.id) AS item_count, (SELECT i.usage_json FROM session_items i WHERE i.session_id = s.id AND i.usage_json IS NOT NULL AND i.usage_json != '' ORDER BY i.position DESC LIMIT 1) AS last_usage_json FROM sessions s WHERE s.title LIKE ?1 OR s.working_dir LIKE ?1 OR s.id LIKE ?1 ORDER BY s.starred DESC, s.created_at DESC LIMIT ?2"
            };
            if let Ok(mut stmt) = conn.prepare(sql) {
                let mapper = |r: &rusqlite::Row<'_>| -> rusqlite::Result<Value> {
                    let id: String = r.get(0)?;
                    let title: Option<String> = r.get(1)?;
                    let created_at: Option<String> = r.get(2)?;
                    let input_tokens: i64 = r.get::<_, Option<i64>>(3)?.unwrap_or(0);
                    let output_tokens: i64 = r.get::<_, Option<i64>>(4)?.unwrap_or(0);
                    let cost: f64 = r.get::<_, Option<f64>>(5)?.unwrap_or(0.0);
                    let working_dir: Option<String> = r.get(6)?;
                    let starred: i64 = r.get::<_, Option<i64>>(7)?.unwrap_or(0);
                    let safety_policy: Option<String> = r.get(8)?;
                    let origin: Option<String> = r.get(9)?;
                    let item_count: i64 = r.get::<_, Option<i64>>(10)?.unwrap_or(0);
                    let last_usage_raw: Option<String> = r.get(11)?;

                    let mut ctx_len = metrics_map
                        .get(&id)
                        .and_then(|v| v.get("context_len"))
                        .and_then(|v| v.as_i64())
                        .unwrap_or(0);
                    if ctx_len == 0 {
                        if let Some(raw) = last_usage_raw {
                            if let Ok(lu) = serde_json::from_str::<Value>(&raw) {
                                ctx_len = lu
                                    .get("context_length")
                                    .or_else(|| lu.get("input_tokens"))
                                    .and_then(|v| v.as_i64())
                                    .unwrap_or(0);
                            }
                        }
                    }

                    let is_running = running_ids.contains(&id);
                    Ok(json!({
                        "id": id,
                        "title": title,
                        "created_at": created_at,
                        "input_tokens": input_tokens,
                        "output_tokens": output_tokens,
                        "cost": cost,
                        "working_dir": working_dir,
                        "starred": starred,
                        "safety_policy": safety_policy,
                        "origin": origin,
                        "item_count": item_count,
                        "context_len": ctx_len,
                        "running": is_running
                    }))
                };
                if query.is_empty() {
                    if let Ok(rows) = stmt.query_map(params![limit], mapper) {
                        for row in rows.flatten() {
                            out.push(row);
                        }
                    }
                } else {
                    let like = format!("%{query}%");
                    if let Ok(rows) = stmt.query_map(params![like, limit], mapper) {
                        for row in rows.flatten() {
                            out.push(row);
                        }
                    }
                }
            }
        }
    }
    json!({
        "sessions": out,
        "agent_running": port_open(state.paths.agent_api_port)
    })
    })
    .await
    .unwrap_or_else(|_| json!({ "sessions": [], "agent_running": false }));
    Json(res)
}

pub(super) async fn api_create_session(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Response {
    let wd = body
        .get("working_dir")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .unwrap_or_else(|| state.paths.root.to_string_lossy().to_string());
    static SESSION_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = SESSION_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let sid = format!("{:x}-{:x}-{:x}", now_ms(), std::process::id(), seq);
    if let Some(parent) = state.paths.session_db.parent() {
        let _ = fs::create_dir_all(parent);
    }
    match with_db_write(&state.paths.session_db, |conn| {
        conn.execute(
            "INSERT OR IGNORE INTO sessions (id, created_at, title, working_dir) VALUES (?1, strftime('%Y-%m-%dT%H:%M:%SZ', 'now'), '', ?2)",
            params![sid, wd],
        )?;
        Ok(())
    }) {
        Ok(()) => (
            StatusCode::OK,
            Json(json!({
                "id": sid,
                "title": "",
                "working_dir": wd
            })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": e })),
        )
            .into_response(),
    }
}

pub(super) fn strip_heavy_base64_for_ui(val: &mut Value) {
    match val {
        Value::Object(map) => {
            if let Some(Value::Array(parts)) = map.get_mut("multi_content") {
                for part in parts.iter_mut() {
                    if let Some(obj) = part.as_object_mut() {
                        let is_img = obj
                            .get("type")
                            .and_then(|v| v.as_str())
                            .map(|t| t != "text")
                            .unwrap_or(false);
                        if is_img {
                            obj.remove("image_url");
                            obj.remove("data");
                            obj.remove("base64");
                            obj.insert("stripped".to_string(), Value::Bool(true));
                        }
                    }
                }
            }
            for (k, v) in map.iter_mut() {
                if k == "multi_content" {
                    continue;
                }
                strip_heavy_base64_for_ui(v);
            }
        }
        Value::Array(arr) => {
            for item in arr.iter_mut() {
                strip_heavy_base64_for_ui(item);
            }
        }
        Value::String(s) => {
            if s.len() > 16_384 && (s.starts_with("data:image/") || s.contains(";base64,")) {
                *s = "[Görsel]".to_string();
            }
        }
        _ => {}
    }
}

pub(super) async fn api_get_session(
    State(state): State<Arc<AppState>>,
    AxumPath(sid): AxumPath<String>,
    Query(q): Query<HashMap<String, String>>,
) -> Json<Value> {
    let limit = q
        .get("limit")
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(300)
        .clamp(1, 2000);
    let res = tokio::task::spawn_blocking(move || {
    let mut payload = json!({
        "session": Value::Null,
        "messages": [],
        "turn_metrics": [],
        "context_len": 0,
        "active_stream": false
    });

    if state.paths.session_db.exists() {
        let metrics_map = {
            let _g = state.metrics_lock.lock().unwrap_or_else(|e| e.into_inner());
            load_web_metrics(&state.paths.web_metrics_json)
        };
        if let Ok(conn) = open_sqlite_ro(&state.paths.session_db) {
            let sess = conn
                .query_row(
                    "SELECT id, title, created_at, input_tokens, output_tokens, cost, working_dir, starred FROM sessions WHERE id = ?1",
                    params![sid],
                    |r| {
                        Ok(json!({
                            "id": r.get::<_, String>(0)?,
                            "title": r.get::<_, Option<String>>(1)?,
                            "created_at": r.get::<_, Option<String>>(2)?,
                            "input_tokens": r.get::<_, Option<i64>>(3)?.unwrap_or(0),
                            "output_tokens": r.get::<_, Option<i64>>(4)?.unwrap_or(0),
                            "cost": r.get::<_, Option<f64>>(5)?.unwrap_or(0.0),
                            "working_dir": r.get::<_, Option<String>>(6)?,
                            "starred": r.get::<_, Option<i64>>(7)?.unwrap_or(0)
                        }))
                    },
                )
                .ok();

            if let Some(s) = sess {
                let mut items = Vec::new();
                if let Ok(mut stmt) = conn.prepare(
                    "SELECT id, position, item_type, agent_name, message_json, summary_text, model, usage_json FROM session_items WHERE session_id = ?1 ORDER BY position DESC LIMIT ?2",
                ) {
                    if let Ok(rows) = stmt.query_map(params![sid, limit], |r| {
                        let msg_raw: Option<String> = r.get(4)?;
                        let usage_raw: Option<String> = r.get(7)?;
                        let mut msg = msg_raw.and_then(|s| serde_json::from_str::<Value>(&s).ok()).unwrap_or(Value::Null);
                        strip_heavy_base64_for_ui(&mut msg);
                        let usage = usage_raw.and_then(|s| serde_json::from_str::<Value>(&s).ok()).unwrap_or(Value::Null);
                        let item_id = match r.get_ref(0) {
                            Ok(rusqlite::types::ValueRef::Integer(i)) => json!(i),
                            Ok(rusqlite::types::ValueRef::Text(t)) => json!(String::from_utf8_lossy(t).to_string()),
                            _ => Value::Null,
                        };
                        Ok(json!({
                            "id": item_id,
                            "position": r.get::<_, i64>(1)?,
                            "item_type": r.get::<_, Option<String>>(2)?,
                            "agent_name": r.get::<_, Option<String>>(3)?,
                            "message": msg,
                            "summary_text": r.get::<_, Option<String>>(5)?,
                            "model": r.get::<_, Option<String>>(6)?,
                            "usage": usage
                        }))
                    }) {
                        for row in rows.flatten() {
                            items.push(row);
                        }
                    }
                }
                items.reverse();
                let m_entry = metrics_map.get(&sid);
                let turns = m_entry
                    .and_then(|v| v.get("turns"))
                    .cloned()
                    .unwrap_or(json!([]));
                let ctx_len = m_entry
                    .and_then(|v| v.get("context_len"))
                    .and_then(|v| v.as_i64())
                    .unwrap_or(0);
                payload["session"] = s;
                payload["messages"] = Value::Array(items);
                payload["turn_metrics"] = turns;
                payload["context_len"] = json!(ctx_len);
            }
        }
    }

    if let Some(job) = state.active_streams.lock().unwrap_or_else(|e| e.into_inner()).get(&sid).cloned() {
        let g = job.inner.lock().unwrap_or_else(|e| e.into_inner());
        if !g.done {
            payload["active_stream"] = json!(true);
            payload["stream_start_ts"] = json!(g.start_ts);
            payload["stream_user_text"] = json!(g.user_text);
        }
    }
    let ckpt = GenerationRunStore::new(&state.paths.data_dir).load_latest_checkpoint(&sid);
    payload["latest_checkpoint"] = ckpt.unwrap_or(Value::Null);
    payload
    })
    .await
    .unwrap_or_else(|_| json!({ "session": Value::Null, "messages": [], "turn_metrics": [], "context_len": 0, "active_stream": false }));
    Json(res)
}

pub(super) async fn api_session_checkpoint(
    State(state): State<Arc<AppState>>,
    AxumPath(sid): AxumPath<String>,
) -> Json<Value> {
    let ckpt = GenerationRunStore::new(&state.paths.data_dir).load_latest_checkpoint(&sid);
    Json(json!({
        "ok": true,
        "session_id": sid,
        "checkpoint": ckpt
    }))
}

pub(super) fn session_sandbox_dir(root: &Path, sid: &str) -> Option<PathBuf> {
    let clean = sid.trim();
    if clean.is_empty()
        || clean.len() > 96
        || !clean.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
    {
        return None;
    }
    Some(root.join("calismalar").join("sohbetler").join(clean))
}

fn dir_stats_recursive(dir: &Path) -> (usize, u64) {
    let mut files = 0usize;
    let mut bytes = 0u64;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(entries) = fs::read_dir(&d) else { continue };
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.is_file() {
                files += 1;
                bytes += entry.metadata().map(|m| m.len()).unwrap_or(0);
            }
        }
    }
    (files, bytes)
}

pub(super) async fn api_session_sandbox(
    State(state): State<Arc<AppState>>,
    AxumPath(sid): AxumPath<String>,
) -> Json<Value> {
    let Some(dir) = session_sandbox_dir(&state.paths.root, &sid) else {
        return Json(json!({ "ok": false, "exists": false, "file_count": 0, "total_bytes": 0 }));
    };
    let dir_clone = dir.clone();
    let (exists, file_count, total_bytes) = tokio::task::spawn_blocking(move || {
        if dir_clone.is_dir() {
            let (fc, tb) = dir_stats_recursive(&dir_clone);
            (true, fc, tb)
        } else {
            (false, 0, 0)
        }
    })
    .await
    .unwrap_or((false, 0, 0));
    Json(json!({
        "ok": true,
        "exists": exists,
        "path": dir.display().to_string(),
        "file_count": file_count,
        "total_bytes": total_bytes
    }))
}

pub(super) async fn api_delete_session(
    State(state): State<Arc<AppState>>,
    AxumPath(sid): AxumPath<String>,
    Query(q): Query<HashMap<String, String>>,
) -> Json<Value> {
    let delete_files = q
        .get("delete_files")
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false);
    {
        let _g = state.metrics_lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut m = load_web_metrics(&state.paths.web_metrics_json);
        if m.remove(&sid).is_some() {
            save_web_metrics(&state.paths.web_metrics_json, &m);
        }
    }
    if port_open(state.paths.agent_api_port) {
        let _ = state
            .http
            .delete(format!("{}/api/sessions/{}", state.paths.agent_base(), sid))
            .timeout(Duration::from_secs(5))
            .send()
            .await;
    }
    if state.paths.session_db.exists() {
        let _ = with_db_write(&state.paths.session_db, |conn| {
            let _ = conn.execute("DELETE FROM session_items WHERE session_id = ?1", params![sid]);
            let _ = conn.execute("DELETE FROM sessions WHERE id = ?1", params![sid]);
            Ok(())
        });
    }
    let mut deleted_files = false;
    if delete_files {
        if let Some(dir) = session_sandbox_dir(&state.paths.root, &sid) {
            if dir.is_dir() && fs::remove_dir_all(&dir).is_ok() {
                deleted_files = true;
            }
        }
    }
    Json(json!({ "ok": true, "deleted_files": deleted_files }))
}

pub(super) async fn api_fork_session(
    State(state): State<Arc<AppState>>,
    AxumPath(sid): AxumPath<String>,
    Json(body): Json<Value>,
) -> Response {
    let up_to = body.get("up_to_index").and_then(|v| v.as_i64()).unwrap_or(-1);
    static FORK_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = FORK_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let new_sid = format!("fork-{:x}-{:x}-{:x}", now_ms(), std::process::id(), seq);
    let db_path = state.paths.session_db.clone();
    let default_wd = state.paths.root.to_string_lossy().to_string();
    let sid_clone = sid.clone();
    let new_sid_clone = new_sid.clone();

    let res = tokio::task::spawn_blocking(move || -> Result<(String, usize), String> {
        if !db_path.exists() {
            return Err("Oturum veritabanı bulunamadı.".into());
        }
        with_db_write(&db_path, |conn| {
            let (orig_title, orig_wd): (String, String) = conn
                .query_row(
                    "SELECT COALESCE(title, ''), COALESCE(working_dir, ?2) FROM sessions WHERE id = ?1",
                    params![sid_clone, default_wd],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .unwrap_or_else(|_| (String::new(), default_wd.clone()));
            let base_title = orig_title.trim();
            let fork_title = if base_title.is_empty() {
                "[Dal] Yeni Sohbet".to_string()
            } else if base_title.starts_with("[Dal]") {
                base_title.to_string()
            } else {
                format!("[Dal] {base_title}")
            };
            conn.execute(
                "INSERT INTO sessions (id, created_at, title, working_dir) VALUES (?1, strftime('%Y-%m-%dT%H:%M:%SZ', 'now'), ?2, ?3)",
                params![new_sid_clone, fork_title, orig_wd],
            )?;

            let mut stmt = conn.prepare(
                "SELECT item_type, message_json, summary_text, agent_name, model, usage_json, position FROM session_items WHERE session_id = ?1 ORDER BY position ASC, id ASC"
            )?;
            let rows: Vec<(String, Option<String>, Option<String>, Option<String>, Option<String>, Option<String>, i64)> = stmt
                .query_map(params![sid_clone], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?))
                })?
                .flatten()
                .collect();

            let take_count = if up_to >= 0 {
                // UI'deki mesaj dizini user/assistant gruplamasına göre daha kısa olabileceğinden
                // en az (up_to + 1) adet user+assistant dönüşünü kapsayacak şekilde kopyala
                let mut ui_turns: i64 = -1;
                let mut cutoff = rows.len();
                for (i, (_, mjson, _, _, _, _, _)) in rows.iter().enumerate() {
                    let role = mjson
                        .as_deref()
                        .and_then(|s| serde_json::from_str::<Value>(s).ok())
                        .and_then(|v| v.get("role").and_then(|r| r.as_str()).map(|s| s.to_string()))
                        .unwrap_or_default();
                    if role == "user" || role == "assistant" {
                        ui_turns += 1;
                    }
                    if ui_turns > up_to {
                        cutoff = i;
                        break;
                    }
                }
                cutoff
            } else {
                rows.len()
            };

            let mut copied = 0usize;
            for (pos, (itype, mjson, stxt, aname, mdl, ujson, _orig_pos)) in rows.into_iter().take(take_count).enumerate() {
                conn.execute(
                    "INSERT INTO session_items (session_id, item_type, message_json, summary_text, agent_name, model, usage_json, position) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                    params![new_sid_clone, itype, mjson, stxt, aname, mdl, ujson, pos as i64],
                )?;
                copied += 1;
            }
            Ok((fork_title, copied))
        })
    })
    .await
    .map_err(|e| e.to_string())
    .and_then(|r| r);

    match res {
        Ok((title, copied)) => Json(json!({
            "ok": true,
            "id": new_sid,
            "title": title,
            "copied": copied
        }))
        .into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "ok": false, "error": e }))).into_response(),
    }
}


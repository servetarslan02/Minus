use super::*;
pub(super) async fn api_stream_reattach(
    State(state): State<Arc<AppState>>,
    AxumPath(sid): AxumPath<String>,
) -> Response {
    let maybe_job = state.active_streams.lock().unwrap_or_else(|e| e.into_inner()).get(&sid).cloned();
    match maybe_job {
        Some(job) if !job.inner.lock().unwrap_or_else(|e| e.into_inner()).done => pipe_job_response(job),
        _ => StatusCode::NO_CONTENT.into_response(),
    }
}

pub(super) async fn api_stop_stream(
    State(state): State<Arc<AppState>>,
    AxumPath(sid): AxumPath<String>,
) -> Json<Value> {
    let maybe_job = state.active_streams.lock().unwrap_or_else(|e| e.into_inner()).get(&sid).cloned();
    if let Some(job) = maybe_job {
        job.inner.lock().unwrap_or_else(|e| e.into_inner()).cancelled = true;
        job.notify.notify_waiters();
        // Kısmi yanıt ve araç geçmişinin SQLite'a yazılması için kısa süre bekle (maks 800ms).
        let _ = tokio::time::timeout(Duration::from_millis(800), async {
            loop {
                let notified = job.notify.notified();
                tokio::pin!(notified);
                notified.as_mut().enable();
                if job.inner.lock().unwrap_or_else(|e| e.into_inner()).done {
                    break;
                }
                notified.await;
            }
        })
        .await;
        return Json(json!({ "ok": true, "cancelled": true }));
    }
    Json(json!({ "ok": true, "cancelled": false }))
}

pub(super) async fn api_star_session(
    State(state): State<Arc<AppState>>,
    AxumPath(sid): AxumPath<String>,
    Json(body): Json<Value>,
) -> Response {
    if !state.paths.session_db.exists() {
        return (StatusCode::NOT_FOUND, Json(json!({ "ok": false, "error": "Oturum bulunamadı" }))).into_response();
    }
    let starred = body.get("starred").and_then(|v| v.as_bool()).unwrap_or(true);
    let db_path = state.paths.session_db.clone();
    let sid_db = sid.clone();
    let res = tokio::task::spawn_blocking(move || {
        with_db_write(&db_path, |conn| {
            conn.execute(
                "UPDATE sessions SET starred = ?1 WHERE id = ?2",
                params![if starred { 1 } else { 0 }, sid_db],
            )
        })
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));
    match res {
        Ok(0) => (StatusCode::NOT_FOUND, Json(json!({ "ok": false, "error": "Oturum bulunamadı" }))).into_response(),
        Ok(_) => Json(json!({ "ok": true, "starred": starred })).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "ok": false, "error": e }))).into_response(),
    }
}

pub(super) async fn api_rename_session(
    State(state): State<Arc<AppState>>,
    AxumPath(sid): AxumPath<String>,
    Json(body): Json<Value>,
) -> Response {
    let title = body
        .get("title")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    if title.is_empty() {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "Başlık boş olamaz" }))).into_response();
    }
    if !state.paths.session_db.exists() {
        return (StatusCode::NOT_FOUND, Json(json!({ "ok": false, "error": "Oturum bulunamadı" }))).into_response();
    }
    let clipped: String = title.chars().take(160).collect();
    let clipped_db = clipped.clone();
    let db_path = state.paths.session_db.clone();
    let sid_db = sid.clone();
    let res = tokio::task::spawn_blocking(move || {
        with_db_write(&db_path, |conn| {
            conn.execute(
                "UPDATE sessions SET title = ?1 WHERE id = ?2",
                params![clipped_db, sid_db],
            )
        })
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));
    match res {
        Ok(0) => (StatusCode::NOT_FOUND, Json(json!({ "ok": false, "error": "Oturum bulunamadı" }))).into_response(),
        Ok(_) => Json(json!({ "ok": true, "title": clipped })).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "ok": false, "error": e }))).into_response(),
    }
}

pub(super) async fn api_truncate_session(
    State(state): State<Arc<AppState>>,
    AxumPath(sid): AxumPath<String>,
    Json(body): Json<Value>,
) -> Response {
    let Some(_truncate_guard) = CompactSessionGuard::try_acquire(&sid) else {
        return (
            StatusCode::CONFLICT,
            Json(json!({ "ok": false, "error": "Oturum bağlamı şu an sıkıştırılıyor; birkaç saniye bekleyin." })),
        )
            .into_response();
    };
    let active_job = state
        .active_streams
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&sid)
        .cloned();
    if let Some(job) = active_job {
        job.inner.lock().unwrap_or_else(|e| e.into_inner()).cancelled = true;
        job.notify.notify_waiters();
        // Aktif akış görevi kapanana kadar bekle ki truncate sonrası DB/metrics/prefix diriltilmesin.
        let wait_res = tokio::time::timeout(Duration::from_millis(2500), async {
            loop {
                let notified = job.notify.notified();
                tokio::pin!(notified);
                notified.as_mut().enable();
                if job.inner.lock().unwrap_or_else(|e| e.into_inner()).done {
                    break;
                }
                notified.await;
            }
        })
        .await;
        if wait_res.is_err() {
            return (
                StatusCode::CONFLICT,
                Json(json!({ "ok": false, "error": "Aktif akış durdurulurken zaman aşımı oluştu; birkaç saniye sonra tekrar deneyin." })),
            )
                .into_response();
        }
    }
    chat::invalidate_session_prefix_cache(&sid);
    crate::server::bg_jobs::clear_pending_bg_recalls(&sid);
    if !state.paths.session_db.exists() {
        return (StatusCode::NOT_FOUND, Json(json!({ "error": "web-session.db bulunamadı" }))).into_response();
    }
    let include_user = body.get("include_user").and_then(|v| v.as_bool()).unwrap_or(true);
    let init_target_pos = body.get("position").and_then(|v| v.as_i64());
    let uidx_opt = body.get("user_turn_index").and_then(|v| v.as_i64());
    if init_target_pos.is_some_and(|p| p < 0) || uidx_opt.is_some_and(|u| u < 0) {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "Negatif position veya user_turn_index geçersiz" }))).into_response();
    }

    let db_path = state.paths.session_db.clone();
    let sid_db = sid.clone();
    let outcome = tokio::task::spawn_blocking(move || {
        let sid = sid_db;
        with_db_write(&db_path, |conn| {
            let tx = conn.unchecked_transaction()?;
            let mut target_pos = init_target_pos;
            if target_pos.is_none()
                && let Some(uidx) = uidx_opt {
                    let mut user_positions = Vec::new();
                    {
                        let mut stmt = tx.prepare(
                            "SELECT position, message_json FROM session_items WHERE session_id = ?1 ORDER BY position ASC",
                        )?;
                        let rows = stmt.query_map(params![sid], |r| {
                            Ok((r.get::<_, i64>(0)?, r.get::<_, Option<String>>(1)?))
                        })?;
                        for row in rows {
                            let row = row?;
                            if let Some(raw) = row.1
                                && let Ok(m) = serde_json::from_str::<Value>(&raw)
                                    && m.get("role").and_then(|v| v.as_str()) == Some("user")
                                        && (m
                                            .get("content")
                                            .map(|v| match v {
                                                Value::String(s) => !s.is_empty(),
                                                Value::Array(a) => !a.is_empty(),
                                                _ => false,
                                            })
                                            .unwrap_or(false)
                                            || m.get("multi_content").is_some())
                                    {
                                        user_positions.push(row.0);
                                    }
                        }
                    }
                    if uidx >= 0 && (uidx as usize) < user_positions.len() {
                        target_pos = Some(if include_user {
                            user_positions[uidx as usize]
                        } else {
                            user_positions[uidx as usize] + 1
                        });
                    } else if uidx >= 0 {
                        // Mesaj henüz DB'ye yazılmamışsa (örn. iptal/hata sonrası Tekrarla),
                        // zaten silinecek satır yoktur; mevcut durumu koruyup başarıyla dön.
                        target_pos = Some(i64::MAX);
                    }
                }

            let Some(tpos) = target_pos else {
                return Ok(None);
            };

            let deleted = if tpos == i64::MAX {
                0
            } else {
                minus_memory::compactions::drop_compactions_beyond(&tx, &sid, tpos)?;
                tx.execute(
                    "DELETE FROM session_items WHERE session_id = ?1 AND position >= ?2",
                    params![sid, tpos],
                )?
            };

            let mut rem_assistant = 0usize;
            let mut in_assistant_turn = false;
            let mut new_ctx = 0i64;
            let mut remaining = 0usize;
            {
                let mut stmt = tx.prepare(
                    "SELECT message_json, usage_json FROM session_items WHERE session_id = ?1 ORDER BY position ASC",
                )?;
                let rows = stmt.query_map(params![sid], |r| {
                    Ok((r.get::<_, Option<String>>(0)?, r.get::<_, Option<String>>(1)?))
                })?;
                for row in rows {
                    let row = row?;
                    remaining += 1;
                    if let Some(u_raw) = row.1
                        && let Ok(lu) = serde_json::from_str::<Value>(&u_raw) {
                            let cv = lu
                                .get("context_length")
                                .or_else(|| lu.get("input_tokens"))
                                .and_then(|v| v.as_i64())
                                .unwrap_or(0);
                            if cv > 0 {
                                new_ctx = cv;
                            }
                        }
                    if let Some(m_raw) = row.0
                        && let Ok(m) = serde_json::from_str::<Value>(&m_raw) {
                            match m.get("role").and_then(|v| v.as_str()) {
                                Some("user") => {
                                    let visible = m
                                        .get("content")
                                        .map(|v| match v {
                                            Value::String(s) => !s.is_empty(),
                                            Value::Array(a) => !a.is_empty(),
                                            _ => false,
                                        })
                                        .unwrap_or(false)
                                        || m.get("multi_content").is_some();
                                    if visible {
                                        in_assistant_turn = false;
                                    }
                                }
                                Some("assistant")
                                    if !in_assistant_turn => {
                                        rem_assistant += 1;
                                        in_assistant_turn = true;
                                    }
                                _ => {}
                            }
                        }
                }
            }
            tx.commit()?;
            Ok(Some((deleted, remaining, new_ctx, rem_assistant)))
        })
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));

    let (deleted, remaining, new_ctx, rem_assistant) = match outcome {
        Ok(Some(res)) => res,
        Ok(None) => {
            return (StatusCode::BAD_REQUEST, Json(json!({ "error": "Geçerli position veya user_turn_index gerekli" }))).into_response();
        }
        Err(e) => {
            return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("Mesajlar silinemedi: {e}") }))).into_response();
        }
    };

    let state_post = state.clone();
    let sid_post = sid.clone();
    let _ = tokio::task::spawn_blocking(move || {
        {
            let _g = state_post.metrics_lock.lock().unwrap_or_else(|e| e.into_inner());
            let mut metrics = load_web_metrics(&state_post.paths.web_metrics_json);
            if let Some(entry) = metrics.get_mut(&sid_post).and_then(|v| v.as_object_mut()) {
                if let Some(turns) = entry.get_mut("turns").and_then(|v| v.as_array_mut()) {
                    turns.truncate(rem_assistant);
                }
                entry.insert("context_len".to_string(), json!(new_ctx));
                save_web_metrics(&state_post.paths.web_metrics_json, &metrics);
            }
        }
        if let Err(e) = GenerationRunStore::new(&state_post.paths.data_dir)
            .clear_checkpoints_for_session(&sid_post)
        {
            eprintln!("[sessions_ops] checkpoint temizleme hatası ({sid_post}): {e}");
        }
    })
    .await;

    Json(json!({
        "ok": true,
        "deleted": deleted,
        "remaining": remaining,
        "context_len": new_ctx,
        "assistant_turns": rem_assistant
    }))
    .into_response()
}

const MAX_WEB_METRICS_SESSIONS: usize = 500;

fn is_valid_metrics_sid(sid: &str) -> bool {
    !sid.is_empty()
        && sid.len() <= 128
        && sid
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

fn prune_web_metrics_cap(all: &mut serde_json::Map<String, Value>, keep_sid: &str) {
    if all.len() <= MAX_WEB_METRICS_SESSIONS {
        return;
    }
    let mut dated: Vec<(u64, String)> = all
        .iter()
        .filter(|(k, _)| k.as_str() != keep_sid)
        .map(|(k, v)| {
            let ts = v.get("updated_at_ms").and_then(|t| t.as_u64()).unwrap_or(0);
            (ts, k.clone())
        })
        .collect();
    dated.sort_by_key(|(ts, _)| *ts);
    let excess = all.len().saturating_sub(MAX_WEB_METRICS_SESSIONS);
    for (_, old_sid) in dated.into_iter().take(excess) {
        all.remove(&old_sid);
    }
}

pub(super) async fn api_session_metrics(
    State(state): State<Arc<AppState>>,
    AxumPath(sid): AxumPath<String>,
    Json(body): Json<Value>,
) -> Response {
    let sid = sid.trim().to_string();
    if !is_valid_metrics_sid(&sid) {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "Geçersiz oturum kimliği" })),
        )
            .into_response();
    }
    let turn_index = body.get("turn_index").and_then(|v| v.as_u64()).map(|v| v as usize);
    let meta = body
        .get("meta")
        .and_then(|v| v.as_object())
        .cloned()
        .unwrap_or_default();
    let ctx_len = tokio::task::spawn_blocking(move || {
        let _g = state.metrics_lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut all = load_web_metrics(&state.paths.web_metrics_json);
        let cl = {
            let entry = all
                .entry(sid.clone())
                .or_insert_with(|| json!({ "context_len": 0, "turns": [] }));
            if let Some(obj) = entry.as_object_mut() {
                if !obj.contains_key("turns") || !obj["turns"].is_array() {
                    obj.insert("turns".into(), json!([]));
                }
                if let Some(turns) = obj.get_mut("turns").and_then(|v| v.as_array_mut()) {
                    if let Some(ti) = turn_index {
                        if ti <= 2_000 && ti <= turns.len().saturating_add(64) {
                            while turns.len() <= ti {
                                turns.push(json!({}));
                            }
                            let mut merged = turns[ti].as_object().cloned().unwrap_or_default();
                            for (k, v) in &meta {
                                merged.insert(k.clone(), v.clone());
                            }
                            turns[ti] = Value::Object(merged);
                        }
                    } else if turns.len() < 2_000 {
                        turns.push(Value::Object(meta.clone()));
                    }
                }
                let cl = meta
                    .get("contextLen")
                    .or_else(|| meta.get("inputTokens"))
                    .and_then(|v| v.as_i64())
                    .unwrap_or(0);
                if cl > 0 {
                    obj.insert("context_len".into(), json!(cl));
                }
                obj.insert("updated_at_ms".into(), json!(now_ms()));
            }
            entry.get("context_len").and_then(|v| v.as_i64()).unwrap_or(0)
        };
        prune_web_metrics_cap(&mut all, &sid);
        save_web_metrics(&state.paths.web_metrics_json, &all);
        cl
    })
    .await
    .unwrap_or(0);
    Json(json!({ "ok": true, "context_len": ctx_len })).into_response()
}

/// Ajan turu ortasında, iptalde veya kapanmada güncel `context_len` değerini kalıcı olarak kaydeder.
pub(super) fn persist_session_context_len(state: &Arc<AppState>, sid: &str, ctx_len: u64, calibration: Option<f64>) {
    if sid.is_empty() || ctx_len == 0 {
        return;
    }
    let _g = state.metrics_lock.lock().unwrap_or_else(|e| e.into_inner());
    let mut all = load_web_metrics(&state.paths.web_metrics_json);
    let saved = all.get(sid).unwrap_or(&Value::Null);
    if saved["context_len"].as_u64() == Some(ctx_len) && calibration.is_none_or(|c| saved["token_ratio"].as_f64() == Some(c)) {
        return;
    }
    let entry = all
        .entry(sid.to_string())
        .or_insert_with(|| json!({ "context_len": 0, "turns": [] }));
    if let Some(obj) = entry.as_object_mut() {
        obj.insert("context_len".into(), json!(ctx_len as i64));
        if let Some(ratio) = calibration {
            obj.insert("token_ratio".into(), json!(ratio));
        }
        obj.insert("updated_at_ms".into(), json!(now_ms()));
    }
    save_web_metrics(&state.paths.web_metrics_json, &all);
}


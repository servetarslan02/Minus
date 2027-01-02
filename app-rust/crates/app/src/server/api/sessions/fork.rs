//! Sohbeti seçilen yerden dallandırır.

use super::*;

pub(super) fn row_role_and_user_visible(mjson: Option<&str>) -> (String, bool) {
    let Some(val) = mjson.and_then(|s| serde_json::from_str::<Value>(s).ok()) else {
        return (String::new(), false);
    };
    let role = val
        .get("role")
        .and_then(|r| r.as_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    if role == "user" {
        let has_text = val
            .get("content")
            .and_then(|c| c.as_str())
            .map(|s| !s.is_empty())
            .unwrap_or(false);
        let has_multi = val
            .get("multi_content")
            .and_then(|m| m.as_array())
            .map(|a| !a.is_empty())
            .unwrap_or(false);
        return (role, has_text || has_multi);
    }
    (role, true)
}

pub(super) type ForkRow = (
    String,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    i64,
);

/// UI'deki `openSession` gruplamasıyla birebir uyumlu şekilde kopyalanacak satır sayısını hesaplar.
/// Ardışık `assistant`/`tool` satırları tek bir görünür asistan turu olarak sayılır; böylece
/// çok adımlı araç çağrısı olan sohbetlerde dal ortasından kesilmez veya yetim `tool` satırı oluşmaz.
pub(super) fn compute_fork_cutoff(
    rows: &[ForkRow],
    up_to_index: i64,
    up_to_position: Option<i64>,
) -> usize {
    if let Some(target_pos) = up_to_position {
        let mut cutoff = 0usize;
        for (i, (_, _, _, _, _, _, pos)) in rows.iter().enumerate() {
            if *pos <= target_pos {
                cutoff = i + 1;
            } else {
                break;
            }
        }
        // Eğer seçilen satır bir asistan/araç turunun içindeyse hemen arkasındaki `tool` sonuçlarını da koru
        while cutoff < rows.len() {
            let (role, _) = row_role_and_user_visible(rows[cutoff].1.as_deref());
            if role == "tool" {
                cutoff += 1;
            } else {
                break;
            }
        }
        return cutoff;
    }

    if up_to_index < 0 {
        return rows.len();
    }

    let mut ui_idx: i64 = -1;
    let mut in_assistant_turn = false;
    for (i, (_, mjson, _, _, _, _, _)) in rows.iter().enumerate() {
        let (role, visible) = row_role_and_user_visible(mjson.as_deref());
        match role.as_str() {
            "user" => {
                if visible {
                    ui_idx += 1;
                    in_assistant_turn = false;
                    if ui_idx > up_to_index {
                        return i;
                    }
                }
            }
            "assistant" => {
                if !in_assistant_turn {
                    ui_idx += 1;
                    in_assistant_turn = true;
                    if ui_idx > up_to_index {
                        return i;
                    }
                }
            }
            "tool" => {
                // Mevcut asistan turunun parçası olarak dahil edilir
            }
            _ => {}
        }
    }
    rows.len()
}

pub(super) fn count_ui_assistant_turns(rows: &[ForkRow]) -> usize {
    let mut count = 0usize;
    let mut in_assistant_turn = false;
    for (_, mjson, _, _, _, _, _) in rows {
        let (role, visible) = row_role_and_user_visible(mjson.as_deref());
        match role.as_str() {
            "user" if visible => in_assistant_turn = false,
            "assistant"
                if !in_assistant_turn => {
                    count += 1;
                    in_assistant_turn = true;
                }
            _ => {}
        }
    }
    count
}

pub(super) fn fork_session_in_db(
    db_path: &Path,
    sid: &str,
    new_sid: &str,
    new_wd: &str,
    up_to_index: i64,
    up_to_position: Option<i64>,
) -> Result<(String, usize, usize), (StatusCode, String)> {
    if !db_path.exists() {
        return Err((
            StatusCode::NOT_FOUND,
            "Oturum veritabanı bulunamadı.".to_string(),
        ));
    }
    let clean_sid = sid.trim();
    if clean_sid.is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            "Geçersiz kaynak oturum kimliği.".to_string(),
        ));
    }

    with_db_write(db_path, |conn| {
        ensure_session_columns(conn);
        let tx = conn.transaction()?;
        let source_row: Option<(String, String, String)> = tx
            .query_row(
                "SELECT COALESCE(title, ''), COALESCE(safety_policy, 'default'), COALESCE(origin, 'web') FROM sessions WHERE id = ?1",
                params![clean_sid],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .ok();

        let Some((orig_title, orig_policy, orig_origin)) = source_row else {
            return Err(rusqlite::Error::QueryReturnedNoRows);
        };

        // Başlığı, dalda yazılan ilk mesaj verir; o zamana kadar liste kaynağın adıyla gösterir.
        tx.execute(
            "INSERT INTO sessions (id, created_at, title, working_dir, safety_policy, origin, branch_of, branch_title) VALUES (?1, strftime('%Y-%m-%dT%H:%M:%SZ', 'now'), '', ?2, ?3, ?4, ?5, ?6)",
            params![new_sid, new_wd, orig_policy, orig_origin, clean_sid, orig_title.trim()],
        )?;
        characters::copy_character(&tx, clean_sid, new_sid)?;

        let rows = source_rows(&tx, clean_sid)?;

        let take_count = compute_fork_cutoff(&rows, up_to_index, up_to_position);
        let assistant_turns = count_ui_assistant_turns(&rows[..take_count]);
        copy_summaries(&tx, clean_sid, new_sid, &rows, take_count)?;

        let mut copied = 0usize;
        for (pos, (itype, mjson, stxt, aname, mdl, ujson, _orig_pos)) in
            rows.into_iter().take(take_count).enumerate()
        {
            tx.execute(
                "INSERT INTO session_items (session_id, item_type, message_json, summary_text, agent_name, model, usage_json, position) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![new_sid, itype, mjson, stxt, aname, mdl, ujson, pos as i64],
            )?;
            copied += 1;
        }
        tx.execute("UPDATE sessions SET branch_items = ?1 WHERE id = ?2", params![copied as i64, new_sid])?;
        tx.commit()?;
        Ok((orig_title, copied, assistant_turns))
    })
    .map_err(|e| {
        if e.contains("no rows") || e.contains("QueryReturnedNoRows") {
            (
                StatusCode::NOT_FOUND,
                "Dallandırılacak kaynak sohbet bulunamadı.".to_string(),
            )
        } else {
            (StatusCode::BAD_REQUEST, e)
        }
    })
}

fn source_rows(tx: &rusqlite::Transaction, sid: &str) -> rusqlite::Result<Vec<ForkRow>> {
    let rows: Vec<ForkRow> = {
        let mut stmt = tx.prepare(
            "SELECT item_type, message_json, summary_text, agent_name, model, usage_json, position FROM session_items WHERE session_id = ?1 ORDER BY position ASC, id ASC",
        )?;

        stmt
            .query_map(params![sid], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                ))
            })?
            .flatten()
            .collect()
    };
    Ok(rows)
}

/// Dala giren mesajları anlatan özetler ve budama sınırı kopyalanır.
fn copy_summaries(tx: &rusqlite::Transaction, from: &str, to: &str, rows: &[ForkRow], take_count: usize) -> rusqlite::Result<()> {
    for compaction in minus_memory::compactions::list_compactions(tx, from)? {
        let summarized = rows.iter().filter(|r| r.6 < compaction.first_kept_position).count();
        // Dalın dışında kalan mesajları da anlatan özet kopyalanmaz.
        if summarized <= take_count {
            minus_memory::compactions::save_compaction(tx, to, summarized as i64, &compaction.block)?;
        }
    }

    if let Some(before) = minus_memory::compactions::pruned_before(tx, from)? {
        let pruned = rows.iter().take(take_count).filter(|r| r.6 < before).count();
        minus_memory::compactions::save_pruning(tx, to, pruned as i64)?;
    }
    Ok(())
}

pub(in super::super) async fn api_fork_session(
    State(state): State<Arc<AppState>>,
    AxumPath(sid): AxumPath<String>,
    Json(body): Json<Value>,
) -> Response {
    if is_session_compacting(&sid) {
        return crate::server::api_error(StatusCode::CONFLICT, "Oturum bağlamı şu an sıkıştırılıyor; birkaç saniye bekleyin.");
    }
    let up_to_index = body.get("up_to_index").and_then(|v| v.as_i64()).unwrap_or(-1);
    let up_to_position = body.get("up_to_position").and_then(|v| v.as_i64());
    static FORK_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = FORK_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let new_sid = format!("fork-{:x}-{:x}-{:x}", now_ms(), std::process::id(), seq);
    let db_path = state.paths.session_db.clone();
    let new_wd = session_workspace(&state, Some(&new_sid)).to_string_lossy().to_string();
    let sid_clone = sid.clone();
    let new_sid_clone = new_sid.clone();

    let res = tokio::task::spawn_blocking(move || {
        fork_session_in_db(
            &db_path,
            &sid_clone,
            &new_sid_clone,
            &new_wd,
            up_to_index,
            up_to_position,
        )
    })
    .await
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))
    .and_then(|r| r);

    match res {
        Ok((title, copied, assistant_turns)) => {
            if assistant_turns > 0 {
                let _g = state.metrics_lock.locked();
                let mut m = load_web_metrics(&state.paths.web_metrics_json);
                if let Some(src_metrics) = m.get(&sid).cloned() {
                    let mut forked = json!({
                        "updated_at_ms": now_ms(),
                    });
                    if let Some(cal) = src_metrics.get("token_ratio").and_then(|v| v.as_f64())
                        && cal.is_finite()
                        && cal > 0.2
                    {
                        forked["token_ratio"] = json!(cal);
                    }
                    if let Some(turns) = src_metrics.get("turns").and_then(|v| v.as_array()) {
                        let sliced: Vec<Value> = turns.iter().take(assistant_turns).cloned().collect();
                        if !sliced.is_empty() {
                            if let Some(ctx_len) = sliced
                                .last()
                                .and_then(|t| t.get("contextLen").or_else(|| t.get("inputTokens")))
                                .and_then(|v| v.as_i64())
                            {
                                forked["context_len"] = json!(ctx_len);
                            }
                            forked["turns"] = Value::Array(sliced);
                        }
                    }
                    m.insert(new_sid.clone(), forked);
                    save_web_metrics(&state.paths.web_metrics_json, &m);
                }
            }
            Json(json!({
                "ok": true,
                "id": new_sid,
                "title": title,
                "copied": copied,
                "assistant_turns": assistant_turns
            }))
            .into_response()
        }
        Err((status, e)) => (status, Json(minus_core::fail(e))).into_response(),
    }
}

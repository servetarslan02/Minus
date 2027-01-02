//! Bir sohbeti arayüz için açar.

use super::*;

/// Oturumun kayıtlı bağlam token uzunluğunu `web-metrics.json` -> `turns` -> `usage_json` sırasıyla çözer.
pub(in super::super) fn resolve_metrics_context_len(
    metrics_entry: Option<&Value>,
    last_usage_raw: Option<&str>,
) -> i64 {
    let mut ctx_len = metrics_entry
        .and_then(|v| v.get("context_len"))
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    if ctx_len <= 0
        && let Some(turns) = metrics_entry
            .and_then(|v| v.get("turns"))
            .and_then(|v| v.as_array())
    {
        for t in turns.iter().rev() {
            let tc = t
                .get("contextLen")
                .or_else(|| t.get("inputTokens"))
                .and_then(|v| v.as_i64())
                .unwrap_or(0);
            if tc > 0 {
                ctx_len = tc;
                break;
            }
        }
    }
    if ctx_len <= 0
        && let Some(raw) = last_usage_raw
        && let Ok(lu) = serde_json::from_str::<Value>(raw)
    {
        ctx_len = lu
            .get("context_length")
            .or_else(|| lu.get("input_tokens"))
            .and_then(|v| v.as_i64())
            .unwrap_or(0);
    }
    ctx_len.max(0)
}

pub(super) fn estimate_loaded_items_context_len(items: &[Value]) -> i64 {
    let mut total: i64 = 0;
    for it in items {
        let Some(m) = it.get("message") else {
            continue;
        };
        let role = m.get("role").and_then(|v| v.as_str()).unwrap_or("");
        if role.is_empty() {
            continue;
        }
        total = total.saturating_add(4);
        if let Some(c) = m.get("content").and_then(|v| v.as_str()) {
            total = total.saturating_add(((c.chars().count() as i64) + 2) / 3);
        }
        if let Some(rc) = m.get("reasoning_content").and_then(|v| v.as_str()) {
            total = total.saturating_add(((rc.chars().count() as i64) + 2) / 3);
        }
        if let Some(tcs) = m.get("tool_calls").and_then(|v| v.as_array()) {
            for tc in tcs {
                if let Ok(s) = serde_json::to_string(tc) {
                    total = total.saturating_add(((s.chars().count() as i64) + 2) / 3);
                }
            }
        }
    }
    total
}

/// Arayüze giden kopyada gömülü görsel ve dosya verisini `[Görsel]` ile değiştirir. Kullanıcının kendi metnine
/// dokunulmaz: "yeniden üret" ve "geri al" bu metni geri gönderir, kısalan metin asıl mesajın üstüne yazılırdı.
pub(in super::super) fn strip_heavy_base64_for_ui(val: &mut Value) {
    match val {
        Value::Object(map) => {
            let from_user = map.get("role").and_then(|v| v.as_str()) == Some("user");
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
                if k == "multi_content" || (from_user && v.is_string()) {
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
        Value::String(s) if s.len() > 16_384 && s.contains(";base64,") => *s = without_base64_runs(s),
        _ => {}
    }
}

/// Ekranda araç çıktısının başı görünür; uzun sohbet açılırken gerisi taşınmaz.
pub(super) fn shorten_tool_output_for_ui(message: &mut Value) {
    const SHOWN: usize = 4000;
    if message["role"] != "tool" {
        return;
    }
    for path in ["/content", "/tool_meta/stdout", "/tool_meta/stderr"] {
        if let Some(Value::String(text)) = message.pointer_mut(path)
            && let Some((end, _)) = text.char_indices().nth(SHOWN)
        {
            text.truncate(end);
        }
    }
}

/// `data:<tür>;base64,<veri>` parçalarını çıkarır, çevresindeki metin kalır.
pub(super) fn without_base64_runs(text: &str) -> String {
    const MARK: &str = ";base64,";
    const KEPT: usize = 256;
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find(MARK) {
        let data = &rest[at + MARK.len()..];
        let end = data.find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '=' | '-' | '_'))).unwrap_or(data.len());
        if end <= KEPT {
            out.push_str(&rest[..at + MARK.len() + end]);
        } else {
            let start = rest[..at].rfind("data:").filter(|i| at - i < 100).unwrap_or(at);
            out.push_str(&rest[..start]);
            out.push_str("[Görsel]");
        }
        rest = &data[end..];
    }
    out.push_str(rest);
    out
}

pub(in super::super) async fn api_get_session(
    State(state): State<Arc<AppState>>,
    AxumPath(sid): AxumPath<String>,
    Query(q): Query<HashMap<String, String>>,
) -> Json<Value> {
    let limit = q
        .get("limit")
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(300)
        .clamp(1, 100_000);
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
            let _g = state.metrics_lock.locked();
            load_web_metrics(&state.paths.web_metrics_json)
        };
        if let Ok(conn) = open_sqlite_ro(&state.paths.session_db) {
            let sess = session_header(&conn, &sid);

            if let Some(s) = sess {
                let items = load_items(&conn, &sid, limit);
                let m_entry = metrics_map.get(&sid);
                let turns = m_entry
                    .and_then(|v| v.get("turns"))
                    .cloned()
                    .unwrap_or(json!([]));
                let last_usage_raw = conn
                    .query_row(
                        "SELECT usage_json FROM session_items WHERE session_id = ?1 AND usage_json IS NOT NULL AND usage_json != '' ORDER BY position DESC LIMIT 1",
                        params![sid],
                        |r| r.get::<_, String>(0),
                    )
                    .ok();
                let mut ctx_len = resolve_metrics_context_len(m_entry, last_usage_raw.as_deref());
                if ctx_len <= 0 && !items.is_empty() {
                    ctx_len = estimate_loaded_items_context_len(&items);
                }
                payload["session"] = s;
                payload["messages"] = Value::Array(items);
                payload["turn_metrics"] = turns;
                payload["context_len"] = json!(ctx_len);
                payload["compactions"] = minus_memory::compactions::list_compactions(&conn, &sid)
                    .unwrap_or_default()
                    .into_iter()
                    .map(|c| json!({ "position": c.first_kept_position, "created_at": c.created_at }))
                    .collect();
            }
        }
    }

    add_live_stream(&state, &sid, &mut payload);
    let ckpt = GenerationRunStore::new(&state.paths.data_dir).load_latest_checkpoint(&sid);
    payload["latest_checkpoint"] = ckpt.unwrap_or(Value::Null);
    payload
    })
    .await
    .unwrap_or_else(|_| json!({ "session": Value::Null, "messages": [], "turn_metrics": [], "context_len": 0, "active_stream": false }));
    Json(res)
}

fn session_header(conn: &rusqlite::Connection, sid: &str) -> Option<Value> {
    
    conn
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
                    "starred": r.get::<_, Option<i64>>(7)?.unwrap_or(0),
                    "branch": branch_of(conn, sid)
                }))
            },
        )
        .ok()
}

/// Son `limit` kayıt, eskiden yeniye.
fn load_items(conn: &rusqlite::Connection, sid: &str, limit: i64) -> Vec<Value> {
    let mut items = Vec::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT id, position, item_type, agent_name, message_json, summary_text, model, usage_json FROM session_items WHERE session_id = ?1 ORDER BY position DESC LIMIT ?2",
    )
        && let Ok(rows) = stmt.query_map(params![sid, limit], |r| {
            let msg_raw: Option<String> = r.get(4)?;
            let usage_raw: Option<String> = r.get(7)?;
            let mut msg = msg_raw.and_then(|s| serde_json::from_str::<Value>(&s).ok()).unwrap_or(Value::Null);
            minus_tools::legacy::upgrade_stored_message(&mut msg);
            strip_heavy_base64_for_ui(&mut msg);
            shorten_tool_output_for_ui(&mut msg);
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
    items.reverse();
    items
}

fn add_live_stream(state: &AppState, sid: &str, payload: &mut Value) {
    if let Some(job) = state.active_streams.locked().get(sid).cloned() {
        let g = job.inner.locked();
        if !g.done {
            payload["active_stream"] = json!(true);
            payload["stream_start_ts"] = json!(g.start_ts);
            payload["stream_user_text"] = json!(g.user_text);
        }
    }
}

pub(in super::super) async fn api_session_checkpoint(
    State(state): State<Arc<AppState>>,
    AxumPath(sid): AxumPath<String>,
) -> Json<Value> {
    let data_dir = state.paths.data_dir.clone();
    let sid_c = sid.clone();
    let ckpt = tokio::task::spawn_blocking(move || {
        GenerationRunStore::new(&data_dir).load_latest_checkpoint(&sid_c)
    })
    .await
    .ok()
    .flatten();
    Json(json!({
        "ok": true,
        "session_id": sid,
        "checkpoint": ckpt
    }))
}

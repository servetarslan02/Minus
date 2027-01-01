use super::*;

/// Sonradan eklenen sütunlar ve dizin. `branch_*`: dallanan sohbetin kaynağı ve ondan gelen ileti sayısı.
pub(super) fn ensure_session_columns(conn: &rusqlite::Connection) {
    // Her listeleme, yükleme ve kayıt sohbetin satırlarını arar; dizinsiz her biri bütün tabloyu okurdu.
    let _ = conn.execute("CREATE INDEX IF NOT EXISTS idx_session_items_session ON session_items(session_id, position)", []);
    for column in ["branch_of TEXT DEFAULT ''", "branch_title TEXT DEFAULT ''", "branch_items INTEGER DEFAULT 0"] {
        let _ = conn.execute(&format!("ALTER TABLE sessions ADD COLUMN {column}"), []);
    }
}

/// Sohbetin nereden dallandığı; dal değilse `null`.
fn branch_of(conn: &rusqlite::Connection, sid: &str) -> Value {
    conn.query_row("SELECT branch_of, branch_title, branch_items FROM sessions WHERE id = ?1 AND branch_of != ''", [sid], |r| {
        Ok(json!({ "of": r.get::<_, String>(0)?, "title": r.get::<_, String>(1)?, "items": r.get::<_, i64>(2)? }))
    })
    .unwrap_or(Value::Null)
}

/// Açılıp hiç yazılmadan bırakılan sohbetler silinir; son bir gününkine dokunulmaz.
pub(super) fn forget_unused_sessions(db: &Path) {
    if !db.exists() {
        return;
    }
    let done = with_db_write(db, |conn| {
        ensure_session_columns(conn);
        conn.execute(
            "DELETE FROM sessions WHERE COALESCE(starred, 0) = 0 AND COALESCE(CAST(strftime('%s', created_at) AS INTEGER), 0) + 86400 < CAST(strftime('%s', 'now') AS INTEGER)
             AND NOT EXISTS (SELECT 1 FROM session_items i WHERE i.session_id = sessions.id)",
            [],
        )
    });
    if let Err(e) = done {
        eprintln!("[minus] boş sohbetler temizlenemedi: {e}");
    }
}

/// Oturumun kayıtlı bağlam token uzunluğunu `web-metrics.json` -> `turns` -> `usage_json` sırasıyla çözer.
pub(super) fn resolve_metrics_context_len(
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

fn estimate_loaded_items_context_len(items: &[Value]) -> i64 {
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

/// İçinde aranan söz geçen sohbetler ve geçtiği yerin kısa metni. Yalnız kullanıcının ve modelin yazdığına bakılır.
fn sessions_saying(conn: &rusqlite::Connection, needle: &str) -> rusqlite::Result<HashMap<String, String>> {
    let mut stmt = conn.prepare(
        "SELECT session_id, text FROM (
            SELECT session_id, id, CASE WHEN json_valid(message_json) AND json_extract(message_json, '$.role') IN ('user', 'assistant')
                THEN json_extract(message_json, '$.content') END AS text
            FROM session_items)
         WHERE typeof(text) = 'text' AND text != '' ORDER BY id DESC",
    )?;
    let mut rows = stmt.query([])?;
    let mut found = HashMap::new();
    while let Some(row) = rows.next()? {
        let (sid, text) = (row.get_ref(0)?.as_str()?, row.get_ref(1)?.as_str()?);
        if found.contains_key(sid) {
            continue;
        }
        let folded = minus_core::fold_tr_lower(text);
        if let Some(at) = folded.find(needle) {
            let start = folded[..at].chars().count().saturating_sub(40);
            let near: String = text.chars().skip(start).take(140).collect();
            found.insert(sid.to_string(), near.split_whitespace().collect::<Vec<_>>().join(" "));
        }
    }
    Ok(found)
}

/// Bütün sohbetler içinden aranan metne uyanların son kullanılanları (yıldızlılar önce). Ayrıntılar yalnızca bunlar
/// için okunur.
/// Hiç yazılmamış sohbet listeye girmez; ilk mesajı hazırlanan (`running`) girer.
fn newest_sessions(conn: &rusqlite::Connection, running: &std::collections::HashSet<String>, metrics: &serde_json::Map<String, Value>, needle: &str, saying: &HashMap<String, String>, limit: usize) -> rusqlite::Result<Vec<String>> {
    let mut stmt = conn.prepare(
        "SELECT s.id, COALESCE(s.title, ''), COALESCE(s.working_dir, ''), COALESCE(s.starred, 0),
                COALESCE(CAST(strftime('%s', s.created_at) AS INTEGER) * 1000, 0),
                (SELECT i.usage_json FROM session_items i WHERE i.session_id = s.id AND i.usage_json IS NOT NULL AND i.usage_json != '' ORDER BY i.position DESC LIMIT 1),
                EXISTS (SELECT 1 FROM session_items i WHERE i.session_id = s.id)
         FROM sessions s",
    )?;
    let mut rows = stmt.query([])?;
    let mut found: Vec<(i64, i64, String)> = Vec::new();
    while let Some(row) = rows.next()? {
        let id: String = row.get(0)?;
        if !row.get::<_, bool>(6)? && !running.contains(&id) {
            continue;
        }
        if !needle.is_empty() {
            let (title, dir): (String, String) = (row.get(1)?, row.get(2)?);
            if !saying.contains_key(&id) && ![&title, &dir, &id].iter().any(|s| minus_core::fold_tr_lower(s).contains(needle)) {
                continue;
            }
        }
        let used = metrics.get(&id).and_then(|m| m.get("updated_at_ms")).and_then(Value::as_i64).unwrap_or(0);
        let answered = row
            .get::<_, Option<String>>(5)?
            .and_then(|raw| serde_json::from_str::<Value>(&raw).ok()?.get("updated_at_ms")?.as_i64())
            .unwrap_or(0);
        found.push((row.get(3)?, used.max(answered).max(row.get(4)?), id));
    }
    found.sort_by(|a, b| b.cmp(a));
    found.truncate(limit);
    Ok(found.into_iter().map(|(_, _, id)| id).collect())
}

pub(super) async fn api_list_sessions(
    State(state): State<Arc<AppState>>,
    Query(q): Query<HashMap<String, String>>,
) -> Json<Value> {
    let query = q.get("q").cloned().unwrap_or_default();
    let limit = q
        .get("limit")
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(120)
        .clamp(0, 500);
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
            let needle = minus_core::fold_tr_lower(query.trim());
            // Bir iki harf her sohbette geçer; öylesi yalnız başlıkta aranır.
            let saying = if needle.chars().count() < 3 { HashMap::new() } else { sessions_saying(&conn, &needle).unwrap_or_default() };
            let wanted = newest_sessions(&conn, &running_ids, &metrics_map, &needle, &saying, limit.max(0) as usize).unwrap_or_else(|e| {
                eprintln!("[minus] sohbet listesi okunamadı: {e}");
                Vec::new()
            });
            let wanted = json!(wanted).to_string();
            let sql = "SELECT s.id, s.title, s.created_at, s.input_tokens, s.output_tokens, s.cost, s.working_dir, s.starred, s.safety_policy, s.origin, (SELECT COUNT(*) FROM session_items i WHERE i.session_id = s.id) AS item_count, (SELECT i.usage_json FROM session_items i WHERE i.session_id = s.id AND i.usage_json IS NOT NULL AND i.usage_json != '' ORDER BY i.position DESC LIMIT 1) AS last_usage_json, COALESCE(CAST(strftime('%s', s.created_at) AS INTEGER) * 1000, 0) AS created_at_ms FROM sessions s WHERE s.id IN (SELECT value FROM json_each(?1))";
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
                    let created_at_ms: i64 = r.get::<_, Option<i64>>(12)?.unwrap_or(0);

                    let mut ctx_len = resolve_metrics_context_len(
                        metrics_map.get(&id),
                        last_usage_raw.as_deref(),
                    );
                    let mut usage_updated_ms: i64 = 0;
                    if let Some(raw) = last_usage_raw
                        && let Ok(lu) = serde_json::from_str::<Value>(&raw)
                    {
                        usage_updated_ms = lu
                            .get("updated_at_ms")
                            .and_then(|v| v.as_i64())
                            .unwrap_or(0);
                    }
                    if item_count == 0 && ctx_len < 0 {
                        ctx_len = 0;
                    }

                    let metrics_updated_ms = metrics_map
                        .get(&id)
                        .and_then(|v| {
                            v.get("updated_at_ms")
                                .and_then(|x| x.as_i64())
                                .or_else(|| {
                                    v.get("turns")
                                        .and_then(|t| t.as_array())
                                        .and_then(|arr| arr.last())
                                        .and_then(|last| {
                                            let st = last.get("startTs").and_then(|x| x.as_i64())?;
                                            let dur = last.get("durMs").and_then(|x| x.as_i64()).unwrap_or(0);
                                            Some(st + dur)
                                        })
                                })
                        })
                        .unwrap_or(0);
                    let updated_at_ms = metrics_updated_ms.max(usage_updated_ms);
                    let effective_ms = if updated_at_ms > 0 { updated_at_ms } else { created_at_ms };

                    let is_running = running_ids.contains(&id);
                    let branch = branch_of(&conn, &id);
                    Ok(json!({
                        "id": id,
                        "title": title,
                        "created_at": created_at,
                        "updated_at_ms": effective_ms,
                        "input_tokens": input_tokens,
                        "output_tokens": output_tokens,
                        "cost": cost,
                        "working_dir": working_dir,
                        "starred": starred,
                        "safety_policy": safety_policy,
                        "origin": origin,
                        "item_count": item_count,
                        "context_len": ctx_len,
                        "running": is_running,
                        "branch": branch,
                        "match": saying.get(&id)
                    }))
                };
                if let Ok(rows) = stmt.query_map(params![wanted], mapper) {
                    out.extend(rows.flatten());
                }
            }
        }
    }
    out.sort_by(|a, b| {
        let sa = a.get("starred").and_then(|v| v.as_i64()).unwrap_or(0);
        let sb = b.get("starred").and_then(|v| v.as_i64()).unwrap_or(0);
        let ua = a.get("updated_at_ms").and_then(|v| v.as_i64()).unwrap_or(0);
        let ub = b.get("updated_at_ms").and_then(|v| v.as_i64()).unwrap_or(0);
        let ca = a.get("created_at").and_then(|v| v.as_str()).unwrap_or("");
        let cb = b.get("created_at").and_then(|v| v.as_str()).unwrap_or("");
        sb.cmp(&sa)
            .then_with(|| ub.cmp(&ua))
            .then_with(|| cb.cmp(ca))
    });
    out.truncate(limit.max(0) as usize);
    json!({
        "sessions": out
    })
    })
    .await
    .unwrap_or_else(|_| json!({ "sessions": [] }));
    Json(res)
}

/// Sohbetin çalışma klasörü kendi sandbox'ıdır: komutlar ve göreli yollar orada çözülür. Oturumsuz çağrılarda Minus kökü.
pub(super) fn session_workspace(state: &AppState, sid: Option<&str>) -> PathBuf {
    sid.and_then(|s| session_sandbox_dir(&state.paths.root, s)).unwrap_or_else(|| state.paths.root.clone())
}

pub(super) async fn api_create_session(
    State(state): State<Arc<AppState>>,
) -> Response {
    static SESSION_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = SESSION_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let sid = format!("{:x}-{:x}-{:x}", now_ms(), std::process::id(), seq);
    let db_path = state.paths.session_db.clone();
    let sid_db = sid.clone();
    let wd = session_workspace(&state, Some(&sid)).to_string_lossy().to_string();
    let wd_db = wd.clone();
    let db_res = tokio::task::spawn_blocking(move || {
        if let Some(parent) = db_path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        with_db_write(&db_path, |conn| {
            conn.execute_batch(
                "CREATE TABLE IF NOT EXISTS sessions (
                    id TEXT PRIMARY KEY,
                    created_at TEXT,
                    title TEXT,
                    working_dir TEXT,
                    input_tokens INTEGER DEFAULT 0,
                    output_tokens INTEGER DEFAULT 0,
                    cost REAL DEFAULT 0.0,
                    starred INTEGER DEFAULT 0,
                    safety_policy TEXT DEFAULT 'default',
                    origin TEXT DEFAULT 'web'
                );
                CREATE TABLE IF NOT EXISTS session_items (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    session_id TEXT,
                    position INTEGER,
                    item_type TEXT,
                    agent_name TEXT,
                    message_json TEXT,
                    summary_text TEXT,
                    model TEXT,
                    usage_json TEXT
                );",
            )?;
            ensure_session_columns(conn);
            conn.execute(
                "INSERT OR IGNORE INTO sessions (id, created_at, title, working_dir) VALUES (?1, strftime('%Y-%m-%dT%H:%M:%SZ', 'now'), '', ?2)",
                params![sid_db, wd_db],
            )?;
            Ok(())
        })
    })
    .await
    .map_err(|e| format!("Oturum oluşturma görevi başarısız: {e}"))
    .and_then(|r| r);
    match db_res {
        Ok(()) => {
            // Sandbox klasörü dosya yazıldığında tembel (lazy) olarak oluşturulur;
            // boş oturumların calismalar/sohbetler altında yetim klasör biriktirmesini önler.
            (
                StatusCode::OK,
                Json(json!({
                    "id": sid,
                    "title": "",
                    "working_dir": wd
                })),
            )
                .into_response()
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": e })),
        )
            .into_response(),
    }
}

/// Arayüze giden kopyada gömülü görsel ve dosya verisini `[Görsel]` ile değiştirir. Kullanıcının kendi metnine
/// dokunulmaz: "yeniden üret" ve "geri al" bu metni geri gönderir, kısalan metin asıl mesajın üstüne yazılırdı.
pub(super) fn strip_heavy_base64_for_ui(val: &mut Value) {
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
fn shorten_tool_output_for_ui(message: &mut Value) {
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
fn without_base64_runs(text: &str) -> String {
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

pub(super) async fn api_get_session(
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
                            "starred": r.get::<_, Option<i64>>(7)?.unwrap_or(0),
                            "branch": branch_of(&conn, &sid)
                        }))
                    },
                )
                .ok();

            if let Some(s) = sess {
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
            let Ok(meta) = fs::symlink_metadata(&p) else { continue };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                stack.push(p);
            } else if meta.is_file() {
                files += 1;
                bytes += meta.len();
            }
        }
    }
    (files, bytes)
}

/// Klasördeki dosyalar, en son değişen önde. Gizli klasörler ve derleme artıkları atlanır.
fn newest_files(dir: &Path, limit: usize) -> Vec<Value> {
    const SKIP: [&str; 6] = ["node_modules", "target", "dist", "build", "venv", "__pycache__"];
    let mut found: Vec<(u64, u64, PathBuf)> = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(folder) = stack.pop() {
        let Ok(entries) = fs::read_dir(&folder) else { continue };
        for entry in entries.flatten() {
            let (path, name) = (entry.path(), entry.file_name().to_string_lossy().to_string());
            let Ok(meta) = fs::symlink_metadata(&path) else { continue };
            if name.starts_with('.') || meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                if !SKIP.contains(&name.as_str()) {
                    stack.push(path);
                }
            } else {
                let changed = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as u64);
                found.push((changed, meta.len(), path));
            }
        }
    }
    found.sort_by(|a, b| b.cmp(a));
    found.truncate(limit);
    found.into_iter().map(|(changed_ms, bytes, path)| json!({ "path": path.display().to_string(), "bytes": bytes, "changed_ms": changed_ms })).collect()
}

pub(super) async fn api_session_sandbox(
    State(state): State<Arc<AppState>>,
    AxumPath(sid): AxumPath<String>,
) -> Json<Value> {
    const LISTED: usize = 200;
    let Some(dir) = session_sandbox_dir(&state.paths.root, &sid) else {
        return Json(json!({ "ok": false, "exists": false, "file_count": 0, "total_bytes": 0, "files": [] }));
    };
    let folder = dir.clone();
    let (exists, (file_count, total_bytes), files) =
        tokio::task::spawn_blocking(move || (folder.is_dir(), dir_stats_recursive(&folder), newest_files(&folder, LISTED))).await.unwrap_or_default();
    Json(json!({
        "ok": true,
        "exists": exists,
        "path": dir.display().to_string(),
        "file_count": file_count,
        "total_bytes": total_bytes,
        "files": files
    }))
}

#[allow(clippy::permissions_set_readonly_false)] // Windows'ta .git nesne dosyalarındaki FILE_ATTRIBUTE_READONLY bitini temizlemek için gerekli
fn clear_readonly_recursive(dir: &Path) {
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        if let Ok(meta) = fs::symlink_metadata(&d) {
            if meta.file_type().is_symlink() {
                continue;
            }
            let mut perms = meta.permissions();
            if perms.readonly() {
                perms.set_readonly(false);
                let _ = fs::set_permissions(&d, perms);
            }
        }
        let Ok(entries) = fs::read_dir(&d) else { continue };
        for entry in entries.flatten() {
            let p = entry.path();
            let Ok(meta) = fs::symlink_metadata(&p) else { continue };
            if meta.file_type().is_symlink() {
                continue;
            }
            let mut perms = meta.permissions();
            if perms.readonly() {
                perms.set_readonly(false);
                let _ = fs::set_permissions(&p, perms);
            }
            if meta.is_dir() {
                stack.push(p);
            }
        }
    }
}

pub(super) fn remove_session_sandbox_dir(root: &Path, sid: &str) -> Result<bool, String> {
    let dir = session_sandbox_dir(root, sid)
        .ok_or_else(|| "Geçersiz oturum kimliği; klasör silinmedi.".to_string())?;
    let meta = match fs::symlink_metadata(&dir) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(format!("Oturum klasörü okunamadı: {e}")),
    };
    if meta.file_type().is_symlink() {
        fs::remove_dir(&dir)
            .or_else(|_| fs::remove_file(&dir))
            .map_err(|e| format!("Oturum bağlantısı silinemedi: {e}"))?;
        return Ok(!dir.exists());
    }
    if !meta.is_dir() {
        return Err("Oturum yolu bir klasör değil.".to_string());
    }
    let parent = root.join("calismalar").join("sohbetler");
    let canon_parent = fs::canonicalize(&parent)
        .map_err(|e| format!("Sandbox üst klasörü doğrulanamadı: {e}"))?;
    let canon_dir = fs::canonicalize(&dir)
        .map_err(|e| format!("Oturum klasörü doğrulanamadı: {e}"))?;
    if !canon_dir.starts_with(&canon_parent) || canon_dir == canon_parent {
        return Err("Oturum klasörü sandbox dışına işaret ediyor; silme engellendi.".to_string());
    }
    clear_readonly_recursive(&dir);
    fs::remove_dir_all(&dir).map_err(|e| format!("Oturum klasörü silinemedi: {e}"))?;
    if dir.exists() {
        return Err("Oturum klasörü silindikten sonra hâlâ mevcut.".to_string());
    }
    Ok(true)
}

pub(super) fn cleanup_session_generation_runs(data_dir: &Path, sid: &str) {
    let db_path = data_dir.join("veri").join("chat_generation_runs.db");
    if !db_path.exists() {
        return;
    }
    let _ = with_db_write(&db_path, |conn| {
        let _ = conn.execute("DELETE FROM prompt_queue WHERE session_id = ?1", params![sid]);
        let _ = conn.execute("DELETE FROM run_checkpoints WHERE session_id = ?1", params![sid]);
        Ok(())
    });
}

pub(super) fn session_exists_in_db(db_path: &Path, sid: &str) -> bool {
    if !db_path.exists() || sid.trim().is_empty() {
        return false;
    }
    let Ok(conn) = open_sqlite_ro(db_path) else {
        return false;
    };
    conn.query_row(
        "SELECT 1 FROM sessions WHERE id = ?1 LIMIT 1",
        params![sid],
        |_| Ok(()),
    )
    .is_ok()
}

pub(super) async fn api_delete_session(
    State(state): State<Arc<AppState>>,
    AxumPath(sid): AxumPath<String>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if is_session_compacting(&sid) {
        return (
            StatusCode::CONFLICT,
            Json(json!({ "ok": false, "error": "Oturum bağlamı şu an sıkıştırılıyor; birkaç saniye bekleyin." })),
        )
            .into_response();
    }
    // Aktif akış varsa hemen iptal et ve kapanmasını bekle ki arka plan görevi silinen oturumu yeniden oluşturmasın.
    let active_job = state
        .active_streams
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&sid)
        .cloned();
    if let Some(job) = active_job {
        job.inner.lock().unwrap_or_else(|e| e.into_inner()).cancelled = true;
        job.notify.notify_waiters();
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
    let delete_files = q
        .get("delete_files")
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false);
    // Önce DB'den transaction ile sil; DB hatasında dosya/metrik silme (hayalet oturum önlemi).
    if state.paths.session_db.exists() {
        let db_path = state.paths.session_db.clone();
        let sid_db = sid.clone();
        let db_res = tokio::task::spawn_blocking(move || delete_session_from_db(&db_path, &sid_db))
            .await
            .map_err(|e| format!("Veritabanı silme görevi başarısız: {e}"))
            .and_then(|r| r);
        if let Err(err) = db_res {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "ok": false, "error": err })),
            )
                .into_response();
        }
    }
    chat::invalidate_session_prefix_cache(&sid);
    crate::server::bg_jobs::clear_pending_bg_recalls(&sid);
    {
        // Silinen sohbet belge aramasında da bulunmamalı.
        let (data_dir, doc) = (state.paths.data_dir.clone(), minus_rag::conversation_path(&sid));
        let _ = tokio::task::spawn_blocking(move || RagStore::new(&data_dir).forget(&doc)).await;
    }
    {
        let _g = state.metrics_lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut m = load_web_metrics(&state.paths.web_metrics_json);
        if m.remove(&sid).is_some() {
            save_web_metrics(&state.paths.web_metrics_json, &m);
        }
    }
    cleanup_session_generation_runs(&state.paths.data_dir, &sid);
    forget_session_summaries(&state.paths, std::slice::from_ref(&sid));
    // Oturuma ait yapılacaklar dosyası varsa temizle (genel todos.json'a dokunma).
    if !sid.trim().is_empty() {
        let todos_p = session_todos_path(&state, Some(&sid));
        if todos_p != state.paths.todos_json {
            let _ = fs::remove_file(&todos_p);
        }
    }
    let mut deleted_files = false;
    let mut delete_files_error: Option<String> = None;
    if delete_files {
        let root = state.paths.root.clone();
        let sid_clone = sid.clone();
        match tokio::task::spawn_blocking(move || remove_session_sandbox_dir(&root, &sid_clone)).await {
            Ok(Ok(removed)) => deleted_files = removed,
            Ok(Err(err)) => delete_files_error = Some(err),
            Err(err) => delete_files_error = Some(format!("Klasör silme görevi başarısız: {err}")),
        }
    } else if let Some(dir) = session_sandbox_dir(&state.paths.root, &sid) {
        // Dosyaları koru, ancak klasör ağacı tamamen boşsa (0 dosya) yetim bırakma.
        let root = state.paths.root.clone();
        let sid_clone = sid.clone();
        let _ = tokio::task::spawn_blocking(move || {
            if dir.is_dir() && dir_stats_recursive(&dir).0 == 0 {
                let _ = remove_session_sandbox_dir(&root, &sid_clone);
            }
        })
        .await;
    }
    let mut payload = json!({
        "ok": true,
        "deleted_files": deleted_files
    });
    if let Some(err) = delete_files_error {
        payload["delete_files_error"] = Value::String(err);
    }
    Json(payload).into_response()
}

/// Silinen sohbetlerin hafızadaki özetleri de gider; yoksa model artık olmayan sohbeti hatırlar.
pub(super) fn forget_session_summaries(paths: &AppPaths, ids: &[String]) {
    if let Err(e) = minus_memory::forget_session_episodes(&paths.memory_db, ids) {
        eprintln!("[minus] silinen sohbetin özeti hafızadan kaldırılamadı: {e}");
    }
}

fn delete_session_from_db(db_path: &Path, sid: &str) -> Result<(), String> {
    with_db_write(db_path, |conn| {
        let tx = conn.transaction()?;
        tx.execute("DELETE FROM session_items WHERE session_id = ?1", params![sid])?;
        tx.execute("DELETE FROM sessions WHERE id = ?1", params![sid])?;
        minus_memory::compactions::delete_compactions(&tx, sid)?;
        tx.commit()?;
        Ok(())
    })
}

fn row_role_and_user_visible(mjson: Option<&str>) -> (String, bool) {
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

type ForkRow = (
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
fn compute_fork_cutoff(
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

fn count_ui_assistant_turns(rows: &[ForkRow]) -> usize {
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

fn fork_session_in_db(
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

        let rows: Vec<ForkRow> = {
            let mut stmt = tx.prepare(
                "SELECT item_type, message_json, summary_text, agent_name, model, usage_json, position FROM session_items WHERE session_id = ?1 ORDER BY position ASC, id ASC",
            )?;
            
            stmt
                .query_map(params![clean_sid], |r| {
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

        let take_count = compute_fork_cutoff(&rows, up_to_index, up_to_position);
        let assistant_turns = count_ui_assistant_turns(&rows[..take_count]);
        for compaction in minus_memory::compactions::list_compactions(&tx, clean_sid)? {
            let summarized = rows.iter().filter(|r| r.6 < compaction.first_kept_position).count();
            // Dalın dışında kalan mesajları da anlatan özet kopyalanmaz.
            if summarized <= take_count {
                minus_memory::compactions::save_compaction(&tx, new_sid, summarized as i64, &compaction.block)?;
            }
        }

        if let Some(before) = minus_memory::compactions::pruned_before(&tx, clean_sid)? {
            let pruned = rows.iter().take(take_count).filter(|r| r.6 < before).count();
            minus_memory::compactions::save_pruning(&tx, new_sid, pruned as i64)?;
        }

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

pub(super) async fn api_fork_session(
    State(state): State<Arc<AppState>>,
    AxumPath(sid): AxumPath<String>,
    Json(body): Json<Value>,
) -> Response {
    if is_session_compacting(&sid) {
        return (
            StatusCode::CONFLICT,
            Json(json!({ "ok": false, "error": "Oturum bağlamı şu an sıkıştırılıyor; birkaç saniye bekleyin." })),
        )
            .into_response();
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
                let _g = state.metrics_lock.lock().unwrap_or_else(|e| e.into_inner());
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
        Err((status, e)) => (status, Json(json!({ "ok": false, "error": e }))).into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unique_tmp_root(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "minus_sess_del_{}_{}_{}",
            tag,
            std::process::id(),
            now_ms()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp root");
        dir
    }

    #[test]
    fn each_chat_works_in_its_own_folder_and_leaves_it_only_by_explicit_path() {
        let (state, root) = crate::server::tests::make_test_state("workspace");
        fs::write(root.join("a.txt"), "KOK").unwrap();
        let own = session_workspace(&state, Some("s1"));
        assert_eq!(own, root.join("calismalar").join("sohbetler").join("s1"));
        assert_eq!(session_workspace(&state, None), root);
        let run = |tool: &str, args: Value| execute_agent_tool_with_ctx(&state, Some("s1"), tool, &args).combined;

        // Boş sohbette arama Minus köküne kaymaz; klasör ilk komutta oluşur.
        for tool in ["find_files", "search_files"] {
            let out = run(tool, json!({ "pattern": "a.txt", "query": "KOK" }));
            assert!(out.contains("own folder") && !out.contains("a.txt\t"), "{tool}: {out}");
        }
        assert!(run("powershell", json!({ "command": "(Get-Location).Path" })).contains("s1") && own.is_dir());
        assert!(!run("read_file", json!({ "path": "a.txt" })).contains("KOK"));

        // Kabuğun köke yazdığı dosya okunur ve yerinde güncellenir, alt klasörde kopyası oluşmaz.
        run("powershell", json!({ "command": "Set-Content b.txt BIR" }));
        assert!(run("read_file", json!({ "path": "b.txt" })).contains("BIR"));
        run("write_file", json!({ "path": "b.txt", "content": "IKI" }));
        assert_eq!(fs::read_to_string(own.join("b.txt")).unwrap(), "IKI");
        assert!(!own.join("belgeler").exists());
        let found = run("find_files", json!({ "pattern": "*.txt" }));
        assert!(found.lines().any(|l| l.starts_with("b.txt")) && !found.contains("a.txt"), "{found}");

        // Yolu açıkça verilen başka yer serbest.
        assert!(run("read_file", json!({ "path": root.join("a.txt") })).contains("KOK"));
        assert!(resolve_command_cwd(&state, Some("s1"), &json!({ "cwd": root })).is_ok());
        assert!(resolve_command_cwd(&state, Some("s1"), &json!({ "cwd": root.join("yok") })).unwrap_err().contains("does not exist"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn newest_files_skips_hidden_and_build_folders() {
        let dir = std::env::temp_dir().join(format!("minus_cikti_{}", std::process::id()));
        for name in ["belgeler/rapor.pdf", "node_modules/a.js", ".git/b.txt"] {
            let path = dir.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "x").unwrap();
        }
        let files = newest_files(&dir, 10);
        assert_eq!(files.len(), 1);
        assert!(files[0]["path"].as_str().unwrap().ends_with("rapor.pdf"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn session_sandbox_dir_rejects_traversal_and_invalid_ids() {
        let root = Path::new("C:\\dummy\\root");
        assert!(session_sandbox_dir(root, "").is_none());
        assert!(session_sandbox_dir(root, "   ").is_none());
        assert!(session_sandbox_dir(root, "..").is_none());
        assert!(session_sandbox_dir(root, "a/b").is_none());
        assert!(session_sandbox_dir(root, "a\\b").is_none());
        assert!(session_sandbox_dir(root, "has space").is_none());
        assert!(session_sandbox_dir(root, "bad\0id").is_none());
        assert!(session_sandbox_dir(root, &"a".repeat(97)).is_none());
        let ok = session_sandbox_dir(root, "sess_123-abc").expect("valid id");
        assert!(ok.ends_with(Path::new("calismalar").join("sohbetler").join("sess_123-abc")));
    }

    #[test]
    fn remove_session_sandbox_dir_deletes_nested_and_readonly_files_and_keeps_siblings() {
        let root = unique_tmp_root("nested_ro");
        let target = root.join("calismalar").join("sohbetler").join("victim-1");
        let sibling = root.join("calismalar").join("sohbetler").join("keep-2");
        let deep = target.join("a").join("b").join("c");
        fs::create_dir_all(&deep).expect("create deep dir");
        fs::create_dir_all(&sibling).expect("create sibling dir");

        let normal_file = target.join("note.txt");
        let ro_file = deep.join("locked.bin");
        let sibling_file = sibling.join("safe.txt");
        fs::write(&normal_file, b"hello").expect("write normal");
        fs::write(&ro_file, b"readonly payload").expect("write ro");
        fs::write(&sibling_file, b"must survive").expect("write sibling");

        let mut perms = fs::metadata(&ro_file).expect("meta").permissions();
        perms.set_readonly(true);
        fs::set_permissions(&ro_file, perms).expect("set readonly");

        // Verify dir_stats_recursive counts both files
        let (cnt, bytes) = dir_stats_recursive(&target);
        assert_eq!(cnt, 2);
        assert_eq!(bytes, 5 + 16);

        let removed = remove_session_sandbox_dir(&root, "victim-1").expect("remove should succeed");
        assert!(removed, "expected directory to be removed");
        assert!(!target.exists(), "target sandbox dir must not exist");
        assert!(!normal_file.exists(), "normal file must be gone");
        assert!(!ro_file.exists(), "readonly file must be gone");
        assert!(sibling.exists() && sibling_file.exists(), "sibling session must remain untouched");

        // Second removal returns Ok(false) cleanly
        let removed_again = remove_session_sandbox_dir(&root, "victim-1").expect("idempotent remove");
        assert!(!removed_again);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn remove_session_sandbox_dir_rejects_invalid_id() {
        let root = unique_tmp_root("bad_id");
        let err = remove_session_sandbox_dir(&root, "../escape").unwrap_err();
        assert!(err.contains("Geçersiz"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn cleanup_session_generation_runs_removes_only_target_session() {
        let root = unique_tmp_root("gen_runs");
        let store = GenerationRunStore::new(&root);
        let _ = store.enqueue_prompt("victim-1", "q1").expect("enqueue victim");
        let _ = store.enqueue_prompt("keep-2", "q2").expect("enqueue keep");

        let db_path = root.join("veri").join("chat_generation_runs.db");
        with_db_write(&db_path, |conn| {
            conn.execute(
                "INSERT INTO run_checkpoints (run_id, session_id, round, status, state_json, updated_at_ms) VALUES ('r1', 'victim-1', 1, 'running', '{}', 100)",
                [],
            )?;
            ensure_session_columns(conn);
            conn.execute(
                "INSERT INTO run_checkpoints (run_id, session_id, round, status, state_json, updated_at_ms) VALUES ('r2', 'keep-2', 1, 'running', '{}', 100)",
                [],
            )?;
            Ok(())
        })
        .expect("insert checkpoints");

        cleanup_session_generation_runs(&root, "victim-1");

        let conn = rusqlite::Connection::open(&db_path).expect("open db");
        let victim_q: i64 = conn
            .query_row("SELECT COUNT(*) FROM prompt_queue WHERE session_id = 'victim-1'", [], |r| r.get(0))
            .unwrap();
        let keep_q: i64 = conn
            .query_row("SELECT COUNT(*) FROM prompt_queue WHERE session_id = 'keep-2'", [], |r| r.get(0))
            .unwrap();
        let victim_c: i64 = conn
            .query_row("SELECT COUNT(*) FROM run_checkpoints WHERE session_id = 'victim-1'", [], |r| r.get(0))
            .unwrap();
        let keep_c: i64 = conn
            .query_row("SELECT COUNT(*) FROM run_checkpoints WHERE session_id = 'keep-2'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(victim_q, 0);
        assert_eq!(keep_q, 1);
        assert_eq!(victim_c, 0);
        assert_eq!(keep_c, 1);

        let _ = fs::remove_dir_all(&root);
    }

    fn setup_fork_db(root: &Path) -> PathBuf {
        let db_path = root.join("veri").join("sessions.db");
        fs::create_dir_all(db_path.parent().unwrap()).expect("mkdir veri");
        with_db_write(&db_path, |conn| {
            conn.execute_batch(
                "CREATE TABLE sessions (
                    id TEXT PRIMARY KEY,
                    created_at TEXT,
                    title TEXT,
                    working_dir TEXT,
                    input_tokens INTEGER DEFAULT 0,
                    output_tokens INTEGER DEFAULT 0,
                    cost REAL DEFAULT 0.0,
                    starred INTEGER DEFAULT 0,
                    safety_policy TEXT DEFAULT 'default',
                    origin TEXT DEFAULT 'web'
                );
                CREATE TABLE session_items (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    session_id TEXT,
                    position INTEGER,
                    item_type TEXT,
                    agent_name TEXT,
                    message_json TEXT,
                    summary_text TEXT,
                    model TEXT,
                    usage_json TEXT
                );",
            )?;
            ensure_session_columns(conn);
            conn.execute(
                "INSERT INTO sessions (id, created_at, title, working_dir, safety_policy, origin) VALUES ('src-1', '2026-12-27T00:00:00Z', 'Ana Sohbet', 'C:\\proj', 'strict', 'web')",
                [],
            )?;
            let msgs = [
                (0, r#"{"role":"user","content":"Soru 1"}"#),
                (1, r#"{"role":"assistant","content":"","tool_calls":[{"id":"c1"}]}"#),
                (2, r#"{"role":"tool","tool_call_id":"c1","content":"sonuc 1"}"#),
                (3, r#"{"role":"assistant","content":"","tool_calls":[{"id":"c2"}]}"#),
                (4, r#"{"role":"tool","tool_call_id":"c2","content":"sonuc 2"}"#),
                (5, r#"{"role":"assistant","content":"Final Yanit 1"}"#),
                (6, r#"{"role":"user","content":"Soru 2"}"#),
                (7, r#"{"role":"assistant","content":"Final Yanit 2"}"#),
            ];
            for (pos, mjson) in msgs {
                conn.execute(
                    "INSERT INTO session_items (session_id, position, item_type, message_json) VALUES ('src-1', ?1, 'message', ?2)",
                    params![pos, mjson],
                )?;
            }
            Ok(())
        })
        .expect("setup fork db");
        db_path
    }

    #[test]
    fn fork_session_rejects_missing_source_without_creating_orphan() {
        let root = unique_tmp_root("fork_missing");
        let db_path = setup_fork_db(&root);
        let (status, err) = fork_session_in_db(&db_path, "does-not-exist", "fork-bad", "C:\\def", -1, None)
            .unwrap_err();
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert!(err.contains("bulunamadı"));

        let conn = rusqlite::Connection::open(&db_path).expect("open db");
        let cnt: i64 = conn
            .query_row("SELECT COUNT(*) FROM sessions WHERE id = 'fork-bad'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(cnt, 0, "kaynak yoksa yetim dal satırı oluşmamalı");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn fork_session_groups_multi_step_tool_loops_matching_ui() {
        let root = unique_tmp_root("fork_tools");
        let db_path = setup_fork_db(&root);

        // UI idx 0 = user1 (1 row)
        let (title0, copied0, turns0) =
            fork_session_in_db(&db_path, "src-1", "fork-0", "C:\\def", 0, None).unwrap();
        assert_eq!(title0, "Ana Sohbet");
        assert_eq!(copied0, 1);
        assert_eq!(turns0, 0);

        // UI idx 1 = user1 + ALL 5 assistant/tool rows (pos 0..=5 -> 6 rows, 1 assistant turn)
        let (_, copied1, turns1) =
            fork_session_in_db(&db_path, "src-1", "fork-1", "C:\\def", 1, None).unwrap();
        assert_eq!(copied1, 6, "tüm tool çağrıları ve sonuçları dahil edilmeli");
        assert_eq!(turns1, 1);

        // UI idx 2 = user1 + assistant_turn1 + user2 (7 rows, 1 assistant turn)
        let (_, copied2, turns2) =
            fork_session_in_db(&db_path, "src-1", "fork-2", "C:\\def", 2, None).unwrap();
        assert_eq!(copied2, 7);
        assert_eq!(turns2, 1);

        // UI idx 3 = full conversation (8 rows, 2 assistant turns)
        let (_, copied3, turns3) =
            fork_session_in_db(&db_path, "src-1", "fork-3", "C:\\def", 3, None).unwrap();
        assert_eq!(copied3, 8);
        assert_eq!(turns3, 2);

        // Verify source session is completely untouched
        let conn = rusqlite::Connection::open(&db_path).expect("open db");
        let src_cnt: i64 = conn
            .query_row("SELECT COUNT(*) FROM session_items WHERE session_id = 'src-1'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(src_cnt, 8);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn fork_session_by_position_keeps_trailing_tool_results() {
        let root = unique_tmp_root("fork_pos");
        let db_path = setup_fork_db(&root);

        // Position 1 is assistant tool_call c1; position 2 is tool result c1.
        // Forking with up_to_position=1 must include position 2 so c1 isn't orphaned,
        // and must NOT leak position 3 (next assistant step) or position 6 (next user).
        let (_, copied, turns) =
            fork_session_in_db(&db_path, "src-1", "fork-pos", "C:\\def", 99, Some(1)).unwrap();
        assert_eq!(copied, 3);
        assert_eq!(turns, 1);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_branch_is_its_own_chat_that_knows_its_source() {
        let root = unique_tmp_root("fork_meta");
        let db_path = setup_fork_db(&root);
        let (_, copied, _) = fork_session_in_db(&db_path, "src-1", "fork-a", "C:\\def", 1, None).unwrap();

        let conn = rusqlite::Connection::open(&db_path).expect("open db");
        let (title, wd, policy): (String, String, String) =
            conn.query_row("SELECT title, working_dir, safety_policy FROM sessions WHERE id = 'fork-a'", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap();
        assert_eq!((title.as_str(), wd.as_str(), policy.as_str()), ("", "C:\\def", "strict"), "başlığı ilk mesajı verir, klasörü kendinindir");
        assert_eq!(branch_of(&conn, "fork-a"), json!({ "of": "src-1", "title": "Ana Sohbet", "items": copied }));
        assert_eq!(branch_of(&conn, "src-1"), Value::Null);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_chat_is_found_by_what_was_said_in_it() {
        let root = unique_tmp_root("icerik");
        let db = setup_fork_db(&root);
        with_db_write(&db, |conn| {
            conn.execute("INSERT INTO sessions (id, created_at, title) VALUES ('gezi', '2026-01-01T00:00:00Z', 'Plan'), ('arac', '2026-01-01T00:00:00Z', 'Başka')", [])?;
            let rows = [
                ("gezi", 0, json!({ "role": "user", "content": "Yazın IĞDIR'a gidip Ağrı Dağı'nı görmek istiyorum" }).to_string()),
                ("arac", 0, json!({ "role": "tool", "content": "ığdır" }).to_string()),
                ("arac", 1, "bozuk satır ığdır".to_string()),
            ];
            for (sid, pos, message) in rows {
                conn.execute("INSERT INTO session_items (session_id, position, item_type, message_json) VALUES (?1, ?2, 'message', ?3)", params![sid, pos, message])?;
            }
            Ok(())
        })
        .unwrap();
        let conn = rusqlite::Connection::open(&db).unwrap();
        let needle = minus_core::fold_tr_lower("ığdır");
        let saying = sessions_saying(&conn, &needle).unwrap();
        assert_eq!(saying.keys().collect::<Vec<_>>(), ["gezi"]);
        assert!(saying["gezi"].contains("IĞDIR'a gidip"));
        assert_eq!(newest_sessions(&conn, &Default::default(), &serde_json::Map::new(), &needle, &saying, 50).unwrap(), ["gezi"]);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn long_tool_output_is_cut_for_the_screen_only() {
        let mut tool = json!({ "role": "tool", "content": "ş".repeat(9000), "tool_meta": { "stdout": "kısa" } });
        shorten_tool_output_for_ui(&mut tool);
        assert_eq!(tool["content"].as_str().unwrap().chars().count(), 4000);
        assert_eq!(tool["tool_meta"]["stdout"], "kısa");
        let mut answer = json!({ "role": "assistant", "content": "ş".repeat(9000) });
        shorten_tool_output_for_ui(&mut answer);
        assert_eq!(answer["content"].as_str().unwrap().chars().count(), 9000);
    }

    #[test]
    fn chats_never_written_in_are_not_listed_and_old_ones_go() {
        let root = unique_tmp_root("unused");
        let db = setup_fork_db(&root);
        with_db_write(&db, |conn| {
            conn.execute("INSERT INTO sessions (id, created_at, title, starred) VALUES ('eski', '2020-01-01T00:00:00Z', '', 0), ('yildizli', '2020-01-01T00:00:00Z', '', 1), ('yeni', strftime('%Y-%m-%dT%H:%M:%SZ', 'now'), '', 0)", [])
        })
        .unwrap();
        forget_unused_sessions(&db);
        let conn = rusqlite::Connection::open(&db).unwrap();
        let left: Vec<String> = conn.prepare("SELECT id FROM sessions ORDER BY id").unwrap().query_map([], |r| r.get(0)).unwrap().flatten().collect();
        assert_eq!(left, ["src-1", "yeni", "yildizli"]);
        let list = |running: &[&str]| newest_sessions(&conn, &running.iter().map(|s| s.to_string()).collect(), &serde_json::Map::new(), "", &HashMap::new(), 50).unwrap();
        assert_eq!(list(&[]), ["src-1"]);
        assert!(list(&["yeni"]).contains(&"yeni".to_string()), "ilk mesajı hazırlanan sohbet görünür");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn delete_session_from_db_removes_items_and_session_in_tx_and_fails_on_missing_schema() {
        let root = unique_tmp_root("del_tx");
        let db_path = setup_fork_db(&root);
        delete_session_from_db(&db_path, "src-1").expect("delete should succeed");

        let conn = rusqlite::Connection::open(&db_path).expect("open db");
        let cnt_s: i64 = conn
            .query_row("SELECT COUNT(*) FROM sessions WHERE id = 'src-1'", [], |r| r.get(0))
            .unwrap();
        let cnt_i: i64 = conn
            .query_row("SELECT COUNT(*) FROM session_items WHERE session_id = 'src-1'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(cnt_s, 0);
        assert_eq!(cnt_i, 0);

        let empty_db = root.join("missing_tables.db");
        let _ = rusqlite::Connection::open(&empty_db).unwrap();
        assert!(delete_session_from_db(&empty_db, "src-1").is_err());
        let _ = fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn a_deleted_chat_is_gone_from_document_search() {
        let (state, dir) = crate::server::tests::make_test_state("sohbet_belge");
        let rag = RagStore::new(&state.paths.data_dir);
        for id in ["giden", "kalan"] {
            rag.ingest_text(&minus_rag::conversation_path(id), "conversation", "OpalArsiv konuşuldu", 0).unwrap();
        }
        api_delete_session(State(state.clone()), AxumPath("giden".to_string()), Query(HashMap::new())).await;
        let left: Vec<String> = rag.search_hybrid("OpalArsiv", None, 5).into_iter().map(|h| h.doc_path).collect();
        assert_eq!(left, [minus_rag::conversation_path("kalan")]);
        let _ = fs::remove_dir_all(dir);
    }
}

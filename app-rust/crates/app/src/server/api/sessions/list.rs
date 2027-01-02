//! Sohbet listesi ve yeni sohbet.

use super::*;

/// Sonradan eklenen sütunlar ve dizin. `branch_*`: dallanan sohbetin kaynağı ve ondan gelen ileti sayısı.
pub(in super::super) fn ensure_session_columns(conn: &rusqlite::Connection) {
    // Her listeleme, yükleme ve kayıt sohbetin satırlarını arar; dizinsiz her biri bütün tabloyu okurdu.
    let _ = conn.execute("CREATE INDEX IF NOT EXISTS idx_session_items_session ON session_items(session_id, position)", []);
    for column in ["branch_of TEXT DEFAULT ''", "branch_title TEXT DEFAULT ''", "branch_items INTEGER DEFAULT 0"] {
        let _ = conn.execute(&format!("ALTER TABLE sessions ADD COLUMN {column}"), []);
    }
}

/// Sohbetin nereden dallandığı; dal değilse `null`.
pub(super) fn branch_of(conn: &rusqlite::Connection, sid: &str) -> Value {
    conn.query_row("SELECT branch_of, branch_title, branch_items FROM sessions WHERE id = ?1 AND branch_of != ''", [sid], |r| {
        Ok(json!({ "of": r.get::<_, String>(0)?, "title": r.get::<_, String>(1)?, "items": r.get::<_, i64>(2)? }))
    })
    .unwrap_or(Value::Null)
}

/// Açılıp hiç yazılmadan bırakılan sohbetler silinir; son bir gününkine dokunulmaz.
pub(in super::super) fn forget_unused_sessions(db: &Path) {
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

/// İçinde aranan söz geçen sohbetler ve geçtiği yerin kısa metni. Yalnız kullanıcının ve modelin yazdığına bakılır.
pub(super) fn sessions_saying(conn: &rusqlite::Connection, needle: &str) -> rusqlite::Result<HashMap<String, String>> {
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
pub(super) fn newest_sessions(conn: &rusqlite::Connection, running: &std::collections::HashSet<String>, metrics: &serde_json::Map<String, Value>, needle: &str, saying: &HashMap<String, String>, limit: usize) -> rusqlite::Result<Vec<String>> {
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

pub(in super::super) async fn api_list_sessions(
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
    let running_ids = running_sessions(&state);
    let mut out = Vec::new();
    if state.paths.session_db.exists() {
        let metrics_map = {
            let _g = state.metrics_lock.locked();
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
                let mapper = |r: &rusqlite::Row<'_>| session_row(r, &conn, &metrics_map, &running_ids, &saying);
                if let Ok(rows) = stmt.query_map(params![wanted], mapper) {
                    out.extend(rows.flatten());
                }
            }
        }
    }
    sort_sessions(&mut out);
    out.truncate(limit.max(0) as usize);
    json!({
        "sessions": out
    })
    })
    .await
    .unwrap_or_else(|_| json!({ "sessions": [] }));
    Json(res)
}

fn running_sessions(state: &AppState) -> std::collections::HashSet<String> {
    let running_ids: std::collections::HashSet<String> = {
        let map = state.active_streams.locked();
        map.iter()
            .filter_map(|(sid, job)| {
                let inner = job.inner.locked();
                if !inner.done {
                    Some(sid.clone())
                } else {
                    None
                }
            })
            .collect()
    };
    running_ids
}

fn session_row(r: &rusqlite::Row<'_>, conn: &rusqlite::Connection, metrics_map: &serde_json::Map<String, Value>, running_ids: &std::collections::HashSet<String>, saying: &HashMap<String, String>) -> rusqlite::Result<Value> {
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
    let branch = branch_of(conn, &id);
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
}

/// Yıldızlılar önce, sonra en son güncellenen.
fn sort_sessions(out: &mut [Value]) {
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
}

/// Sohbetin çalışma klasörü kendi sandbox'ıdır: komutlar ve göreli yollar orada çözülür. Oturumsuz çağrılarda Minus kökü.
pub(in super::super) fn session_workspace(state: &AppState, sid: Option<&str>) -> PathBuf {
    sid.and_then(|s| session_sandbox_dir(&state.paths.root, s)).unwrap_or_else(|| state.paths.root.clone())
}

pub(in super::super) async fn api_create_session(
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

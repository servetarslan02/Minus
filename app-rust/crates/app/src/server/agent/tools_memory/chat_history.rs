//! Geçmiş sohbet araçları.

use super::*;

pub(super) fn session_search_tool(state: &AppState, args: &Value) -> Option<String> {
    Some({
        let q = args.get("query").and_then(|v| v.as_str()).unwrap_or("");
        let raw_lim = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(10);
        let hits = if raw_lim == 0 {
            Vec::new()
        } else {
            search_sessions_history(&state.paths.session_db, q, raw_lim.clamp(1, 50) as usize)
        };
        short_results::session_hits(&hits)
    })
}

pub(super) fn list_sessions_tool(state: &AppState, args: &Value) -> Option<String> {
    Some({
        let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(15).clamp(1, 50) as i64;
        let mut rows = Vec::new();
        if let Ok(conn) = open_sqlite_ro(&state.paths.session_db)
            && let Ok(mut stmt) = conn.prepare(
                "SELECT id, created_at, title FROM sessions ORDER BY created_at DESC LIMIT ?1",
            )
                && let Ok(mapped) = stmt.query_map(params![limit], |r| {
                    Ok(json!({
                        "id": r.get::<_, String>(0)?,
                        "created_at": r.get::<_, String>(1).unwrap_or_default(),
                        "title": r.get::<_, String>(2).unwrap_or_default(),
                    }))
                }) {
                    for row in mapped.flatten() {
                        rows.push(row);
                    }
                }
        short_results::sessions(&rows)
    })
}

pub(super) fn read_session_tool(state: &AppState, args: &Value) -> Option<String> {
    Some({
        let mut sid = args.get("session_id").or_else(|| args.get("id")).and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
        if (sid.is_empty() || sid == "-1")
            && let Ok(conn) = open_sqlite_ro(&state.paths.session_db)
                && let Ok(latest) = conn.query_row(
                    "SELECT id FROM sessions ORDER BY created_at DESC LIMIT 1",
                    [],
                    |r| r.get::<_, String>(0),
                ) {
                    sid = latest;
                }
        if sid.is_empty() {
            return Some("Kayıtlı oturum bulunamadı.".to_string());
        }
        if !session_exists_in_db(&state.paths.session_db, &sid) {
            return Some(format!("Error: no chat with id={sid}. Get the id from list_sessions or session_search."));
        }
        // Bir sayfaya sığacak kadarı ve geçilenler okunur; daha eskisi varsa sayfa bunu söyler.
        let skip = args.get("skip").and_then(|v| v.as_u64()).unwrap_or(0).min(100_000) as usize;
        let window = skip + 60;
        let msgs = load_session_messages(&state.paths.session_db, &sid, None, HistoryRange::Last(window as i64));
        short_results::session(&sid, &msgs, skip, msgs.len() >= window)
    })
}

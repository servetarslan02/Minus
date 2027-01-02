//! Hafıza kaydı ve bilgi grafı araçları.

use super::*;

pub(super) fn memory_add_tool(state: &AppState, args: &Value) -> Option<String> {
    Some({
        let icerik = args.get("content").and_then(|v| v.as_str()).unwrap_or("").trim();
        let cat = args.get("category").and_then(|v| v.as_str()).map_or("genel", crate::memory::stored_category);
        let kw = args.get("keywords").and_then(|v| v.as_str()).unwrap_or("");
        let ws = args.get("workspace").and_then(|v| v.as_str()).unwrap_or("");
        let raw_imp = args.get("importance").and_then(|v| v.as_f64()).unwrap_or(0.7);
        let imp = if raw_imp.is_finite() { raw_imp.clamp(0.0, 1.0) } else { 0.7 };
        if icerik.is_empty() {
            return Some("Error: content is empty".to_string());
        }
        let memory = crate::memory::Memory::new(&state.paths);
        let fact = NewFact { content: icerik.into(), category: cat.into(), keywords: kw.into(), importance: imp, workspace: ws.into() };
        let done = match remember_blocking(&memory, fact) {
            Ok(Remembered::Known(id, known)) => Ok(format!("Already remembered (id={id}): {known}\nThis fact is stored; do not add it again.")),
            Ok(Remembered::Added(id)) => Ok(format!("Memory saved (id={id}, category={cat}). This fact is stored; do not add it again.")),
            Ok(Remembered::Replaced(id, old)) => Ok(format!("Memory saved (id={id}) and replaced outdated memory {old:?}. This fact is stored; do not add it again.")),
            Err(e) => Err(e),
        };
        crate::memory::index_in_background(memory.clone());
        crate::memory::refresh_summary_in_background(memory, false);
        match done {
            Ok(report) => report,
            Err(e) => format!("Error: {e}"),
        }
    })
}

pub(super) fn memory_add_temp_tool(state: &AppState, args: &Value) -> Option<String> {
    Some({
        let icerik = args.get("content").and_then(|v| v.as_str()).unwrap_or("").trim();
        let cat = args.get("category").and_then(|v| v.as_str()).unwrap_or("temp");
        let kw = args.get("keywords").and_then(|v| v.as_str()).unwrap_or("temp");
        let ws = args.get("workspace").and_then(|v| v.as_str()).unwrap_or("");
        let raw_imp = args.get("importance").and_then(|v| v.as_f64()).unwrap_or(0.25);
        let imp = if raw_imp.is_finite() { raw_imp.clamp(0.0, 0.34) } else { 0.25 };
        if icerik.is_empty() {
            return Some("Error: content is empty".to_string());
        }
        match add_memory_scoped(&state.paths.memory_db, icerik, cat, kw, imp, ws) {
            Ok(id) => {
                format!("Temporary memory saved (id={id}, category={cat}).")
            }
            Err(e) => format!("Error: {e}"),
        }
    })
}

pub(super) fn memory_update_tool(state: &AppState, args: &Value) -> Option<String> {
    Some({
        let Some(old_id) = args.get("id").and_then(|v| v.as_i64()) else {
            return Some("Error: id is required".to_string());
        };
        let icerik = args.get("content").and_then(|v| v.as_str()).unwrap_or("").trim();
        if icerik.is_empty() {
            return Some("Error: content is empty".to_string());
        }
        let ws = args.get("workspace").and_then(|v| v.as_str()).map(str::trim).unwrap_or("");
        if !ws.is_empty() && state.paths.memory_db.exists()
            && let Ok(conn) = open_sqlite_ro(&state.paths.memory_db)
            && let Ok(row_ws) = conn.query_row(
                "SELECT COALESCE(workspace, '') FROM memory_items WHERE id = ?1",
                params![old_id],
                |r| r.get::<_, String>(0),
            )
            && !row_ws.is_empty()
            && !row_ws.eq_ignore_ascii_case(ws)
        {
            return Some("Error: memory item belongs to a different workspace".to_string());
        }
        let cat = args.get("category").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty());
        let imp = args
            .get("importance")
            .and_then(|v| v.as_f64())
            .map(|v| if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.7 });
        match supersede_memory(&state.paths.memory_db, old_id, icerik, cat, imp) {
            Ok(new_id) => {
                let memory = crate::memory::Memory::new(&state.paths);
                crate::memory::index_in_background(memory.clone());
                crate::memory::refresh_summary_in_background(memory, false);
                format!("Memory updated non-destructively: old id={old_id} (superseded) -> new id={new_id}.")
            }
            Err(e) => format!("Error: {e}"),
        }
    })
}

pub(super) fn memory_delete_tool(state: &AppState, args: &Value) -> Option<String> {
    Some({
        let Some(id) = args.get("id").and_then(|v| v.as_i64()) else {
            return Some("Error: id is required. Find it with memory_search.".to_string());
        };
        match minus_memory::delete_memory(&state.paths.memory_db, id) {
            Ok(removed) if removed.is_empty() => format!("Error: no memory with id={id}. Find the right id with memory_search."),
            Ok(removed) => {
                let report = format!("Deleted permanently (id={id}): {}", removed[0]);
                crate::memory::refresh_summary_in_background(crate::memory::Memory::new(&state.paths), true);
                report
            }
            Err(e) => format!("Error: {e}"),
        }
    })
}

pub(super) fn memory_graph_add_tool(state: &AppState, args: &Value) -> Option<String> {
    Some({
        let ozne = args.get("subject").and_then(|v| v.as_str()).unwrap_or("").trim();
        let iliski = args
            .get("relation")
            .or_else(|| args.get("predicate"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim();
        let nesne = args.get("object").and_then(|v| v.as_str()).unwrap_or("").trim();
        match crate::v4::extras::memory_graph::add_edge(&state.paths.memory_db, args, 0.85) {
            Ok((id, superseded)) => {
                if superseded > 0 {
                    format!("Knowledge graph updated (id={id}): '{ozne} --[{iliski}]--> {nesne}' ({superseded} conflicting records superseded).")
                } else {
                    format!("Added to knowledge graph (id={id}): '{ozne} --[{iliski}]--> {nesne}'.")
                }
            }
            Err(e) => format!("Error: {e}"),
        }
    })
}

pub(super) fn memory_graph_query_tool(state: &AppState, args: &Value) -> Option<String> {
    Some({
        let q = args.get("query").and_then(|v| v.as_str()).unwrap_or("");
        let hist = args.get("include_history").and_then(|v| v.as_bool()).unwrap_or(false);
        let raw_lim = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(10);
        let query = EdgeQuery { text: q, workspace: "", history: hist, as_of: args.get("as_of").and_then(|v| v.as_str()), known_at: None, limit: raw_lim.min(200) as usize, relevance: Relevance::Loose };
        match find_memory_edges(&state.paths.memory_db, &query) {
            Ok(rows) => short_results::edges(&rows),
            Err(e) => format!("Error: {e}"),
        }
    })
}

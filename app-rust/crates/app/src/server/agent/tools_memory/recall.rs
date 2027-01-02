//! Hafıza arama ve durum araçları.

use super::*;

pub(super) fn memory_search_tool(state: &AppState, args: &Value) -> Option<String> {
    Some({
        let q = args.get("query").and_then(|v| v.as_str()).unwrap_or("");
        let cat = args.get("category").and_then(|v| v.as_str()).unwrap_or("");
        let ws = args.get("workspace").and_then(|v| v.as_str()).unwrap_or("");
        let vector = crate::memory::query_vector_blocking(&crate::memory::Memory::new(&state.paths), q);
        let query = MemoryQuery { text: q, vector: vector.as_ref(), category: cat, workspace: ws, limit: 10, relevance: Relevance::Loose };
        let found = search_memories(&state.paths.memory_db, &query);
        crate::memory::mark_used(&state.paths.memory_db, &found);
        let rows: Vec<Value> = found
            .iter()
            .map(|m| json!({ "id": m["id"], "content": m["content"], "category": m["category"], "updated_at": m["updated_at"] }))
            .collect();
        short_results::memories(&rows)
    })
}

pub(super) fn memory_status_tool(state: &AppState, _name: &str) -> Option<String> {
    Some({
        if !state.paths.memory_db.exists() {
            format!(
                "Aktif hafıza kaydı: 0, bilgi grafı kenarı: 0 (DB henüz oluşturulmadı: {})",
                state.paths.memory_db.display()
            )
        } else {
            match open_sqlite_ro(&state.paths.memory_db) {
                Ok(conn) => {
                    let has_items = conn
                        .query_row(
                            "SELECT 1 FROM sqlite_master WHERE type='table' AND name='memory_items' LIMIT 1",
                            [],
                            |_| Ok(true),
                        )
                        .unwrap_or(false);
                    let active_cnt: Result<i64, String> = if has_items {
                        conn.query_row(
                            "SELECT COUNT(*) FROM memory_items WHERE status = 'active'",
                            [],
                            |r| r.get(0),
                        )
                        .map_err(|e| e.to_string())
                    } else {
                        Ok(0)
                    };
                    let has_edges = conn
                        .query_row(
                            "SELECT 1 FROM sqlite_master WHERE type='table' AND name='memory_edges' LIMIT 1",
                            [],
                            |_| Ok(true),
                        )
                        .unwrap_or(false);
                    let edge_cnt: Result<i64, String> = if has_edges {
                        conn.query_row(
                            "SELECT COUNT(*) FROM memory_edges WHERE status = 'active'",
                            [],
                            |r| r.get(0),
                        )
                        .map_err(|e| e.to_string())
                    } else {
                        Ok(0)
                    };
                    match (active_cnt, edge_cnt) {
                        (Ok(mc), Ok(ec)) => format!(
                            "Aktif hafıza kaydı: {mc}, bilgi grafı kenarı: {ec} (DB: {})",
                            state.paths.memory_db.display()
                        ),
                        (Err(e), _) | (_, Err(e)) => format!(
                            "Error: memory status query failed ({}): {e}",
                            state.paths.memory_db.display()
                        ),
                    }
                }
                Err(e) => format!(
                    "Error: memory database not readable ({}): {e}",
                    state.paths.memory_db.display()
                ),
            }
        }
    })
}

pub(super) fn memory_consolidate_tool(state: &AppState, args: &Value) -> Option<String> {
    Some({
        let dry_run = args.get("dry_run").and_then(|v| v.as_bool()).unwrap_or(false);
        let max_age_days = args
            .get("max_age_days")
            .and_then(|v| v.as_i64())
            .unwrap_or(90)
            .clamp(1, 3650);
        let raw_imp = args.get("max_importance").and_then(|v| v.as_f64()).unwrap_or(0.35);
        let max_importance = if raw_imp.is_finite() { raw_imp.clamp(0.0, 1.0) } else { 0.35 };
        let stale = match prune_old_memories(&state.paths.memory_db, max_age_days, max_importance, dry_run) {
            Ok(n) => n,
            Err(e) => return Some(format!("Error: {e}")),
        };
        if dry_run {
            format!("Preview: {stale} unused low-importance memories would be archived (max_age_days={max_age_days}, max_importance={max_importance:.2}). Nothing is ever deleted.")
        } else {
            match minus_memory::consolidate_memories(&state.paths.memory_db) {
                Ok(done) => format!("Memory consolidated: {} duplicates merged, {stale} unused low-importance memories archived. Nothing was deleted.", done["merged"]),
                Err(e) => format!("Error: {e}"),
            }
        }
    })
}

pub(super) fn memory_archive_tool(state: &AppState) -> Option<String> {
    Some({
        let backup_dir = state
            .paths
            .memory_db
            .parent()
            .unwrap_or(&state.paths.data_dir)
            .join("yedekler");
        match backup_memory_db(&state.paths.memory_db, &backup_dir) {
            Ok(p) => format!("Hafıza yedeklendi: {p}"),
            Err(e) => format!("Error: memory backup failed: {e}"),
        }
    })
}

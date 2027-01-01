use super::*;
use crate::memory::{remember_blocking, NewFact, Remembered};

pub(super) fn try_exec_memory_tool(state: &AppState, name: &str, args: &Value) -> Option<String> {
    let out = match name {
        "memory_search" | "memory_context" => {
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
            if rows.is_empty() {
                return Some("No matching memory.".to_string());
            }
            truncate_utf8_chars(&serde_json::to_string_pretty(&rows).unwrap_or_default(), 8000)
        }
        "memory_status" => {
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
        }
        "memory_consolidate" => {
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
        }
        "memory_archive" => {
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
        }
        "memory_add" => {
            let icerik = args.get("content").and_then(|v| v.as_str()).unwrap_or("").trim();
            let cat = args.get("category").and_then(|v| v.as_str()).unwrap_or("genel");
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
            crate::memory::refresh_summary_in_background(memory, Vec::new());
            match done {
                Ok(report) => report,
                Err(e) => format!("Error: {e}"),
            }
        }
        "memory_add_temp" => {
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
        }
        "memory_update" => {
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
                    crate::memory::refresh_summary_in_background(memory, Vec::new());
                    format!("Memory updated non-destructively: old id={old_id} (superseded) -> new id={new_id}.")
                }
                Err(e) => format!("Error: {e}"),
            }
        }
        "memory_delete" => {
            let Some(id) = args.get("id").and_then(|v| v.as_i64()) else {
                return Some("Error: id is required. Find it with memory_search.".to_string());
            };
            match minus_memory::delete_memory(&state.paths.memory_db, id) {
                Ok(removed) if removed.is_empty() => format!("No memory with id={id}. Find the right id with memory_search."),
                Ok(removed) => {
                    let report = format!("Deleted permanently (id={id}): {}", removed[0]);
                    crate::memory::refresh_summary_in_background(crate::memory::Memory::new(&state.paths), removed);
                    report
                }
                Err(e) => format!("Error: {e}"),
            }
        }
        "memory_graph_add" => {
            let ozne = args.get("subject").and_then(|v| v.as_str()).unwrap_or("").trim();
            let iliski = args
                .get("relation")
                .or_else(|| args.get("predicate"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            let nesne = args.get("object").and_then(|v| v.as_str()).unwrap_or("").trim();
            let raw_guven = args.get("confidence").and_then(|v| v.as_f64()).unwrap_or(0.85);
            let guven = if raw_guven.is_finite() { raw_guven.clamp(0.0, 1.0) } else { 0.85 };
            match upsert_memory_edge(&state.paths.memory_db, ozne, iliski, nesne, guven) {
                Ok((id, superseded)) => {
                    if superseded > 0 {
                        format!("Knowledge graph updated (id={id}): '{ozne} --[{iliski}]--> {nesne}' ({superseded} conflicting records superseded).")
                    } else {
                        format!("Added to knowledge graph (id={id}): '{ozne} --[{iliski}]--> {nesne}'.")
                    }
                }
                Err(e) => format!("Error: {e}"),
            }
        }
        "memory_graph_query" => {
            let q = args.get("query").and_then(|v| v.as_str()).unwrap_or("");
            let hist = args.get("include_history").and_then(|v| v.as_bool()).unwrap_or(false);
            let raw_lim = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(10);
            let rows = if raw_lim == 0 {
                Vec::new()
            } else {
                query_memory_edges(&state.paths.memory_db, q, hist, raw_lim.clamp(1, 200) as usize)
            };
            truncate_utf8_chars(&serde_json::to_string_pretty(&rows).unwrap_or_default(), 8000)
        }
        "read_skill" => {
            let ad = args.get("name").and_then(|v| v.as_str()).unwrap_or("").trim();
            if !minus_memory::is_valid_skill_name(ad) {
                return Some(format!("Error: invalid skill name ({ad})"));
            }
            let Some(skill_dir) = safe_resolve_under(&state.paths.skills_dir, ad) else {
                return Some(format!("Error: invalid skill name ({ad})"));
            };
            if let Ok(meta) = fs::symlink_metadata(&skill_dir)
                && meta.file_type().is_symlink()
            {
                return Some(format!("Error: symlink skill directory blocked ({ad})"));
            }
            let dosya = args.get("file").and_then(|v| v.as_str()).unwrap_or("").trim();
            if !dosya.is_empty() {
                let Some(sub_path) = safe_resolve_under(&skill_dir, dosya) else {
                    return Some(format!("Error: invalid sub-file path ({dosya})"));
                };
                match fs::symlink_metadata(&sub_path) {
                    Ok(meta) if meta.file_type().is_symlink() => {
                        return Some(format!("Error: symlink sub-file blocked ({dosya})"));
                    }
                    Ok(meta) if meta.len() as usize > minus_memory::MAX_SKILL_BYTES => {
                        return Some(format!("Error: sub-file exceeds {} KB limit ({dosya})", minus_memory::MAX_SKILL_BYTES / 1024));
                    }
                    Err(e) => return Some(format!("Error: read failed ({}): {e}", sub_path.display())),
                    _ => {}
                }
                return match fs::read_to_string(&sub_path) {
                    Ok(txt) => Some(truncate_utf8_chars(&minus_memory::resolve_skill_dir(&txt, &skill_dir), 16000)),
                    Err(e) => Some(format!("Error: read failed ({}): {e}", sub_path.display())),
                };
            }
            let skill_md = skill_dir.join("SKILL.md");
            match fs::symlink_metadata(&skill_md) {
                Ok(meta) if meta.file_type().is_symlink() => {
                    return Some(format!("Error: symlink SKILL.md blocked ({ad})"));
                }
                Ok(meta) if meta.len() as usize > minus_memory::MAX_SKILL_BYTES => {
                    return Some(format!("Error: skill exceeds {} KB limit ({ad})", minus_memory::MAX_SKILL_BYTES / 1024));
                }
                Err(e) => return Some(format!("Error: skill not readable ({ad}): {e}")),
                _ => {}
            }
            let mut body = match fs::read_to_string(&skill_md) {
                Ok(txt) => truncate_utf8_chars(&minus_memory::resolve_skill_dir(&txt, &skill_dir), 16000),
                Err(e) => return Some(format!("Error: skill not readable ({ad}): {e}")),
            };
            let mut sub_files: Vec<String> = Vec::new();
            for sub in ["references", "scripts"] {
                let d = skill_dir.join(sub);
                if let Ok(d_meta) = fs::symlink_metadata(&d)
                    && d_meta.file_type().is_symlink()
                {
                    continue;
                }
                if let Ok(entries) = fs::read_dir(&d) {
                    for e in entries.flatten() {
                        if let Ok(ft) = e.file_type()
                            && !ft.is_symlink()
                            && ft.is_file()
                        {
                            sub_files.push(format!("{sub}/{}", e.file_name().to_string_lossy()));
                        }
                    }
                }
            }
            if !sub_files.is_empty() {
                sub_files.sort();
                body.push_str(&format!(
                    "\n\n[SUB-FILES: {} — use read_skill(name, file) to inspect]",
                    sub_files.join(", ")
                ));
            }
            body
        }
        "notes_list" => {
            let notes = list_notes(&state.paths.notes_dir);
            truncate_utf8_chars(&serde_json::to_string_pretty(&notes).unwrap_or_default(), 8000)
        }
        "note_read" => read_note_page(&state.paths.notes_dir, args),
        "note_write" => {
            let ad = args.get("name").or_else(|| args.get("file")).and_then(|v| v.as_str()).unwrap_or("");
            // Eksik içerik boş metin sayılmaz; notu sıfırlardı.
            let Some(icerik) = args.get("content").and_then(|v| v.as_str()) else {
                return Some("Error: content is missing, the note was not changed.".to_string());
            };
            let replaces = read_note(&state.paths.notes_dir, ad).is_ok_and(|old| old != icerik);
            match save_note(&state.paths.notes_dir, ad, icerik) {
                Ok(saved) => {
                    let undo = if replaces { format!("\nThe previous text is kept: note_read(name=\"{saved}\", version=1) returns it.") } else { String::new() };
                    format!("Note saved: {}{undo}", state.paths.notes_dir.join(saved).display())
                }
                Err(e) => format!("Error: {e}"),
            }
        }
        "note_search" => {
            let q = args.get("query").and_then(|v| v.as_str()).unwrap_or("");
            let raw_lim = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(10);
            let hits = if raw_lim == 0 {
                Vec::new()
            } else {
                search_notes(&state.paths.notes_dir, q, raw_lim.clamp(1, 50) as usize)
            };
            truncate_utf8_chars(&serde_json::to_string_pretty(&hits).unwrap_or_default(), 8000)
        }
        "session_search" => {
            let q = args.get("query").and_then(|v| v.as_str()).unwrap_or("");
            let raw_lim = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(10);
            let hits = if raw_lim == 0 {
                Vec::new()
            } else {
                search_sessions_history(&state.paths.session_db, q, raw_lim.clamp(1, 50) as usize)
            };
            truncate_utf8_chars(&serde_json::to_string_pretty(&hits).unwrap_or_default(), 8000)
        }
        "list_sessions" => {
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
            truncate_utf8_chars(&serde_json::to_string_pretty(&rows).unwrap_or_default(), 8000)
        }
        "read_session" => {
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
            let msgs = load_session_messages(&state.paths.session_db, &sid, None, HistoryRange::Last(24));
            truncate_utf8_chars(&serde_json::to_string_pretty(&json!({ "session_id": sid, "messages": msgs })).unwrap_or_default(), 10000)
        }
        "manage_todos" => {
            let islem = args
                .get("action")
                .and_then(|v| v.as_str())
                .unwrap_or("list")
                .trim()
                .to_ascii_lowercase();
            let todos_path = session_todos_path(
                state,
                args.get("_session_id").and_then(|v| v.as_str()),
            );
            match islem.as_str() {
                "add" => {
                    let aciklama = args
                        .get("title")
                        .or_else(|| args.get("description"))
                        .or_else(|| args.get("text"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .trim();
                    if aciklama.is_empty() {
                        return Some("Error: title/description is required".to_string());
                    }
                    let deps: Vec<String> = args
                        .get("depends_on")
                        .and_then(|v| v.as_array())
                        .map(|arr| arr.iter().filter_map(|x| x.as_str().map(String::from)).collect())
                        .unwrap_or_default();
                    let add_res = if deps.is_empty() {
                        todos::add_todo(&todos_path, aciklama)
                    } else {
                        todos::add_todo_with_deps(&todos_path, aciklama, &deps)
                    };
                    match add_res {
                        Ok(item) => format!("Görev eklendi: {}", todos::render_for_model(&[item])),
                        Err(e) => format!("Error: {e}"),
                    }
                }
                "batch_create" => {
                    let replace = args.get("replace").and_then(|v| v.as_bool()).unwrap_or(false);
                    let list_val = args.get("tasks").or_else(|| args.get("todos")).or_else(|| args.get("items")).and_then(|v| v.as_array());
                    let mut entries: Vec<(String, String)> = Vec::new();
                    if let Some(arr) = list_val {
                        for it in arr {
                            if let Some(s) = it.as_str() {
                                entries.push((s.to_string(), "bekliyor".to_string()));
                            } else if let Some(obj) = it.as_object() {
                                let desc = obj.get("title").or_else(|| obj.get("description")).or_else(|| obj.get("text")).and_then(|v| v.as_str()).unwrap_or("");
                                let st = obj.get("status").and_then(|v| v.as_str()).unwrap_or("bekliyor");
                                entries.push((desc.to_string(), st.to_string()));
                            }
                        }
                    }
                    if entries.is_empty() {
                        return Some("Hata: tasks listesi boş".to_string());
                    }
                    if todos::just_finished(&todos_path, &entries) {
                        return Some("This plan was finished a moment ago and its results are above. No new plan was created. Write your final answer now; if the user has asked for the work again since, just do it without a plan.".to_string());
                    }
                    match todos::create_todos_batch(&todos_path, &entries, replace) {
                        Ok(items) => todos::render_for_model(&items),
                        Err(e) => format!("Error: {e}"),
                    }
                }
                "update" => {
                    let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("").trim();
                    let durum = args.get("status").and_then(|v| v.as_str()).unwrap_or("").trim();
                    if id.is_empty() || durum.is_empty() {
                        return Some("Hata: id ve status gerekli".to_string());
                    }
                    let err_msg = args.get("error").and_then(|v| v.as_str());
                    match todos::update_todo_status_with_error(&todos_path, id, durum, err_msg) {
                        Ok(true) => {
                            let items = todos::load_todos(&todos_path);
                            let open: Vec<Value> = items
                                .into_iter()
                                .filter(|it| it.get("durum").and_then(|v| v.as_str()) != Some("bitti"))
                                .collect();
                            if open.is_empty() {
                                format!("Step {id} updated. The whole plan is finished. Do not start it again; write your final answer to the user now.")
                            } else {
                                format!("Görev güncellendi: {id}. Kalan adımlar:\n{}", todos::render_for_model(&open))
                            }
                        }
                        Ok(false) => format!("Görev bulunamadı: {id}"),
                        Err(e) => format!("Error: {e}"),
                    }
                }
                "delete" => {
                    let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("").trim();
                    if id.is_empty() {
                        return Some("Hata: id gerekli".to_string());
                    }
                    match todos::delete_todo(&todos_path, id) {
                        Ok(true) => format!("Görev silindi: {id} (kalan: {})", todos::load_todos(&todos_path).len()),
                        Ok(false) => format!("Görev bulunamadı: {id}"),
                        Err(e) => format!("Error: {e}"),
                    }
                }
                "clear" => {
                    let clear_all = args
                        .get("all")
                        .and_then(|v| v.as_bool());
                    let only_done = if clear_all == Some(true) {
                        false
                    } else {
                        args.get("only_done")
                            .or_else(|| args.get("only_completed"))
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false)
                    };
                    match todos::clear_todos(&todos_path, only_done) {
                        Ok(n) => {
                            let rem = todos::load_todos(&todos_path).len();
                            if rem > 0 && only_done {
                                format!("{n} tamamlanan görev temizlendi (kalan bekleyen: {rem}). Tümünü temizlemek için only_done=false kullan.")
                            } else {
                                format!("{n} görev temizlendi (kalan: {rem}).")
                            }
                        }
                        Err(e) => format!("Error: {e}"),
                    }
                }
                "list" => {
                    let items = todos::load_todos(&todos_path);
                    if items.is_empty() { "Plan boş.".to_string() } else { todos::render_for_model(&items) }
                }
                other => format!("Hata: geçersiz action '{other}' (list, add, batch_create, update, delete, clear)."),
            }
        }
        _ => return None,
    };
    Some(out)
}

/// `note_read`: uzun notu satır satır sayfalar, `version` verilirse önceki hâlini okur.
fn read_note_page(notes_dir: &Path, args: &Value) -> String {
    const PAGE_CHARS: usize = 32_000;
    let name = args.get("name").or_else(|| args.get("file")).and_then(|v| v.as_str()).unwrap_or("");
    let number = |key: &str| args.get(key).and_then(|v| v.as_u64().or_else(|| v.as_str()?.trim().parse().ok()));
    let back = number("version").unwrap_or(0) as usize;
    let text = if back > 0 { minus_memory::read_note_version(notes_dir, name, back) } else { read_note(notes_dir, name) };
    let text = match text {
        Ok(text) => text,
        Err(e) => {
            let mut out = format!("Error: {e}");
            if back == 0 && !minus_memory::note_versions(notes_dir, name).unwrap_or_default().is_empty() {
                out.push_str("\nA deleted copy is kept: call note_read with version=1.");
            }
            let close = minus_memory::similar_notes(notes_dir, name, 5);
            if !close.is_empty() {
                out.push_str(&format!("\nSimilar notes: {}", close.join(", ")));
            }
            return out;
        }
    };
    let total = text.lines().count();
    let start = number("start_line").unwrap_or(1).max(1) as usize;
    if start == 1 && text.chars().count() <= PAGE_CHARS {
        return text;
    }
    if start > total {
        return format!("Error: the note has {total} lines.");
    }
    let (mut page, mut last, mut room) = (String::new(), start - 1, PAGE_CHARS);
    for line in text.lines().skip(start - 1) {
        let length = line.chars().count() + 1;
        if length > room && last >= start {
            break;
        }
        page.extend(line.chars().take(room));
        page.push('\n');
        room = room.saturating_sub(length);
        last += 1;
    }
    // Başlık biçimi, çıktıyı bağlama sığdıran `fit_tool_output` ile ortaktır.
    let more = if last < total { format!("\n[DEVAMI VAR: kalan için start_line={} ver.]", last + 1) } else { String::new() };
    format!("[Satır {start}..{last} / Toplam {total}]\n{}{more}", page.trim_end_matches('\n'))
}

#[cfg(test)]
mod note_tests {
    use super::super::tests::make_test_state;
    use super::*;

    #[test]
    fn long_notes_can_be_read_to_the_end_and_back_in_time() {
        let (state, dir) = make_test_state("note_pages");
        let run = |tool: &str, args: Value| try_exec_memory_tool(&state, tool, &args).unwrap();
        let body: String = (1..=3000).map(|i| format!("satır {i} ölçüm değeri\n")).collect();
        run("note_write", json!({"name": "uzun", "content": body}));
        let (mut next, mut read) = (1, String::new());
        for _ in 0..50 {
            let page = minus_agent::tool_output::fit_tool_output("note_read", "c1", &run("note_read", json!({"name": "uzun", "start_line": next})), 10_000).0;
            let (head, rest) = page.split_once('\n').unwrap();
            assert!(head.starts_with(&format!("[Satır {next}..")), "{head}");
            read.push_str(rest.split("\n[DEVAMI VAR").next().unwrap());
            read.push('\n');
            match page.rsplit_once("start_line=") {
                Some((_, n)) => next = n.split(|c: char| !c.is_ascii_digit()).next().unwrap().parse().unwrap(),
                None => break,
            }
        }
        assert!(read == body, "sayfalar birleşince not eksiksiz olmalı");

        let said = run("note_write", json!({"name": "uzun", "content": "kısa"}));
        assert!(said.contains("version=1"), "{said}");
        assert!(run("note_read", json!({"name": "uzun", "version": 1})).contains("satır 1 "));
        assert!(run("note_write", json!({"name": "uzun"})).starts_with("Error"), "içeriksiz çağrı notu silmemeli");
        assert_eq!(run("note_read", json!({"name": "uzun"})), "kısa");
        let missing = run("note_read", json!({"name": "uzn"}));
        assert!(missing.starts_with("Error") && missing.contains("uzun.md"), "{missing}");
        let _ = fs::remove_dir_all(dir);
    }
}

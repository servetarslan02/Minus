use super::*;

pub(super) fn try_exec_memory_tool(state: &AppState, name: &str, args: &Value) -> Option<String> {
    let name = minus_tools::canonical_tool_name(name);
    let out = match name {
        "memory_search" | "memory_context" => {
            let q = args.get("query").or_else(|| args.get("sorgu")).and_then(|v| v.as_str()).unwrap_or("");
            let cat = args.get("category").or_else(|| args.get("kategori")).and_then(|v| v.as_str()).unwrap_or("");
            let ws = args.get("workspace").and_then(|v| v.as_str()).unwrap_or("");
            let rows = list_memories_scoped(&state.paths.memory_db, q, cat, ws, 20);
            truncate_utf8_chars(&serde_json::to_string_pretty(&rows).unwrap_or_default(), 8000)
        }
        "memory_status" => {
            let (active_cnt, edge_cnt) = if state.paths.memory_db.exists() {
                if let Ok(conn) = open_sqlite_ro(&state.paths.memory_db) {
                    let mc: i64 = conn
                        .query_row("SELECT COUNT(*) FROM memory_items WHERE status = 'active'", [], |r| r.get(0))
                        .unwrap_or_else(|_| list_memories(&state.paths.memory_db, "", "", 500).len() as i64);
                    let ec: i64 = conn
                        .query_row("SELECT COUNT(*) FROM memory_edges WHERE status = 'active'", [], |r| r.get(0))
                        .unwrap_or(0);
                    (mc, ec)
                } else {
                    (0, 0)
                }
            } else {
                (0, 0)
            };
            format!("Aktif hafıza kaydı: {active_cnt}, bilgi grafı kenarı: {edge_cnt} (DB: {})", state.paths.memory_db.display())
        }
        "memory_consolidate" => {
            let pruned = prune_old_memories(&state.paths.memory_db, 90, 0.35);
            format!("Hafıza konsolide edildi: {pruned} eski/düşük önem kayıt budandı.")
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
                Err(e) => format!("Hafıza yedekleme hatası: {e}"),
            }
        }
        "memory_add" => {
            let icerik = args.get("content").or_else(|| args.get("icerik")).and_then(|v| v.as_str()).unwrap_or("").trim();
            let cat = args.get("category").or_else(|| args.get("kategori")).and_then(|v| v.as_str()).unwrap_or("genel");
            let kw = args.get("keywords").or_else(|| args.get("anahtar_kelimeler")).and_then(|v| v.as_str()).unwrap_or("");
            let ws = args.get("workspace").and_then(|v| v.as_str()).unwrap_or("");
            let raw_imp = args.get("importance").or_else(|| args.get("onem")).and_then(|v| v.as_f64()).unwrap_or(0.7);
            let imp = if raw_imp.is_finite() { raw_imp.clamp(0.0, 1.0) } else { 0.7 };
            if icerik.is_empty() {
                return Some("Error: content is empty".to_string());
            }
            match add_memory_scoped(&state.paths.memory_db, icerik, cat, kw, imp, ws) {
                Ok(id) => {
                    crate::v4::extras::spawn_memory_embedding_for_id(
                        state.http.clone(),
                        state.paths.data_dir.clone(),
                        state.paths.memory_db.clone(),
                        id,
                        icerik.to_string(),
                    );
                    format!("Memory saved (id={id}, category={cat}).")
                }
                Err(e) => format!("Memory error: {e}"),
            }
        }
        "memory_add_temp" => {
            let icerik = args.get("content").or_else(|| args.get("icerik")).and_then(|v| v.as_str()).unwrap_or("").trim();
            let cat = args.get("category").or_else(|| args.get("kategori")).and_then(|v| v.as_str()).unwrap_or("temp");
            let kw = args.get("keywords").or_else(|| args.get("anahtar_kelimeler")).and_then(|v| v.as_str()).unwrap_or("temp");
            let ws = args.get("workspace").and_then(|v| v.as_str()).unwrap_or("");
            let raw_imp = args.get("importance").or_else(|| args.get("onem")).and_then(|v| v.as_f64()).unwrap_or(0.25);
            let imp = if raw_imp.is_finite() { raw_imp.clamp(0.0, 0.34) } else { 0.25 };
            if icerik.is_empty() {
                return Some("Error: content is empty".to_string());
            }
            match add_memory_scoped(&state.paths.memory_db, icerik, cat, kw, imp, ws) {
                Ok(id) => format!("Temporary memory saved (id={id}, category={cat})."),
                Err(e) => format!("Memory error: {e}"),
            }
        }
        "memory_update" => {
            let Some(old_id) = args.get("id").and_then(|v| v.as_i64()) else {
                return Some("Error: id is required".to_string());
            };
            let icerik = args.get("content").or_else(|| args.get("icerik")).and_then(|v| v.as_str()).unwrap_or("").trim();
            if icerik.is_empty() {
                return Some("Error: content is empty".to_string());
            }
            let cat = args.get("category").or_else(|| args.get("kategori")).and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty());
            let imp = args.get("importance").or_else(|| args.get("onem")).and_then(|v| v.as_f64());
            match supersede_memory(&state.paths.memory_db, old_id, icerik, cat, imp) {
                Ok(new_id) => {
                    crate::v4::extras::spawn_memory_embedding_for_id(
                        state.http.clone(),
                        state.paths.data_dir.clone(),
                        state.paths.memory_db.clone(),
                        new_id,
                        icerik.to_string(),
                    );
                    format!("Memory updated non-destructively: old id={old_id} (superseded) -> new id={new_id}.")
                }
                Err(e) => format!("Memory update error: {e}"),
            }
        }
        "memory_graph_add" => {
            let ozne = args.get("subject").or_else(|| args.get("ozne")).and_then(|v| v.as_str()).unwrap_or("").trim();
            let iliski = args
                .get("relation")
                .or_else(|| args.get("predicate"))
                .or_else(|| args.get("iliski"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            let nesne = args.get("object").or_else(|| args.get("nesne")).and_then(|v| v.as_str()).unwrap_or("").trim();
            let guven = args.get("confidence").or_else(|| args.get("guven")).and_then(|v| v.as_f64()).unwrap_or(0.85);
            match upsert_memory_edge(&state.paths.memory_db, ozne, iliski, nesne, guven) {
                Ok((id, superseded)) => {
                    invalidate_memory_tool_caches(state);
                    if superseded > 0 {
                        format!("Knowledge graph updated (id={id}): '{ozne} --[{iliski}]--> {nesne}' ({superseded} conflicting records superseded).")
                    } else {
                        format!("Added to knowledge graph (id={id}): '{ozne} --[{iliski}]--> {nesne}'.")
                    }
                }
                Err(e) => format!("Knowledge graph error: {e}"),
            }
        }
        "memory_graph_query" => {
            let q = args.get("query").or_else(|| args.get("sorgu")).and_then(|v| v.as_str()).unwrap_or("");
            let hist = args.get("include_history").or_else(|| args.get("gecmis_dahil")).and_then(|v| v.as_bool()).unwrap_or(false);
            let raw_lim = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(10);
            let rows = if raw_lim == 0 {
                Vec::new()
            } else {
                query_memory_edges(&state.paths.memory_db, q, hist, raw_lim.clamp(1, 200) as usize)
            };
            truncate_utf8_chars(&serde_json::to_string_pretty(&rows).unwrap_or_default(), 8000)
        }
        "read_skill" => {
            let ad = args.get("name").or_else(|| args.get("ad")).and_then(|v| v.as_str()).unwrap_or("").trim();
            if !minus_memory::is_valid_skill_name(ad) {
                return Some(format!("Error: invalid skill name ({ad})"));
            }
            let Some(skill_dir) = safe_resolve_under(&state.paths.skills_dir, ad) else {
                return Some(format!("Error: invalid skill name ({ad})"));
            };
            let dosya = args.get("file").or_else(|| args.get("dosya")).and_then(|v| v.as_str()).unwrap_or("").trim();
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
                    Err(e) => return Some(format!("Read error ({}): {e}", sub_path.display())),
                    _ => {}
                }
                return match fs::read_to_string(&sub_path) {
                    Ok(txt) => Some(truncate_utf8_chars(&txt, 16000)),
                    Err(e) => Some(format!("Read error ({}): {e}", sub_path.display())),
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
                Err(e) => return Some(format!("Skill read error ({ad}): {e}")),
                _ => {}
            }
            let mut body = match fs::read_to_string(&skill_md) {
                Ok(txt) => truncate_utf8_chars(&txt, 16000),
                Err(e) => return Some(format!("Skill read error ({ad}): {e}")),
            };
            let mut sub_files: Vec<String> = Vec::new();
            for sub in ["references", "scripts"] {
                let d = skill_dir.join(sub);
                if let Ok(entries) = fs::read_dir(&d) {
                    for e in entries.flatten() {
                        if e.path().is_file() {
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
        "note_read" => {
            let ad = args.get("name").or_else(|| args.get("file")).or_else(|| args.get("ad")).or_else(|| args.get("dosya")).and_then(|v| v.as_str()).unwrap_or("");
            match read_note(&state.paths.notes_dir, ad) {
                Ok(txt) => truncate_utf8_chars(&txt, 12000),
                Err(e) => format!("Note read error: {e}"),
            }
        }
        "note_write" => {
            let ad = args.get("name").or_else(|| args.get("file")).or_else(|| args.get("ad")).or_else(|| args.get("dosya")).and_then(|v| v.as_str()).unwrap_or("");
            let icerik = args.get("content").or_else(|| args.get("icerik")).and_then(|v| v.as_str()).unwrap_or("");
            match save_note(&state.paths.notes_dir, ad, icerik) {
                Ok(saved) => {
                    let cache_db = tool_cache_db_path(state);
                    let _ = tool_cache::invalidate_ns(&cache_db, "api_notes");
                    format!("Note saved: {saved}")
                }
                Err(e) => format!("Note write error: {e}"),
            }
        }
        "note_search" => {
            let q = args.get("query").or_else(|| args.get("sorgu")).and_then(|v| v.as_str()).unwrap_or("");
            let raw_lim = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(10);
            let hits = if raw_lim == 0 {
                Vec::new()
            } else {
                search_notes(&state.paths.notes_dir, q, raw_lim.clamp(1, 50) as usize)
            };
            truncate_utf8_chars(&serde_json::to_string_pretty(&hits).unwrap_or_default(), 8000)
        }
        "session_search" => {
            let q = args.get("query").or_else(|| args.get("sorgu")).and_then(|v| v.as_str()).unwrap_or("");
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
            let msgs = load_recent_session_messages(&state.paths.session_db, &sid, 24);
            truncate_utf8_chars(&serde_json::to_string_pretty(&json!({ "session_id": sid, "messages": msgs })).unwrap_or_default(), 10000)
        }
        "manage_todos" => {
            let islem = args
                .get("action")
                .or_else(|| args.get("islem"))
                .and_then(|v| v.as_str())
                .unwrap_or("list")
                .trim()
                .to_ascii_lowercase();
            let todos_path = session_todos_path(
                state,
                args.get("_session_id")
                    .or_else(|| args.get("session_id"))
                    .and_then(|v| v.as_str()),
            );
            match islem.as_str() {
                "ekle" | "olustur" | "add" => {
                    let aciklama = args
                        .get("title")
                        .or_else(|| args.get("description"))
                        .or_else(|| args.get("text"))
                        .or_else(|| args.get("aciklama"))
                        .or_else(|| args.get("baslik"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .trim();
                    if aciklama.is_empty() {
                        return Some("Error: title/description is required".to_string());
                    }
                    match todos::add_todo(&todos_path, aciklama) {
                        Ok(item) => format!("Görev eklendi: {item}"),
                        Err(e) => format!("Todo hatası: {e}"),
                    }
                }
                "batch_create" | "toplu_olustur" | "create" | "set" => {
                    let replace = args.get("replace").or_else(|| args.get("degistir")).and_then(|v| v.as_bool()).unwrap_or(false);
                    let list_val = args.get("tasks").or_else(|| args.get("todos")).or_else(|| args.get("items")).or_else(|| args.get("gorevler")).and_then(|v| v.as_array());
                    let mut entries: Vec<(String, String)> = Vec::new();
                    if let Some(arr) = list_val {
                        for it in arr {
                            if let Some(s) = it.as_str() {
                                entries.push((s.to_string(), "bekliyor".to_string()));
                            } else if let Some(obj) = it.as_object() {
                                let desc = obj.get("title").or_else(|| obj.get("description")).or_else(|| obj.get("text")).or_else(|| obj.get("aciklama")).or_else(|| obj.get("baslik")).and_then(|v| v.as_str()).unwrap_or("");
                                let st = obj.get("status").or_else(|| obj.get("durum")).and_then(|v| v.as_str()).unwrap_or("bekliyor");
                                entries.push((desc.to_string(), st.to_string()));
                            }
                        }
                    }
                    if entries.is_empty() {
                        return Some("Hata: gorevler listesi boş".to_string());
                    }
                    match todos::create_todos_batch(&todos_path, &entries, replace) {
                        Ok(items) => truncate_utf8_chars(&serde_json::to_string_pretty(&items).unwrap_or_default(), 8000),
                        Err(e) => format!("Todo hatası: {e}"),
                    }
                }
                "guncelle" | "update" => {
                    let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("").trim();
                    let durum = args.get("durum").or_else(|| args.get("status")).and_then(|v| v.as_str()).unwrap_or("").trim();
                    if id.is_empty() || durum.is_empty() {
                        return Some("Hata: id ve durum gerekli".to_string());
                    }
                    match todos::update_todo_status(&todos_path, id, durum) {
                        Ok(true) => {
                            let items = todos::load_todos(&todos_path);
                            let open: Vec<String> = items
                                .iter()
                                .filter(|it| it.get("durum").and_then(|v| v.as_str()).unwrap_or("") != "bitti")
                                .map(|it| format!(
                                    "[{}] ({}) {}",
                                    it.get("id").and_then(|v| v.as_str()).unwrap_or("?"),
                                    it.get("durum").and_then(|v| v.as_str()).unwrap_or("bekliyor"),
                                    it.get("aciklama").and_then(|v| v.as_str()).unwrap_or("")
                                ))
                                .collect();
                            if open.is_empty() {
                                format!("Görev güncellendi: {id} -> {} (Tüm plan tamamlandı; gerekirse action='clear' ile temizle.)", todos::normalize_status(durum))
                            } else {
                                format!("Görev güncellendi: {id} -> {}\nKalan adımlar:\n{}", todos::normalize_status(durum), open.join("\n"))
                            }
                        }
                        Ok(false) => format!("Görev bulunamadı: {id}"),
                        Err(e) => format!("Todo hatası: {e}"),
                    }
                }
                "sil" | "delete" => {
                    let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("").trim();
                    if id.is_empty() {
                        return Some("Hata: id gerekli".to_string());
                    }
                    match todos::delete_todo(&todos_path, id) {
                        Ok(true) => format!("Görev silindi: {id} (kalan: {})", todos::load_todos(&todos_path).len()),
                        Ok(false) => format!("Görev bulunamadı: {id}"),
                        Err(e) => format!("Todo hatası: {e}"),
                    }
                }
                "clear" | "temizle" => {
                    let clear_all = args
                        .get("all")
                        .or_else(|| args.get("hepsi"))
                        .and_then(|v| v.as_bool());
                    let only_done = if clear_all == Some(true) {
                        false
                    } else {
                        args.get("only_done")
                            .or_else(|| args.get("only_completed"))
                            .or_else(|| args.get("sadece_bitenler"))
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
                        Err(e) => format!("Todo hatası: {e}"),
                    }
                }
                _ => {
                    let items = todos::load_todos(&todos_path);
                    truncate_utf8_chars(&serde_json::to_string_pretty(&items).unwrap_or_default(), 8000)
                }
            }
        }
        "create_todos" => {
            let todos_path = session_todos_path(
                state,
                args.get("_session_id")
                    .or_else(|| args.get("session_id"))
                    .and_then(|v| v.as_str()),
            );
            let mut entries: Vec<(String, String)> = Vec::new();
            if let Some(arr) = args.get("todos").or_else(|| args.get("gorevler")).and_then(|v| v.as_array()) {
                for it in arr {
                    if let Some(s) = it.as_str() {
                        entries.push((s.to_string(), "bekliyor".to_string()));
                    } else if let Some(obj) = it.as_object() {
                        let desc = obj.get("description").or_else(|| obj.get("aciklama")).or_else(|| obj.get("text")).and_then(|v| v.as_str()).unwrap_or("");
                        let st = obj.get("status").or_else(|| obj.get("durum")).and_then(|v| v.as_str()).unwrap_or("bekliyor");
                        entries.push((desc.to_string(), st.to_string()));
                    }
                }
            }
            if entries.is_empty() {
                return Some("Hata: todos listesi boş".to_string());
            }
            match todos::create_todos_batch(&todos_path, &entries, true) {
                Ok(items) => truncate_utf8_chars(&serde_json::to_string_pretty(&items).unwrap_or_default(), 8000),
                Err(e) => format!("Todo hatası: {e}"),
            }
        }
        "update_todos" => {
            let todos_path = session_todos_path(
                state,
                args.get("_session_id")
                    .or_else(|| args.get("session_id"))
                    .and_then(|v| v.as_str()),
            );
            let mut updated = 0usize;
            if let Some(arr) = args.get("todos").or_else(|| args.get("updates")).and_then(|v| v.as_array()) {
                for it in arr {
                    let id = it.get("id").and_then(|v| v.as_str()).unwrap_or("").trim();
                    let st = it.get("status").or_else(|| it.get("durum")).and_then(|v| v.as_str()).unwrap_or("").trim();
                    if !id.is_empty() && !st.is_empty()
                        && todos::update_todo_status(&todos_path, id, st).unwrap_or(false) {
                            updated += 1;
                        }
                }
            } else if let (Some(id), Some(st)) = (
                args.get("id").and_then(|v| v.as_str()),
                args.get("status").or_else(|| args.get("durum")).and_then(|v| v.as_str()),
            )
                && todos::update_todo_status(&todos_path, id, st).unwrap_or(false) {
                    updated += 1;
                }
            let items = todos::load_todos(&todos_path);
            format!("{updated} görev güncellendi.\n{}", truncate_utf8_chars(&serde_json::to_string_pretty(&items).unwrap_or_default(), 6000))
        }
        "list_todos" | "todo_listele" => {
            let todos_path = session_todos_path(
                state,
                args.get("_session_id")
                    .or_else(|| args.get("session_id"))
                    .and_then(|v| v.as_str()),
            );
            let items = todos::load_todos(&todos_path);
            truncate_utf8_chars(&serde_json::to_string_pretty(&items).unwrap_or_default(), 8000)
        }
        "todo_ekle" => {
            let todos_path = session_todos_path(
                state,
                args.get("_session_id")
                    .or_else(|| args.get("session_id"))
                    .and_then(|v| v.as_str()),
            );
            let aciklama = args.get("aciklama").or_else(|| args.get("text")).and_then(|v| v.as_str()).unwrap_or("").trim();
            if aciklama.is_empty() {
                return Some("Hata: aciklama boş".to_string());
            }
            match todos::add_todo(&todos_path, aciklama) {
                Ok(item) => format!("Görev eklendi: {}", item),
                Err(e) => format!("Todo hatası: {e}"),
            }
        }
        "todo_guncelle" => {
            let todos_path = session_todos_path(
                state,
                args.get("_session_id")
                    .or_else(|| args.get("session_id"))
                    .and_then(|v| v.as_str()),
            );
            let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("").trim();
            let durum = args.get("durum").or_else(|| args.get("status")).and_then(|v| v.as_str()).unwrap_or("").trim();
            if id.is_empty() || durum.is_empty() {
                return Some("Hata: id ve durum gerekli".to_string());
            }
            match todos::update_todo_status(&todos_path, id, durum) {
                Ok(true) => format!("Görev güncellendi: {id} -> {}", todos::normalize_status(durum)),
                Ok(false) => format!("Görev bulunamadı: {id}"),
                Err(e) => format!("Todo hatası: {e}"),
            }
        }
        "todo_sil" => {
            let todos_path = session_todos_path(
                state,
                args.get("_session_id")
                    .or_else(|| args.get("session_id"))
                    .and_then(|v| v.as_str()),
            );
            let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("").trim();
            if id.is_empty() {
                return Some("Hata: id gerekli".to_string());
            }
            match todos::delete_todo(&todos_path, id) {
                Ok(true) => format!("Görev silindi: {id}"),
                Ok(false) => format!("Görev bulunamadı: {id}"),
                Err(e) => format!("Todo hatası: {e}"),
            }
        }
        "todo_temizle" => {
            let todos_path = session_todos_path(
                state,
                args.get("_session_id")
                    .or_else(|| args.get("session_id"))
                    .and_then(|v| v.as_str()),
            );
            let only_done = args.get("sadece_bitenler").and_then(|v| v.as_bool()).unwrap_or(true);
            match todos::clear_todos(&todos_path, only_done) {
                Ok(n) => format!("{n} görev temizlendi."),
                Err(e) => format!("Todo hatası: {e}"),
            }
        }
        _ => return None,
    };
    Some(out)
}

use super::*;
pub(super) async fn api_tools_schema(
    State(state): State<Arc<AppState>>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let arac = q.get("arac").map(|s| s.as_str()).unwrap_or("").trim();
    if arac.is_empty() {
        return (StatusCode::BAD_REQUEST, Json(json!({ "ok": false, "error": "arac gerekli (ns.ad)" }))).into_response();
    }
    match bridge::get_tool_schema(&state.paths.arac_index_db, arac) {
        Some(schema) => Json(json!({ "ok": true, "tool": schema })).into_response(),
        None => (StatusCode::NOT_FOUND, Json(json!({ "ok": false, "error": "Araç bulunamadı" }))).into_response(),
    }
}

pub(super) async fn api_web_search(Json(body): Json<Value>) -> Response {
    let query = body.get("query").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    let max_results = body
        .get("max_results")
        .and_then(|v| v.as_u64())
        .unwrap_or(5)
        .min(20) as usize;
    let query_bg = query.clone();
    let search_res = tokio::task::spawn_blocking(move || web_search::search_ddg(&query_bg, max_results))
        .await
        .unwrap_or_else(|e| Err(format!("Web arama görev hatası: {e}")));
    match search_res {
        Ok(mut results) => {
            for r in &mut results {
                if let Some(s) = r.get("snippet").and_then(|v| v.as_str()) {
                    let clean = minus_browser::redact_sensitive_text(s);
                    r["snippet"] = json!(clean);
                }
            }
            Json(json!({ "ok": true, "query": query, "count": results.len(), "results": results })).into_response()
        }
        Err(e) => (StatusCode::BAD_GATEWAY, Json(json!({ "ok": false, "error": e }))).into_response(),
    }
}

pub(super) async fn api_unity_tools(State(state): State<Arc<AppState>>) -> Json<Value> {
    let tools = unity_bridge::list_unity_tools_live_or_cached(
        &state.http,
        &state.paths.root,
        &state.paths.data_dir,
    )
    .await;
    Json(json!({ "ok": true, "tools": tools }))
}

pub(super) async fn api_unity_check_script(Json(body): Json<Value>) -> Json<Value> {
    let code = body.get("code").and_then(|v| v.as_str()).unwrap_or("");
    let warning = hooks::check_unity_csharp(code);
    Json(json!({ "ok": warning.is_none(), "warning": warning }))
}

pub(super) async fn api_unity_call(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Response {
    let tool = body.get("tool").and_then(|v| v.as_str()).unwrap_or("").trim();
    if tool.is_empty() {
        return (StatusCode::BAD_REQUEST, Json(json!({ "ok": false, "error": "tool gerekli" }))).into_response();
    }
    let args = body.get("args").cloned().unwrap_or(json!({}));
    match unity_bridge::call_unity_mcp(&state.http, tool, &args).await {
        Ok(res) => Json(json!({ "ok": true, "tool": tool, "result": res })).into_response(),
        Err(e) if e.starts_with("KOD DENETIMI:") => {
            (StatusCode::BAD_REQUEST, Json(json!({ "ok": false, "error": e }))).into_response()
        }
        Err(e) => (StatusCode::BAD_GATEWAY, Json(json!({ "ok": false, "error": e }))).into_response(),
    }
}

pub(super) fn tool_cache_db_path(state: &AppState) -> PathBuf {
    let p1 = state.paths.data_dir.join("veri").join("tool-onbellek.db");
    if p1.exists() {
        p1
    } else {
        state.paths.root.join("veri").join("tool-onbellek.db")
    }
}

pub(super) fn find_node_exe() -> String {
    let candidates = [
        r"C:\Program Files\nodejs\node.exe",
        r"C:\Program Files (x86)\nodejs\node.exe",
    ];
    for c in candidates {
        if Path::new(c).exists() {
            return c.to_string();
        }
    }
    "node".to_string()
}

pub(super) fn lookup_tool_ns(arac_index_db: &Path, tool_name: &str) -> Option<String> {
    if !arac_index_db.exists() {
        return None;
    }
    let conn = open_sqlite_ro(arac_index_db).ok()?;
    conn.query_row(
        "SELECT ns FROM araclar WHERE ad = ?1 LIMIT 1",
        params![tool_name],
        |r| r.get::<_, String>(0),
    )
    .ok()
}

pub(super) fn resolve_local_npm_mcp(state: &AppState, ns: &str) -> Option<(String, Vec<String>)> {
    let npm_modules = state.paths.root.join("araclar").join("npm").join("node_modules");
    let node = find_node_exe();
    match ns {
        "ui" | "arayuz" | "shadcn" => {
            let script = npm_modules.join("shadcn").join("dist").join("index.js");
            if script.exists() {
                return Some((node, vec![script.to_string_lossy().to_string(), "mcp".into()]));
            }
            return Some(("cmd.exe".into(), vec!["/c".into(), "npx".into(), "-y".into(), "shadcn@latest".into(), "mcp".into()]));
        }
        "playwright" | "browser" | "tarayici" => {
            let script = npm_modules.join("@playwright").join("mcp").join("cli.js");
            if script.exists() {
                let out_dir = state.paths.data_dir.join("veri").join("tarayici");
                let cfg = state.paths.data_dir.join("tarayici-ayar.json");
                let mut args = vec![
                    script.to_string_lossy().to_string(),
                    "--headless".into(),
                    "--isolated".into(),
                    "--snapshot-mode".into(),
                    "none".into(),
                    "--output-dir".into(),
                    out_dir.to_string_lossy().to_string(),
                ];
                if cfg.exists() {
                    args.push("--config".into());
                    args.push(cfg.to_string_lossy().to_string());
                }
                return Some((node, args));
            }
            return Some(("cmd.exe".into(), vec!["/c".into(), "npx".into(), "-y".into(), "@playwright/mcp@latest".into(), "--headless".into()]));
        }
        "hata" | "chrome-devtools" => {
            let script = npm_modules
                .join("chrome-devtools-mcp")
                .join("out")
                .join("Default")
                .join("gen")
                .join("src")
                .join("bin")
                .join("chrome-devtools-mcp.js");
            if script.exists() {
                return Some((
                    node,
                    vec![
                        script.to_string_lossy().to_string(),
                        "--headless".into(),
                        "--isolated".into(),
                        "--no-usage-statistics".into(),
                        "--no-performance-crux".into(),
                        "--chrome-arg=--disable-gpu".into(),
                    ],
                ));
            }
            return Some((
                "cmd.exe".into(),
                vec![
                    "/c".into(),
                    "npx".into(),
                    "-y".into(),
                    "chrome-devtools-mcp@latest".into(),
                    "--headless".into(),
                    "--isolated".into(),
                ],
            ));
        }
        "docs" | "dokuman" | "context7" => {
            let script = npm_modules
                .join("@upstash")
                .join("context7-mcp")
                .join("dist")
                .join("index.js");
            if script.exists() {
                return Some((node, vec![script.to_string_lossy().to_string()]));
            }
            return Some(("cmd.exe".into(), vec!["/c".into(), "npx".into(), "-y".into(), "@upstash/context7-mcp@latest".into()]));
        }
        "magicui" => {
            return Some(("cmd.exe".into(), vec!["/c".into(), "npx".into(), "-y".into(), "@magicuidesign/mcp@latest".into()]));
        }
        "sculta" => {
            let cmd_bin = npm_modules.join(".bin").join("sculta-mcp.cmd");
            if cmd_bin.exists() {
                return Some(("cmd.exe".into(), vec!["/c".into(), cmd_bin.to_string_lossy().to_string()]));
            }
        }
        _ => {}
    }
    None
}

pub(super) async fn dispatch_universal_tool(
    state: &AppState,
    ns: &str,
    tool_name: &str,
    args: &Value,
) -> Result<Value, String> {
    dispatch_universal_tool_with_approval(state, ns, tool_name, args, false, false).await
}

pub(super) async fn dispatch_universal_tool_with_approval(
    state: &AppState,
    ns: &str,
    tool_name: &str,
    args: &Value,
    user_approved: bool,
    declared_read_only: bool,
) -> Result<Value, String> {
    let ns = minus_tools::canonical_namespace(ns);
    let tool_name = minus_tools::canonical_tool_name(tool_name);
    let is_builtin = matches!(
        tool_name,
        "find_tool" | "list_tools" | "load_tool" | "search_skills" | "read_skill" | "web_search"
    );
    if is_builtin || ns == "core" {
        if tool_name == "manage_todos" {
            let todos_path = state.paths.data_dir.join("veri").join("todos.json");
            let action = args.get("action").or_else(|| args.get("islem")).and_then(|v| v.as_str()).unwrap_or("list").trim().to_ascii_lowercase();
            return match action.as_str() {
                "add" | "olustur" | "ekle" => {
                    let desc = args.get("title").or_else(|| args.get("description")).or_else(|| args.get("text")).or_else(|| args.get("aciklama")).or_else(|| args.get("baslik")).and_then(|v| v.as_str()).unwrap_or("").trim();
                    if desc.is_empty() {
                        return Err("manage_todos requires 'description'".into());
                    }
                    todos::add_todo(&todos_path, desc)
                }
                "batch_create" | "toplu_olustur" | "create" | "set" => {
                    let replace = args.get("replace").or_else(|| args.get("degistir")).and_then(|v| v.as_bool()).unwrap_or(false);
                    let mut entries: Vec<(String, String)> = Vec::new();
                    if let Some(arr) = args.get("tasks").or_else(|| args.get("todos")).or_else(|| args.get("items")).or_else(|| args.get("gorevler")).and_then(|v| v.as_array()) {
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
                        return Err("manage_todos batch_create requires non-empty 'tasks'".into());
                    }
                    let items = todos::create_todos_batch(&todos_path, &entries, replace)?;
                    Ok(json!({ "ok": true, "todos": items }))
                }
                "update" | "guncelle" => {
                    let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("").trim();
                    let status = args.get("status").or_else(|| args.get("durum")).and_then(|v| v.as_str()).unwrap_or("").trim();
                    if id.is_empty() || status.is_empty() {
                        return Err("manage_todos update requires 'id' and 'status'".into());
                    }
                    if !todos::update_todo_status(&todos_path, id, status)? {
                        return Err(format!("Görev bulunamadı: {id}"));
                    }
                    Ok(json!({ "ok": true, "id": id, "status": todos::normalize_status(status), "todos": todos::load_todos(&todos_path) }))
                }
                "delete" | "sil" => {
                    let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("").trim();
                    if id.is_empty() {
                        return Err("manage_todos delete requires 'id'".into());
                    }
                    if !todos::delete_todo(&todos_path, id)? {
                        return Err(format!("Görev bulunamadı: {id}"));
                    }
                    Ok(json!({ "ok": true, "deleted": id, "todos": todos::load_todos(&todos_path) }))
                }
                "clear" | "temizle" => {
                    let clear_all = args.get("all").or_else(|| args.get("hepsi")).and_then(|v| v.as_bool());
                    let only_done = if clear_all == Some(true) {
                        false
                    } else {
                        args.get("only_done").or_else(|| args.get("only_completed")).or_else(|| args.get("sadece_bitenler")).and_then(|v| v.as_bool()).unwrap_or(false)
                    };
                    let cleared = todos::clear_todos(&todos_path, only_done)?;
                    Ok(json!({ "ok": true, "cleared": cleared, "todos": todos::load_todos(&todos_path) }))
                }
                "list" | "listele" | "" => Ok(json!({ "todos": todos::load_todos(&todos_path) })),
                other => Err(format!("Unsupported manage_todos action: {other}")),
            };
        }
        if tool_name == "analyze_project" {
            let target = args
                .get("path")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
                .map(std::path::PathBuf::from)
                .unwrap_or_else(|| state.paths.root.clone());
            return Ok(minus_tools::project_intel::analyze_project(&target));
        }
        if tool_name == "ast_search" {
            let pat = args.get("pattern").and_then(|v| v.as_str()).unwrap_or("");
            let lang = args.get("lang").and_then(|v| v.as_str()).unwrap_or("");
            let target = args
                .get("path")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
                .map(std::path::PathBuf::from);
            let lim = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(25) as usize;
            return minus_tools::project_intel::run_ast_grep(
                &state.paths.root,
                pat,
                lang,
                target.as_deref(),
                lim,
            );
        }
        if tool_name == "create_skill" {
            let out = super::execute_agent_tool(state, "create_skill", args);
            if out.is_error {
                return Err(out.combined);
            }
            return Ok(serde_json::from_str::<Value>(&out.combined).unwrap_or_else(|_| json!({ "text": out.combined })));
        }
        if is_builtin {
            return dispatch_builtin_tool(
                &state.paths.root,
                &state.paths.arac_index_db,
                &state.paths.skills_dir,
                tool_name,
                args,
            );
        }
    }

    // Local Rust memory tools
    let canon_mem = minus_tools::canonical_tool_name(tool_name);
    if ns == "memory" || canon_mem.starts_with("memory_") {
        return match canon_mem {
            "memory_search" | "memory_context" => {
                let q = args.get("query").or_else(|| args.get("sorgu")).and_then(|v| v.as_str()).unwrap_or("");
                let cat = args.get("category").or_else(|| args.get("kategori")).and_then(|v| v.as_str()).unwrap_or("");
                let ws = args.get("workspace").and_then(|v| v.as_str()).unwrap_or("");
                let raw_lim = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(20);
                let items = if raw_lim == 0 {
                    Vec::new()
                } else {
                    list_memories_scoped(&state.paths.memory_db, q, cat, ws, raw_lim.clamp(1, 500) as usize)
                };
                Ok(json!({ "items": items }))
            }
            "memory_add" => {
                let content = args.get("content").or_else(|| args.get("icerik")).and_then(|v| v.as_str()).unwrap_or("").trim();
                if content.is_empty() {
                    return Err("memory_add requires 'content'".into());
                }
                let cat = args.get("category").or_else(|| args.get("kategori")).and_then(|v| v.as_str()).unwrap_or("genel");
                let kw = args.get("keywords").or_else(|| args.get("anahtar_kelimeler")).and_then(|v| v.as_str()).unwrap_or("");
                let ws = args.get("workspace").and_then(|v| v.as_str()).unwrap_or("");
                let raw_imp = args.get("importance").or_else(|| args.get("onem")).and_then(|v| v.as_f64()).unwrap_or(0.7);
                let imp = if raw_imp.is_finite() { raw_imp.clamp(0.0, 1.0) } else { 0.7 };
                let id = add_memory_scoped(&state.paths.memory_db, content, cat, kw, imp, ws)?;
                crate::v4::extras::spawn_memory_embedding_for_id(
                    state.http.clone(),
                    state.paths.data_dir.clone(),
                    state.paths.memory_db.clone(),
                    id,
                    content.to_string(),
                );
                Ok(json!({ "ok": true, "id": id }))
            }
            "memory_add_temp" => {
                let content = args.get("content").or_else(|| args.get("icerik")).and_then(|v| v.as_str()).unwrap_or("").trim();
                if content.is_empty() {
                    return Err("memory_add_temp requires 'content'".into());
                }
                let cat = args.get("category").or_else(|| args.get("kategori")).and_then(|v| v.as_str()).unwrap_or("temp");
                let kw = args.get("keywords").or_else(|| args.get("anahtar_kelimeler")).and_then(|v| v.as_str()).unwrap_or("temp");
                let ws = args.get("workspace").and_then(|v| v.as_str()).unwrap_or("");
                let raw_imp = args.get("importance").or_else(|| args.get("onem")).and_then(|v| v.as_f64()).unwrap_or(0.25);
                let imp = if raw_imp.is_finite() { raw_imp.clamp(0.0, 0.34) } else { 0.25 };
                let id = add_memory_scoped(&state.paths.memory_db, content, cat, kw, imp, ws)?;
                Ok(json!({ "ok": true, "id": id, "temporary": true, "category": cat }))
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
                Ok(json!({
                    "ok": true,
                    "active_records": active_cnt,
                    "aktif_kayit": active_cnt,
                    "active_edges": edge_cnt,
                    "aktif_kenar": edge_cnt,
                    "db": state.paths.memory_db.display().to_string()
                }))
            }
            "memory_consolidate" => {
                let pruned = prune_old_memories(&state.paths.memory_db, 90, 0.35);
                Ok(json!({ "ok": true, "pruned": pruned, "budanan": pruned }))
            }
            "memory_archive" => {
                let db_path = state.paths.memory_db.clone();
                let backup_dir = db_path
                    .parent()
                    .unwrap_or(&state.paths.data_dir)
                    .join("yedekler");
                let backup = tokio::task::spawn_blocking(move || backup_memory_db(&db_path, &backup_dir))
                    .await
                    .map_err(|e| e.to_string())??;
                Ok(json!({ "ok": true, "backup": backup, "yedek": backup }))
            }
            "memory_update" => {
                let Some(old_id) = args.get("id").and_then(|v| v.as_i64()) else {
                    return Err("memory_update requires 'id'".into());
                };
                let content = args.get("content").or_else(|| args.get("icerik")).and_then(|v| v.as_str()).unwrap_or("").trim();
                if content.is_empty() {
                    return Err("memory_update requires 'content'".into());
                }
                let cat = args.get("category").or_else(|| args.get("kategori")).and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty());
                let imp = args.get("importance").or_else(|| args.get("onem")).and_then(|v| v.as_f64());
                let new_id = supersede_memory(&state.paths.memory_db, old_id, content, cat, imp)?;
                crate::v4::extras::spawn_memory_embedding_for_id(
                    state.http.clone(),
                    state.paths.data_dir.clone(),
                    state.paths.memory_db.clone(),
                    new_id,
                    content.to_string(),
                );
                Ok(json!({ "ok": true, "old_id": old_id, "id": new_id }))
            }
            "memory_graph_add" => {
                let subj = args.get("subject").or_else(|| args.get("ozne")).and_then(|v| v.as_str()).unwrap_or("").trim();
                let rel = args
                    .get("relation")
                    .or_else(|| args.get("predicate"))
                    .or_else(|| args.get("iliski"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim();
                let obj = args.get("object").or_else(|| args.get("nesne")).and_then(|v| v.as_str()).unwrap_or("").trim();
                let conf = args.get("confidence").or_else(|| args.get("guven")).and_then(|v| v.as_f64()).unwrap_or(0.85);
                let (id, superseded) = upsert_memory_edge(&state.paths.memory_db, subj, rel, obj, conf)?;
                Ok(json!({ "ok": true, "id": id, "superseded": superseded, "subject": subj, "relation": rel, "object": obj }))
            }
            "memory_graph_query" => {
                let q = args.get("query").or_else(|| args.get("sorgu")).and_then(|v| v.as_str()).unwrap_or("");
                let hist = args.get("include_history").or_else(|| args.get("gecmis_dahil")).and_then(|v| v.as_bool()).unwrap_or(false);
                let raw_lim = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(10);
                let edges = if raw_lim == 0 {
                    Vec::new()
                } else {
                    query_memory_edges(&state.paths.memory_db, q, hist, raw_lim.clamp(1, 200) as usize)
                };
                Ok(json!({ "ok": true, "edges": edges }))
            }
            _ => Err(format!("Unsupported memory tool: {tool_name}")),
        };
    }

    // Local Rust notes & session search tools
    if canon_mem == "session_search" {
        let q = args.get("query").or_else(|| args.get("sorgu")).and_then(|v| v.as_str()).unwrap_or("");
        let raw_lim = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(10);
        let items = if raw_lim == 0 {
            Vec::new()
        } else {
            search_sessions_history(&state.paths.session_db, q, raw_lim.clamp(1, 50) as usize)
        };
        return Ok(json!({ "ok": true, "count": items.len(), "items": items }));
    }
    if ns == "notes" || canon_mem.starts_with("note_") || canon_mem == "notes_list" {
        return match canon_mem {
            "notes_list" => Ok(json!({ "notes": list_notes(&state.paths.notes_dir) })),
            "note_read" => {
                let n = args.get("name").or_else(|| args.get("ad")).and_then(|v| v.as_str()).unwrap_or("").trim();
                if n.is_empty() {
                    return Err("note_read requires 'name'".into());
                }
                let exists = safe_resolve_under(&state.paths.notes_dir, n).map(|p| p.is_file()).unwrap_or(false)
                    || (!n.ends_with(".md") && !n.ends_with(".txt") && [".md", ".txt"].iter().any(|ext| {
                        safe_resolve_under(&state.paths.notes_dir, &format!("{n}{ext}")).map(|p| p.is_file()).unwrap_or(false)
                    }));
                if !exists {
                    return Err(format!("Not bulunamadı: {n}"));
                }
                let txt = read_note(&state.paths.notes_dir, n)?;
                Ok(json!({ "name": n, "content": txt }))
            }
            "note_write" => {
                let n = args.get("name").or_else(|| args.get("ad")).and_then(|v| v.as_str()).unwrap_or("").trim();
                let c = args.get("icerik").or_else(|| args.get("content")).and_then(|v| v.as_str()).unwrap_or("");
                if n.is_empty() {
                    return Err("not_yaz için 'ad' veya 'name' gerekli".into());
                }
                let saved = save_note(&state.paths.notes_dir, n, c)?;
                Ok(json!({ "ok": true, "name": saved }))
            }
            "note_search" => {
                let q = args.get("query").or_else(|| args.get("sorgu")).and_then(|v| v.as_str()).unwrap_or("");
                let raw_lim = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(10);
                let items = if raw_lim == 0 {
                    Vec::new()
                } else {
                    search_notes(&state.paths.notes_dir, q, raw_lim.clamp(1, 50) as usize)
                };
                Ok(json!({ "ok": true, "count": items.len(), "items": items }))
            }
            _ => Err(format!("Desteklenmeyen not aracı: {tool_name}")),
        };
    }

    // Yerel Rust web araçları
    if ns == "web" || matches!(tool_name, "search" | "fetch_content" | "web_fetch_content") {
        if matches!(tool_name, "search" | "web_search") {
            return dispatch_builtin_tool(
                &state.paths.root,
                &state.paths.arac_index_db,
                &state.paths.skills_dir,
                "web_search",
                args,
            );
        }
        if matches!(tool_name, "fetch_content" | "web_fetch_content") {
            let url = args.get("url").and_then(|v| v.as_str()).unwrap_or("").trim();
            if url.is_empty() {
                return Err("fetch_content için 'url' gerekli".into());
            }
            if !(url.starts_with("http://") || url.starts_with("https://")) {
                return Err("fetch_content için yalnızca http:// veya https:// URL desteklenir".into());
            }
            let resp = state
                .http
                .get(url)
                .timeout(Duration::from_secs(20))
                .send()
                .await
                .map_err(|e| format!("Web isteği hatası: {e}"))?;
            let status = resp.status().as_u16();
            let content_type = resp.headers().get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("").to_ascii_lowercase();
            let body_txt = resp.text().await.unwrap_or_default();
            let cleaned = if content_type.contains("html") || body_txt.trim_start().starts_with('<') {
                strip_html_to_text(&body_txt)
            } else {
                body_txt
            };
            let preview: String = cleaned.chars().take(6000).collect();
            return Ok(json!({ "url": url, "status": status, "content": preview }));
        }
    }

    // Eski 'ekran.*' aracı devre dışı (çift başlılığı önlemek için yalnızca Terminator MCP aktif)
    if ns.eq_ignore_ascii_case("ekran") {
        return Err(
            "Eski 'ekran.*' PC kontrol aracı devre dışı bırakıldı. Masaüstü ve UI otomasyonu için 'terminator.*' veya 'masaustu_kontrol' aracını kullan.".to_string(),
        );
    }

    // Kalıcı sıcak Terminator MCP köprüsü (sıfır soğuk başlatma)
    if ns.eq_ignore_ascii_case("terminator") {
        let root = state.paths.root.clone();
        let tool_owned = tool_name.to_string();
        let args_owned = args.clone();
        let out = tokio::task::spawn_blocking(move || {
            call_terminator_mcp_persistent(&root, &tool_owned, &args_owned)
        })
        .await
        .map_err(|e| format!("Terminator MCP görev hatası: {e}"))?;
        if out.starts_with("Hata:") || out.starts_with("Terminator") && out.contains("hatası") {
            return Err(out);
        }
        return Ok(json!({ "text": out }));
    }

    // Unity MCP köprüsü
    if ns == "unity" {
        return unity_bridge::call_unity_mcp(&state.http, tool_name, args).await;
    }

    // Kullanıcı kayıtlı MCP sunucuları (mcps.json + mcp_servers.db)
    let configured_mcps = load_mcps(state);
    if let Some(mcp_cfg) = configured_mcps
        .iter()
        .find(|m| m.get("name").and_then(|v| v.as_str()).map(|s| s.eq_ignore_ascii_case(ns)).unwrap_or(false))
    {
        if !mcp_is_enabled(mcp_cfg) {
            return Err(format!("'{ns}' MCP sunucusu devre dışı (enable: false)."));
        }
        let perm_mode = match mcp_cfg
            .get("permission_mode")
            .and_then(|v| v.as_str())
            .unwrap_or("ask_before_changes")
        {
            "always_allow" => minus_mcp_server::McpPermissionMode::AlwaysAllow,
            "always_ask" => minus_mcp_server::McpPermissionMode::AlwaysAsk,
            _ => minus_mcp_server::McpPermissionMode::AskBeforeChanges,
        };
        // Güvenlik: onay bayrakları ASLA modelin/isteğin `args` JSON'undan okunmaz;
        // yalnızca güvenilir çağrı katmanından geçirilen `user_approved` / `declared_read_only` geçerlidir.
        if !user_approved && minus_mcp_server::requires_user_approval(perm_mode, tool_name, declared_read_only) {
            return Err(format!(
                "ONAY GEREKLİ: '{ns}.{tool_name}' dış MCP aracı izin matrisi gereği kullanıcı onayı olmadan çalıştırılamaz (permission_mode={perm_mode:?})."
            ));
        }
        let mut clean_args = args.clone();
        if let Some(obj) = clean_args.as_object_mut() {
            obj.retain(|k, _| !k.starts_with('_'));
        }
        let url = mcp_cfg.get("url").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
        if !url.is_empty() {
            let rpc_req = json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "tools/call",
                "params": { "name": tool_name, "arguments": clean_args }
            });
            let val = post_mcp_json_bounded(&state.http, &url, &rpc_req, 30, ns).await?;
            if let Some(err) = val.get("error") {
                return Err(format!("MCP ({ns}) hatası: {err}"));
            }
            let result_val = val.get("result").cloned().unwrap_or(val);
            if result_val.get("isError").and_then(|v| v.as_bool()) == Some(true) {
                let err_txt = result_val
                    .get("content")
                    .and_then(|c| c.as_array())
                    .and_then(|arr| arr.iter().find_map(|it| it.get("text").and_then(|t| t.as_str())))
                    .unwrap_or("MCP aracı isError=true döndürdü");
                return Err(format!("MCP ({ns}.{tool_name}) hatası: {err_txt}"));
            }
            return Ok(result_val);
        }
        let cmd = mcp_cfg.get("command").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
        if !cmd.is_empty() {
            let args_vec = extract_mcp_args(mcp_cfg);
            let ns_owned = ns.to_string();
            let tool_owned = tool_name.to_string();
            let args_owned = clean_args;
            let result_val = tokio::task::spawn_blocking(move || {
                let refs: Vec<&str> = args_vec.iter().map(|s| s.as_str()).collect();
                mcp_client::call_tool_pooled(&ns_owned, &cmd, &refs, &tool_owned, args_owned)
            })
            .await
            .map_err(|e| format!("MCP görev hatası: {e}"))??;
            if result_val.get("isError").and_then(|v| v.as_bool()) == Some(true) {
                let err_txt = result_val
                    .get("content")
                    .and_then(|c| c.as_array())
                    .and_then(|arr| arr.iter().find_map(|it| it.get("text").and_then(|t| t.as_str())))
                    .unwrap_or("MCP aracı isError=true döndürdü");
                return Err(format!("MCP ({ns}.{tool_name}) hatası: {err_txt}"));
            }
            return Ok(result_val);
        }
    }

    // Yerleşik yerel NPM MCP sunucuları (arayuz/shadcn, tarayici/playwright, hata/chrome-devtools, dokuman/context7, sculta)
    if let Some((program, cmd_args)) = resolve_local_npm_mcp(state, ns) {
        if !user_approved
            && minus_mcp_server::requires_user_approval(
                minus_mcp_server::McpPermissionMode::AskBeforeChanges,
                tool_name,
                declared_read_only,
            )
        {
            return Err(format!(
                "ONAY GEREKLİ: '{ns}.{tool_name}' yerel MCP aracı izin matrisi gereği kullanıcı onayı olmadan çalıştırılamaz."
            ));
        }
        let ns_owned = ns.to_string();
        let tool_owned = tool_name.to_string();
        let mut args_owned = args.clone();
        if let Some(obj) = args_owned.as_object_mut() {
            obj.retain(|k, _| !k.starts_with('_'));
        }
        let result_val = tokio::task::spawn_blocking(move || {
            let refs: Vec<&str> = cmd_args.iter().map(|s| s.as_str()).collect();
            mcp_client::call_tool_pooled(&ns_owned, &program, &refs, &tool_owned, args_owned)
        })
        .await
        .map_err(|e| format!("MCP görev hatası: {e}"))??;
        if result_val.get("isError").and_then(|v| v.as_bool()) == Some(true) {
            let err_txt = result_val
                .get("content")
                .and_then(|c| c.as_array())
                .and_then(|arr| arr.iter().find_map(|it| it.get("text").and_then(|t| t.as_str())))
                .unwrap_or("MCP aracı isError=true döndürdü");
            return Err(format!("MCP ({ns}.{tool_name}) hatası: {err_txt}"));
        }
        return Ok(result_val);
    }

    Err(format!(
        "'{ns}.{tool_name}' için aktif MCP sunucusu veya yerleşik işleyici bulunamadı. 'MCP Sunucuları' sekmesinden '{ns}' sunucusunu ekleyebilirsin."
    ))
}


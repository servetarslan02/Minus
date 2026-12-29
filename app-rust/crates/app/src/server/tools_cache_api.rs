use super::*;
pub(super) async fn api_tools_call(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Response {
    let raw_name = body.get("name").and_then(|v| v.as_str()).unwrap_or("").trim();
    if raw_name.is_empty() {
        return (StatusCode::BAD_REQUEST, Json(json!({ "ok": false, "error": "name gerekli" }))).into_response();
    }
    let explicit_ns = body
        .get("ns")
        .or_else(|| body.get("namespace"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    let (resolved_ns, tool_name): (String, String) = if let Some((left, right)) = raw_name.split_once('.') {
        (left.trim().to_string(), right.trim().to_string())
    } else if !explicit_ns.is_empty() {
        (explicit_ns.to_string(), raw_name.to_string())
    } else {
        let found_ns = lookup_tool_ns(&state.paths.arac_index_db, raw_name).unwrap_or_else(|| "core".to_string());
        (found_ns, raw_name.to_string())
    };

    let raw_args = body.get("args").cloned().unwrap_or(json!({}));
    let args = screen_capture::enforce_screen_args(&tool_name, &raw_args);
    let cache_db = tool_cache_db_path(&state);
    let query_str = args
        .get("query")
        .or_else(|| args.get("sorgu"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let cache_key = format!("{resolved_ns}.{tool_name}::{args}");
    let canon_name = minus_tools::canonical_tool_name(&tool_name);
    let cache_ns: Option<&str> = match canon_name {
        "web_search" | "find_tool" | "list_tools" | "web_fetch_content" => Some(&resolved_ns),
        "note_read" => Some("api_notes"),
        "memory_graph_query" => Some("api_mem"),
        _ => match tool_name.as_str() {
            "not_oku" => Some("api_notes"),
            "hafiza_graf_ara" => Some("api_mem"),
            "fetch_content" => Some(&resolved_ns),
            _ => None,
        },
    };
    let cacheable = cache_ns.is_some();
    let cache_ttl = match canon_name {
        "note_read" | "memory_graph_query" => 60.0,
        _ => 300.0,
    };
    let ym = format!("{}", now_ms() / 1000 / 86400 / 30);
    // `memory_graph_query` için `include_history` veya özel `limit` varsa semantik L2'yi devre dışı bırak
    // (farklı parametrelerle yanlış önbellek isabetini önler).
    let allow_semantic_l2 = !query_str.is_empty()
        && match canon_name {
            "web_search" | "find_tool" => true,
            "memory_graph_query" => {
                args.get("include_history").is_none()
                    && args.get("gecmis_dahil").is_none()
                    && args.get("limit").is_none()
            }
            _ => false,
        };
    if cacheable {
        let db_r = cache_db.clone();
        let key_r = cache_key.clone();
        let tn_r = tool_name.clone();
        let ns_r = cache_ns.map(ToString::to_string);
        let q_r = if allow_semantic_l2 { Some(query_str.to_string()) } else { None };
        let hit_opt = tokio::task::spawn_blocking(move || {
            tool_cache::lookup_cached(&db_r, &key_r, &tn_r, ns_r.as_deref(), q_r.as_deref(), cache_ttl)
        })
        .await
        .ok()
        .flatten();
        if let Some(hit_str) = hit_opt
            && let Ok(hit_val) = serde_json::from_str::<Value>(&hit_str)
        {
            let _ = audit_and_maintenance::append_audit_log(
                &state.paths.logs_dir,
                &ym,
                &json!({ "arac": tool_name, "ns": resolved_ns, "onbellek": true, "hata": false }),
            );
            return Json(json!({ "ok": true, "ns": resolved_ns, "name": tool_name, "cached": true, "result": hit_val })).into_response();
        }
    }
    match dispatch_universal_tool(&state, &resolved_ns, &tool_name, &args).await {
        Ok(res) => {
            if let Some(cns) = cache_ns
                && let Ok(res_str) = serde_json::to_string(&res)
            {
                let db_w = cache_db.clone();
                let key_w = cache_key.clone();
                let tn_w = tool_name.clone();
                let cns_w = cns.to_string();
                let q_w = query_str.to_string();
                let _ = tokio::task::spawn_blocking(move || {
                    let _ = tool_cache::put_cached(&db_w, &key_w, &tn_w, &cns_w, &q_w, &res_str);
                })
                .await;
            }
            invalidate_agent_tool_cache_on_write(&state, &tool_name, &args);
            let _ = audit_and_maintenance::append_audit_log(
                &state.paths.logs_dir,
                &ym,
                &json!({ "arac": tool_name, "ns": resolved_ns, "onbellek": false, "hata": false }),
            );
            Json(json!({ "ok": true, "ns": resolved_ns, "name": tool_name, "cached": false, "result": res })).into_response()
        }
        Err(e) => {
            let _ = audit_and_maintenance::append_audit_log(
                &state.paths.logs_dir,
                &ym,
                &json!({ "arac": tool_name, "ns": resolved_ns, "onbellek": false, "hata": true, "mesaj": e }),
            );
            (StatusCode::BAD_REQUEST, Json(json!({ "ok": false, "ns": resolved_ns, "name": tool_name, "error": e }))).into_response()
        }
    }
}

pub(super) async fn api_tools_cache_stats(State(state): State<Arc<AppState>>) -> Json<Value> {
    let db = tool_cache_db_path(&state);
    let out = tokio::task::spawn_blocking(move || tool_cache::stats(&db))
        .await
        .unwrap_or_else(|_| json!({ "entries": 0, "hits": 0, "misses": 0, "hit_rate_pct": 0.0, "by_tool": [] }));
    Json(out)
}

pub(super) async fn api_tools_cache_clear(State(state): State<Arc<AppState>>) -> Json<Value> {
    let db = tool_cache_db_path(&state);
    let res = tokio::task::spawn_blocking(move || tool_cache::clear_all(&db))
        .await
        .unwrap_or_else(|e| Err(e.to_string()));
    match res {
        Ok(removed) => Json(json!({ "ok": true, "removed": removed })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

pub(super) fn file_mtime_size_fingerprint(path: &Path) -> String {
    match fs::metadata(path) {
        Ok(m) => {
            let mtime_ms = m
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_millis())
                .unwrap_or(0);
            format!("{mtime_ms}:{}", m.len())
        }
        Err(_) => "missing".to_string(),
    }
}

pub(super) fn agent_tool_cache_spec(
    state: &AppState,
    name: &str,
    args: &Value,
) -> Option<(String, String, f64, Option<String>)> {
    match name {
        "web_search" => {
            let q = args
                .get("query")
                .or_else(|| args.get("sorgu"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            if q.is_empty() {
                return None;
            }
            Some((
                "agent_web".to_string(),
                format!("agent.web_search::{args}"),
                300.0,
                Some(q.to_string()),
            ))
        }
        "web_fetch_content" => Some((
            "agent_web".to_string(),
            format!("agent.web_fetch_content::{args}"),
            300.0,
            None,
        )),
        "rag_search" => {
            let q = args
                .get("query")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            if q.is_empty() {
                return None;
            }
            Some((
                "agent_rag".to_string(),
                format!("agent.rag_search::{args}"),
                120.0,
                Some(q.to_string()),
            ))
        }
        "find_tool" | "load_tool" | "search_skills" | "read_skill" | "unity_tools" | "list_mcp"
        | "arac_bul" | "arac_yukle" | "beceri_ara" | "beceri_oku" | "unity_araclar" | "mcp_listele" => {
            let q = args
                .get("query")
                .or_else(|| args.get("sorgu"))
                .or_else(|| args.get("name"))
                .or_else(|| args.get("ad"))
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string);
            let canon = minus_tools::canonical_tool_name(name);
            Some((
                "agent_tools".to_string(),
                format!("agent.{canon}::{args}"),
                180.0,
                q,
            ))
        }
        "dosya_ara" | "search_files" => {
            let q = args.get("query").and_then(|v| v.as_str()).unwrap_or("").trim();
            if q.is_empty() {
                return None;
            }
            Some((
                "agent_fs".to_string(),
                format!("agent.dosya_ara::{args}"),
                45.0,
                Some(q.to_string()),
            ))
        }
        "dosya_oku" | "read_file" => {
            let p_str = args.get("path").and_then(|v| v.as_str()).unwrap_or("").trim();
            if p_str.is_empty() {
                return None;
            }
            let target = PathBuf::from(p_str);
            let abs = if target.is_absolute() {
                target
            } else {
                state.paths.root.join(target)
            };
            let fp = file_mtime_size_fingerprint(&abs);
            let s_line = args.get("start_line").and_then(|v| v.as_u64()).map(|n| n.to_string()).unwrap_or_default();
            let e_line = args.get("end_line").and_then(|v| v.as_u64()).map(|n| n.to_string()).unwrap_or_default();
            Some((
                "agent_fs".to_string(),
                format!("agent.dosya_oku::{}::{fp}::{s_line}:{e_line}", abs.to_string_lossy()),
                60.0,
                None,
            ))
        }
        "dizin_listele" | "list_directory" => {
            let p_str = args.get("path").and_then(|v| v.as_str()).unwrap_or(".").trim();
            let target = PathBuf::from(p_str);
            let abs = if target.is_absolute() {
                target
            } else {
                state.paths.root.join(target)
            };
            let fp = file_mtime_size_fingerprint(&abs);
            Some((
                "agent_fs".to_string(),
                format!("agent.dizin_listele::{}::{fp}", abs.to_string_lossy()),
                60.0,
                None,
            ))
        }
        "not_oku" | "note_read" => {
            let ad = args.get("ad").or_else(|| args.get("name")).and_then(|v| v.as_str()).unwrap_or("").trim();
            if ad.is_empty() {
                return None;
            }
            let abs = safe_resolve_under(&state.paths.notes_dir, ad)?;
            let fp = file_mtime_size_fingerprint(&abs);
            Some((
                "agent_fs".to_string(),
                format!("agent.not_oku::{}::{fp}", abs.to_string_lossy()),
                60.0,
                None,
            ))
        }
        "hafiza_graf_ara" | "memory_graph_query" => {
            let q = args
                .get("sorgu")
                .or_else(|| args.get("query"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            Some((
                "agent_mem".to_string(),
                format!("agent.hafiza_graf_ara::{args}"),
                60.0,
                if q.is_empty() { None } else { Some(q.to_string()) },
            ))
        }
        "powershell" | "shell" => {
            let cmd = args
                .get("command")
                .or_else(|| args.get("cmd"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            if !tool_cache::is_readonly_shell_command(cmd) {
                return None;
            }
            let cwd = args
                .get("cwd")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| state.paths.root.to_str().unwrap_or(""));
            Some((
                "agent_fs".to_string(),
                format!("ps::{cwd}::{cmd}"),
                45.0,
                None,
            ))
        }
        _ => None,
    }
}

pub(crate) fn invalidate_memory_tool_caches(state: &AppState) {
    let cache_db = tool_cache_db_path(state);
    let _ = tool_cache::invalidate_ns(&cache_db, "agent_mem");
    let _ = tool_cache::invalidate_ns(&cache_db, "api_mem");
}

pub(super) fn invalidate_agent_tool_cache_on_write(state: &AppState, name: &str, args: &Value) {
    let cache_db = tool_cache_db_path(state);
    let canon = minus_tools::canonical_tool_name(name);
    match canon {
        "write_file" | "edit_file" | "note_write" => {
            let _ = tool_cache::invalidate_ns(&cache_db, "agent_fs");
            let _ = tool_cache::invalidate_ns(&cache_db, "api_notes");
        }
        "shell" => {
            let cmd = args
                .get("command")
                .or_else(|| args.get("cmd"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if !tool_cache::is_readonly_shell_command(cmd) {
                let _ = tool_cache::invalidate_ns(&cache_db, "agent_fs");
                let _ = tool_cache::invalidate_ns(&cache_db, "api_notes");
            }
        }
        "rag_ingest" => {
            let _ = tool_cache::invalidate_ns(&cache_db, "agent_rag");
        }
        "memory_add" | "memory_add_temp" | "memory_update" | "memory_consolidate" | "memory_graph_add" => {
            invalidate_memory_tool_caches(state);
        }
        _ => {}
    }
}

pub(super) async fn list_mcp_server_tools(state: &AppState, server: &str) -> String {
    if server.is_empty() {
        let configured: Vec<Value> = load_mcps(state).into_iter().filter(mcp_is_enabled).collect();
        let summary = json!({
            "configured": configured,
            "builtin_local": ["unity", "sculta", "shadcn", "playwright", "chrome-devtools", "context7"]
        });
        return truncate_utf8_chars(&serde_json::to_string_pretty(&summary).unwrap_or_default(), 10000);
    }
    if server.eq_ignore_ascii_case("unity") {
        let tools = unity_bridge::list_unity_tools_live_or_cached(
            &state.http,
            &state.paths.root,
            &state.paths.data_dir,
        )
        .await;
        return truncate_utf8_chars(&serde_json::to_string_pretty(&tools).unwrap_or_default(), 10000);
    }
    let configured = load_mcps(state);
    if let Some(mcp_cfg) = configured.iter().find(|m| {
        m.get("name")
            .and_then(|v| v.as_str())
            .map(|s| s.eq_ignore_ascii_case(server))
            .unwrap_or(false)
    }) {
        if !mcp_is_enabled(mcp_cfg) {
            return format!("'{server}' MCP sunucusu devre dışı (enable: false).");
        }
        let url = mcp_cfg.get("url").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
        if !url.is_empty() {
            let rpc = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {} });
            return match state
                .http
                .post(&url)
                .json(&rpc)
                .timeout(Duration::from_secs(20))
                .send()
                .await
            {
                Ok(r) => match r.json::<Value>().await {
                    Ok(v) => truncate_utf8_chars(&serde_json::to_string_pretty(&v).unwrap_or_default(), 10000),
                    Err(e) => format!("HTTP MCP ({server}) JSON hatası: {e}"),
                },
                Err(e) => format!("HTTP MCP ({server}) bağlantı hatası: {e}"),
            };
        }
        let cmd = mcp_cfg.get("command").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
        if !cmd.is_empty() {
            let args_vec = extract_mcp_args(mcp_cfg);
            let ns_owned = server.to_string();
            return match tokio::task::spawn_blocking(move || {
                let refs: Vec<&str> = args_vec.iter().map(|s| s.as_str()).collect();
                mcp_client::list_tools_pooled(&ns_owned, &cmd, &refs)
            })
            .await
            {
                Ok(Ok(tools)) => truncate_utf8_chars(&serde_json::to_string_pretty(&tools).unwrap_or_default(), 10000),
                Ok(Err(e)) => format!("MCP ({server}) liste hatası: {e}"),
                Err(e) => format!("MCP görev hatası: {e}"),
            };
        }
    }
    if let Some((program, cmd_args)) = resolve_local_npm_mcp(state, server) {
        let ns_owned = server.to_string();
        return match tokio::task::spawn_blocking(move || {
            let refs: Vec<&str> = cmd_args.iter().map(|s| s.as_str()).collect();
            mcp_client::list_tools_pooled(&ns_owned, &program, &refs)
        })
        .await
        {
            Ok(Ok(tools)) => truncate_utf8_chars(&serde_json::to_string_pretty(&tools).unwrap_or_default(), 10000),
            Ok(Err(e)) => format!("MCP ({server}) liste hatası: {e}"),
            Err(e) => format!("MCP görev hatası: {e}"),
        };
    }
    format!("Hata: '{server}' adlı MCP sunucusu bulunamadı.")
}

pub(super) async fn api_mcp_call(Json(body): Json<Value>) -> Response {
    let command = body.get("command").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    let tool = body.get("tool").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    if command.is_empty() || tool.is_empty() {
        return (StatusCode::BAD_REQUEST, Json(json!({ "ok": false, "error": "command ve tool gerekli" }))).into_response();
    }
    let args_vec: Vec<String> = body
        .get("args")
        .and_then(|v| v.as_array())
        .map(|arr| arr.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect())
        .unwrap_or_default();
    let tool_args = body.get("tool_args").cloned().unwrap_or(json!({}));
    let ns = body.get("ns").and_then(|v| v.as_str()).unwrap_or("external").to_string();
    let tool_bg = tool.clone();
    let call_res = tokio::task::spawn_blocking(move || {
        let arg_refs: Vec<&str> = args_vec.iter().map(|s| s.as_str()).collect();
        mcp_client::call_tool_pooled(&ns, &command, &arg_refs, &tool_bg, tool_args)
    })
    .await
    .unwrap_or_else(|e| Err(format!("MCP çağrı görev hatası: {e}")));
    match call_res {
        Ok(res) => Json(json!({ "ok": true, "tool": tool, "result": res })).into_response(),
        Err(e) => (StatusCode::BAD_GATEWAY, Json(json!({ "ok": false, "error": e }))).into_response(),
    }
}

pub(super) async fn api_maintenance_rotate_logs(State(state): State<Arc<AppState>>) -> Json<Value> {
    let rotated = audit_and_maintenance::rotate_large_logs(
        &state.paths.logs_dir,
        audit_and_maintenance::LOG_ROTATE_MAX_BYTES,
    );
    Json(json!({ "ok": true, "rotated": rotated }))
}


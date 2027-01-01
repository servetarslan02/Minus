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
    #[cfg(windows)]
    {
        let candidates = [
            r"C:\Program Files\nodejs\node.exe",
            r"C:\Program Files (x86)\nodejs\node.exe",
        ];
        for c in candidates {
            if Path::new(c).exists() {
                return c.to_string();
            }
        }
    }
    "node".to_string()
}

fn find_npx_command(extra_args: Vec<String>) -> (String, Vec<String>) {
    let mut args = vec!["--yes".to_string()];
    args.extend(extra_args);
    #[cfg(windows)]
    {
        for c in [
            r"C:\Program Files\nodejs\npx.cmd",
            r"C:\Program Files (x86)\nodejs\npx.cmd",
        ] {
            if Path::new(c).exists() {
                return (c.to_string(), args);
            }
        }
        ("npx.cmd".to_string(), args)
    }
    #[cfg(not(windows))]
    {
        ("npx".to_string(), args)
    }
}

fn resolve_pinned_npm_spec(root: &Path, pkg: &str, default_version: &str) -> String {
    let pkg_json = root.join("araclar").join("npm").join("package.json");
    if let Ok(raw) = fs::read_to_string(&pkg_json)
        && let Ok(v) = serde_json::from_str::<Value>(&raw)
        && let Some(ver) = v
            .get("dependencies")
            .and_then(|d| d.get(pkg))
            .and_then(|x| x.as_str())
    {
        let clean = ver.trim().trim_start_matches(['^', '~']);
        if !clean.is_empty()
            && clean != "latest"
            && clean != "*"
            && clean.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'+'))
        {
            return format!("{pkg}@{clean}");
        }
    }
    format!("{pkg}@{default_version}")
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
        "shadcn" => {
            let script = npm_modules.join("shadcn").join("dist").join("index.js");
            if script.exists() {
                return Some((node, vec![script.to_string_lossy().to_string(), "mcp".into()]));
            }
            let spec = resolve_pinned_npm_spec(&state.paths.root, "shadcn", "2");
            return Some(find_npx_command(vec![spec, "mcp".into()]));
        }
        "playwright" => {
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
            let spec = resolve_pinned_npm_spec(&state.paths.root, "@playwright/mcp", "0.0.88");
            return Some(find_npx_command(vec![spec, "--headless".into()]));
        }
        "chrome-devtools" => {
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
            let spec = resolve_pinned_npm_spec(&state.paths.root, "chrome-devtools-mcp", "0");
            return Some(find_npx_command(vec![spec, "--headless".into(), "--isolated".into()]));
        }
        "context7" => {
            let script = npm_modules
                .join("@upstash")
                .join("context7-mcp")
                .join("dist")
                .join("index.js");
            if script.exists() {
                return Some((node, vec![script.to_string_lossy().to_string()]));
            }
            let spec = resolve_pinned_npm_spec(&state.paths.root, "@upstash/context7-mcp", "1");
            return Some(find_npx_command(vec![spec]));
        }
        "magicui" => {
            let spec = resolve_pinned_npm_spec(&state.paths.root, "@magicuidesign/mcp", "1");
            return Some(find_npx_command(vec![spec]));
        }
        "sculta" => {
            #[cfg(windows)]
            let cmd_bin = npm_modules.join(".bin").join("sculta-mcp.cmd");
            #[cfg(not(windows))]
            let cmd_bin = npm_modules.join(".bin").join("sculta-mcp");
            if cmd_bin.exists() {
                return Some((cmd_bin.to_string_lossy().to_string(), Vec::new()));
            }
        }
        _ => {}
    }
    None
}

/// HTTP ucundan çalıştırılabilen yerleşik araçlar. Kabuk, dosya yazma, tarayıcı ve masaüstü buradan açılmaz.
const HTTP_TOOLS: &[&str] = &[
    "analyze_project", "ast_search", "create_skill", "find_tool", "read_skill", "search_skills", "manage_todos",
    "web_search", "web_fetch_content", "session_search", "notes_list", "note_read", "note_write", "note_search",
    "memory_search", "memory_add", "memory_add_temp", "memory_update", "memory_delete", "memory_status", "memory_consolidate",
    "memory_archive", "memory_graph_add", "memory_graph_query",
];

/// `/api/tools/call`: dış MCP sunucuları önce çözülür (sunucunun `search` gibi bir aracı yerleşik araca sapmaz);
/// yerleşik araçlar modelin kullandığı yürütücünün aynısından geçer, sonuç da modelin gördüğü sonuçtur.
pub(super) async fn dispatch_universal_tool(
    state: &Arc<AppState>,
    ns: &str,
    tool: &str,
    args: &Value,
) -> Result<Value, String> {
    let ns = ns.trim();
    if let Some(mode) = mcp_call::permission_mode(state, ns) {
        mcp_call::check_http_permission(state, mode, ns, tool).await?;
        return mcp_call::invoke(state, ns, tool, args).await;
    }
    let terminator = ns.eq_ignore_ascii_case("terminator");
    if !terminator && !HTTP_TOOLS.contains(&tool) {
        return Err(format!("'{ns}.{tool}' bulunamadı ya da bu uçtan çağrılamaz."));
    }
    if tool == "web_fetch_content" {
        return chat::tool_runner::fetch_web_page(args).await.map(Value::String);
    }
    if terminator {
        guard::check_tool_arguments(tool, args).map_err(|reason| format!("Güvenlik engeli: {reason}"))?;
    }
    let (st, tool, args) = (state.clone(), tool.to_string(), args.clone());
    let res = tokio::task::spawn_blocking(move || {
        if terminator {
            ToolExecResult::from_text(call_terminator_mcp_persistent(&st.paths.root, &tool, &args), 0)
        } else {
            execute_agent_tool_with_ctx(&st, None, &tool, &args)
        }
    })
    .await
    .map_err(|e| format!("Araç görev hatası: {e}"))?;
    if res.is_error {
        return Err(res.combined);
    }
    Ok(serde_json::from_str(&res.combined).unwrap_or(Value::String(res.combined)))
}

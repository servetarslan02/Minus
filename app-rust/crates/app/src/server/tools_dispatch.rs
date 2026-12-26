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
        "arayuz" | "shadcn" => {
            let script = npm_modules.join("shadcn").join("dist").join("index.js");
            if script.exists() {
                return Some((node, vec![script.to_string_lossy().to_string(), "mcp".into()]));
            }
            return Some(("cmd.exe".into(), vec!["/c".into(), "npx".into(), "-y".into(), "shadcn@latest".into(), "mcp".into()]));
        }
        "tarayici" => {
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
        "dokuman" | "context7" => {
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
    let is_builtin = matches!(
        tool_name,
        "arac_bul" | "arac_listele" | "arac_yukle" | "beceri_ara" | "beceri_oku" | "web_search"
    );
    if is_builtin || ns == "cekirdek" {
        if tool_name == "todo" {
            let todos_path = state.paths.data_dir.join("veri").join("todos.json");
            let action = args.get("islem").or_else(|| args.get("action")).and_then(|v| v.as_str()).unwrap_or("listele");
            if action == "olustur" || action == "ekle" {
                let aciklama = args.get("aciklama").or_else(|| args.get("text")).and_then(|v| v.as_str()).unwrap_or("").trim();
                if aciklama.is_empty() {
                    return Err("todo eklemek için 'aciklama' gerekli".into());
                }
                return todos::add_todo(&todos_path, aciklama);
            }
            return Ok(json!({ "todos": todos::load_todos(&todos_path) }));
        }
        if tool_name == "proje_analiz" {
            let target = args
                .get("path")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
                .map(std::path::PathBuf::from)
                .unwrap_or_else(|| state.paths.root.clone());
            return Ok(minus_tools::project_intel::analyze_project(&target));
        }
        if tool_name == "ast_ara" {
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
        if tool_name == "beceri_olustur" {
            let out = super::execute_agent_tool(&state, "beceri_olustur", args);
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

    // Yerel Rust hafıza araçları
    if ns == "hafiza" || tool_name.starts_with("hafiza_") {
        return match tool_name {
            "hafiza_ara" | "hafiza_baglam" => {
                let q = args.get("sorgu").or_else(|| args.get("query")).and_then(|v| v.as_str()).unwrap_or("");
                let cat = args.get("kategori").or_else(|| args.get("category")).and_then(|v| v.as_str()).unwrap_or("");
                let lim = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(20) as usize;
                Ok(json!({ "items": list_memories(&state.paths.memory_db, q, cat, lim) }))
            }
            "hafiza_ekle" => {
                let content = args.get("icerik").or_else(|| args.get("content")).and_then(|v| v.as_str()).unwrap_or("").trim();
                if content.is_empty() {
                    return Err("hafiza_ekle için 'icerik' veya 'content' gerekli".into());
                }
                let cat = args.get("kategori").or_else(|| args.get("category")).and_then(|v| v.as_str()).unwrap_or("genel");
                let kw = args.get("anahtar_kelimeler").or_else(|| args.get("keywords")).and_then(|v| v.as_str()).unwrap_or("");
                let imp = args.get("onem").or_else(|| args.get("importance")).and_then(|v| v.as_f64()).unwrap_or(0.7);
                let id = add_memory(&state.paths.memory_db, content, cat, kw, imp)?;
                Ok(json!({ "ok": true, "id": id }))
            }
            "hafiza_durum" => {
                let items = list_memories(&state.paths.memory_db, "", "", 500);
                Ok(json!({ "ok": true, "aktif_kayit": items.len(), "db": state.paths.memory_db.display().to_string() }))
            }
            "hafiza_konsolide_et" => {
                let pruned = prune_old_memories(&state.paths.memory_db, 90, 0.35);
                Ok(json!({ "ok": true, "budanan": pruned }))
            }
            "hafiza_arsivle" => {
                let backup = backup_memory_db(&state.paths.memory_db, &state.paths.data_dir.join("memory").join("backups"))?;
                Ok(json!({ "ok": true, "yedek": backup }))
            }
            _ => Err(format!("Desteklenmeyen hafıza aracı: {tool_name}")),
        };
    }

    // Yerel Rust not araçları
    if ns == "notlar" || tool_name.starts_with("not_") {
        return match tool_name {
            "not_listele" => Ok(json!({ "notes": list_notes(&state.paths.notes_dir) })),
            "not_oku" => {
                let n = args.get("ad").or_else(|| args.get("name")).and_then(|v| v.as_str()).unwrap_or("").trim();
                if n.is_empty() {
                    return Err("not_oku için 'ad' veya 'name' gerekli".into());
                }
                let txt = read_note(&state.paths.notes_dir, n)?;
                Ok(json!({ "name": n, "content": txt }))
            }
            "not_yaz" => {
                let n = args.get("ad").or_else(|| args.get("name")).and_then(|v| v.as_str()).unwrap_or("").trim();
                let c = args.get("icerik").or_else(|| args.get("content")).and_then(|v| v.as_str()).unwrap_or("");
                if n.is_empty() {
                    return Err("not_yaz için 'ad' veya 'name' gerekli".into());
                }
                save_note(&state.paths.notes_dir, n, c)?;
                Ok(json!({ "ok": true, "name": n }))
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
            let body_txt = resp.text().await.unwrap_or_default();
            let preview: String = body_txt.chars().take(6000).collect();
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
        let url = mcp_cfg.get("url").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
        if !url.is_empty() {
            let rpc_req = json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "tools/call",
                "params": { "name": tool_name, "arguments": args }
            });
            let resp = state
                .http
                .post(&url)
                .json(&rpc_req)
                .timeout(Duration::from_secs(30))
                .send()
                .await
                .map_err(|e| format!("HTTP MCP ({ns}) bağlantı hatası: {e}"))?;
            let val = resp.json::<Value>().await.map_err(|e| format!("HTTP MCP ({ns}) JSON hatası: {e}"))?;
            if let Some(err) = val.get("error") {
                return Err(format!("MCP ({ns}) hatası: {err}"));
            }
            return Ok(val.get("result").cloned().unwrap_or(val));
        }
        let cmd = mcp_cfg.get("command").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
        if !cmd.is_empty() {
            let args_vec = extract_mcp_args(mcp_cfg);
            let ns_owned = ns.to_string();
            let tool_owned = tool_name.to_string();
            let args_owned = args.clone();
            return tokio::task::spawn_blocking(move || {
                let refs: Vec<&str> = args_vec.iter().map(|s| s.as_str()).collect();
                mcp_client::call_tool_pooled(&ns_owned, &cmd, &refs, &tool_owned, args_owned)
            })
            .await
            .map_err(|e| format!("MCP görev hatası: {e}"))?;
        }
    }

    // Yerleşik yerel NPM MCP sunucuları (arayuz/shadcn, tarayici/playwright, hata/chrome-devtools, dokuman/context7, sculta)
    if let Some((program, cmd_args)) = resolve_local_npm_mcp(state, ns) {
        let ns_owned = ns.to_string();
        let tool_owned = tool_name.to_string();
        let args_owned = args.clone();
        return tokio::task::spawn_blocking(move || {
            let refs: Vec<&str> = cmd_args.iter().map(|s| s.as_str()).collect();
            mcp_client::call_tool_pooled(&ns_owned, &program, &refs, &tool_owned, args_owned)
        })
        .await
        .map_err(|e| format!("MCP görev hatası: {e}"))?;
    }

    Err(format!(
        "'{ns}.{tool_name}' için aktif MCP sunucusu veya yerleşik işleyici bulunamadı. 'MCP Sunucuları' sekmesinden '{ns}' sunucusunu ekleyebilirsin."
    ))
}


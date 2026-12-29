use super::*;

static MCPS_JSON_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub(super) fn mcps_json_path(state: &AppState) -> PathBuf {
    state.paths.data_dir.join("mcps.json")
}

fn load_mcps_json_only(state: &AppState) -> Vec<Value> {
    let p = mcps_json_path(state);
    fs::read_to_string(&p)
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default()
}

/// Bir MCP kaydının etkin olup olmadığını döndürür (`enable` ve `enabled` alanlarını destekler; yoksa varsayılan `true`).
pub(super) fn mcp_is_enabled(m: &Value) -> bool {
    if let Some(b) = m.get("enable").and_then(|v| v.as_bool()) {
        return b;
    }
    if let Some(b) = m.get("enabled").and_then(|v| v.as_bool()) {
        return b;
    }
    true
}

/// MCP yapılandırmasından `args_list` / `args` argüman listesini çıkarır.
pub(super) fn extract_mcp_args(mcp_cfg: &Value) -> Vec<String> {
    if let Some(arr) = mcp_cfg.get("args_list").and_then(|v| v.as_array()) {
        arr.iter().filter_map(|x| x.as_str().map(String::from)).collect()
    } else if let Some(arr) = mcp_cfg.get("args").and_then(|v| v.as_array()) {
        arr.iter().filter_map(|x| x.as_str().map(String::from)).collect()
    } else {
        mcp_cfg
            .get("args")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .split_whitespace()
            .map(String::from)
            .collect()
    }
}

pub(super) fn load_mcps(state: &AppState) -> Vec<Value> {
    let mut items = load_mcps_json_only(state);
    for it in &mut items {
        if let Some(obj) = it.as_object_mut() {
            obj.entry("source".to_string()).or_insert_with(|| json!("json"));
            obj.entry("permission_mode".to_string())
                .or_insert_with(|| json!("ask_before_changes"));
        }
    }
    let reg = McpRegistryStore::new(&state.paths.data_dir);
    for entry in reg.list() {
        let ename = entry.get("name").and_then(|v| v.as_str()).unwrap_or("");
        if !ename.is_empty()
            && !items
                .iter()
                .any(|x| x.get("name").and_then(|v| v.as_str()).is_some_and(|s| s.eq_ignore_ascii_case(ename)))
        {
            items.push(entry);
        }
    }
    items
}

pub(super) fn save_mcps_unlocked(state: &AppState, items: &[Value]) -> Result<(), String> {
    let p = mcps_json_path(state);
    if let Some(parent) = p.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let clean: Vec<Value> = items
        .iter()
        .filter(|it| it.get("source").and_then(|s| s.as_str()) != Some("registry_db"))
        .map(|it| {
            let mut v = it.clone();
            if let Some(obj) = v.as_object_mut()
                && obj.get("source").and_then(|s| s.as_str()) == Some("json") {
                    obj.remove("source");
                }
            v
        })
        .collect();
    let s = serde_json::to_string_pretty(&Value::Array(clean)).map_err(|e| e.to_string())?;
    let tmp = p.with_extension(format!("json.tmp.{}", std::process::id()));
    fs::write(&tmp, s).map_err(|e| e.to_string())?;
    if let Err(e) = fs::rename(&tmp, &p) {
        let _ = fs::remove_file(&tmp);
        return Err(e.to_string());
    }
    Ok(())
}

pub(super) async fn api_mcps_list(State(state): State<Arc<AppState>>) -> Json<Value> {
    let mcps = load_mcps(&state);
    let pool = tokio::task::spawn_blocking(mcp_client::pool_status)
        .await
        .unwrap_or_default();
    Json(json!({ "ok": true, "mcps": mcps, "pool": pool }))
}

pub(super) async fn api_mcps_pool_get() -> Json<Value> {
    let pool = tokio::task::spawn_blocking(mcp_client::pool_status)
        .await
        .unwrap_or_default();
    Json(json!({ "ok": true, "pool": pool }))
}

pub(super) async fn api_mcps_pool_reset(Json(body): Json<Value>) -> Json<Value> {
    let name = body
        .get("name")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let (closed, pool) = tokio::task::spawn_blocking(move || {
        let closed = mcp_client::pool_reset(name.as_deref());
        let pool = mcp_client::pool_status();
        (closed, pool)
    })
    .await
    .unwrap_or((0, Vec::new()));
    Json(json!({ "ok": true, "closed": closed, "pool": pool }))
}

pub(super) async fn api_mcps_add(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Response {
    let name = body.get("name").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    if !minus_mcp_server::is_valid_mcp_server_name(&name) {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "Geçersiz MCP sunucu adı (yalnızca harf, rakam, '-', '_' ve '.' kabul edilir)" })),
        )
            .into_response();
    }
    let command = body.get("command").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    let args_str = body.get("args").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    let url = body.get("url").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    if command.is_empty() && url.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "command veya url gerekli" })),
        )
            .into_response();
    }
    if minus_mcp_server::has_control_chars(&command)
        || minus_mcp_server::has_control_chars(&args_str)
        || minus_mcp_server::has_control_chars(&url)
    {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "command, args veya url içinde kontrol karakterine izin verilmez" })),
        )
            .into_response();
    }
    if !url.is_empty()
        && ((!url.starts_with("http://") && !url.starts_with("https://")) || url.contains('@'))
    {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "url http:// veya https:// ile başlamalı ve kimlik bilgisi (@) içermemelidir" })),
        )
            .into_response();
    }
    let enable = body
        .get("enable")
        .or_else(|| body.get("enabled"))
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let requested_perm = body
        .get("permission_mode")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_ascii_lowercase());
    if let Some(ref pm) = requested_perm
        && !matches!(pm.as_str(), "ask_before_changes" | "always_ask" | "always_allow")
    {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "permission_mode yalnızca ask_before_changes, always_ask veya always_allow olabilir" })),
        )
            .into_response();
    }
    let entry = {
        let _lock = MCPS_JSON_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut json_items = load_mcps_json_only(&state);
        let existing_perm = json_items
            .iter()
            .find(|it| it.get("name").and_then(|v| v.as_str()).is_some_and(|s| s.eq_ignore_ascii_case(&name)))
            .and_then(|it| it.get("permission_mode").and_then(|v| v.as_str()).map(String::from))
            .unwrap_or_else(|| "ask_before_changes".to_string());
        let perm_mode = requested_perm.unwrap_or(existing_perm);
        json_items.retain(|it| !it.get("name").and_then(|v| v.as_str()).is_some_and(|s| s.eq_ignore_ascii_case(&name)));
        let entry = json!({
            "name": name,
            "command": command,
            "args": args_str,
            "url": url,
            "permission_mode": perm_mode,
            "enable": enable,
            "source": "json"
        });
        json_items.push(entry.clone());
        if let Err(e) = save_mcps_unlocked(&state, &json_items) {
            return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "ok": false, "error": e }))).into_response();
        }
        entry
    };
    let name_for_reset = name.clone();
    let pool_closed = tokio::task::spawn_blocking(move || mcp_client::pool_reset(Some(&name_for_reset)))
        .await
        .unwrap_or(0);
    let mut restarted = false;
    if body.get("restart_agent").and_then(|v| v.as_bool()).unwrap_or(false) {
        let st1 = state.clone();
        let _ = tokio::task::spawn_blocking(move || stop_agent_api(&st1)).await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        let st2 = state.clone();
        let _ = tokio::task::spawn_blocking(move || start_agent_api(&st2)).await;
        restarted = true;
    }
    let merged = load_mcps(&state);
    Json(json!({
        "ok": true,
        "mcp": entry,
        "mcps": merged,
        "pool_closed": pool_closed,
        "agent_restarted": restarted
    }))
    .into_response()
}

pub(super) async fn api_mcps_delete(
    State(state): State<Arc<AppState>>,
    AxumPath(name): AxumPath<String>,
) -> Response {
    let removed_json = {
        let _lock = MCPS_JSON_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut json_items = load_mcps_json_only(&state);
        let before = json_items.len();
        json_items.retain(|it| !it.get("name").and_then(|v| v.as_str()).is_some_and(|s| s.eq_ignore_ascii_case(&name)));
        let removed = json_items.len() != before;
        if removed {
            let _ = save_mcps_unlocked(&state, &json_items);
        }
        removed
    };
    let reg = McpRegistryStore::new(&state.paths.data_dir);
    let mut removed_db = reg.delete(&name).unwrap_or(false);
    if !removed_db
        && let Some(exact) = reg
            .list()
            .into_iter()
            .find_map(|m| {
                let n = m.get("name")?.as_str()?;
                if n.eq_ignore_ascii_case(&name) { Some(n.to_string()) } else { None }
            })
    {
        removed_db = reg.delete(&exact).unwrap_or(false);
    }
    if !removed_json && !removed_db {
        return (StatusCode::NOT_FOUND, Json(json!({ "ok": false, "error": "MCP bulunamadı" }))).into_response();
    }
    let name_for_reset = name.clone();
    let _ = tokio::task::spawn_blocking(move || mcp_client::pool_reset(Some(&name_for_reset))).await;
    let items = load_mcps(&state);
    Json(json!({ "ok": true, "deleted": name, "mcps": items })).into_response()
}

pub(super) async fn api_agent_control(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Json<Value> {
    let action = body.get("action").and_then(|v| v.as_str()).unwrap_or("start");
    match action {
        "start" => {
            let st = state.clone();
            let res = tokio::task::spawn_blocking(move || start_agent_api(&st))
                .await
                .unwrap_or_else(|e| json!({ "ok": false, "error": e.to_string() }));
            Json(res)
        }
        "stop" => {
            let st = state.clone();
            let res = tokio::task::spawn_blocking(move || stop_agent_api(&st))
                .await
                .unwrap_or_else(|e| json!({ "ok": false, "error": e.to_string() }));
            Json(res)
        }
        "restart" => {
            let st1 = state.clone();
            let _ = tokio::task::spawn_blocking(move || stop_agent_api(&st1)).await;
            tokio::time::sleep(Duration::from_millis(300)).await;
            let st2 = state.clone();
            let res = tokio::task::spawn_blocking(move || start_agent_api(&st2))
                .await
                .unwrap_or_else(|e| json!({ "ok": false, "error": e.to_string() }));
            Json(res)
        }
        "health_check" => {
            let p = &state.paths;
            let (active_model, agent_name, ctx) = read_active_model_from_yaml(&p.qwen_yaml);
            let lines = [
                "=== Minus Sağlık Kontrolü ===".to_string(),
                format!("Kök: {}", p.root.display()),
                format!("Aktif Model: {} (ajan: {}, ctx: {})", active_model, agent_name, ctx),
                format!("Strata ({}): {}", p.strata_port, if port_open(p.strata_port) { "AÇIK" } else { "KAPALI" }),
                format!("llama-server ({}): {}", p.llama_port, if port_open(p.llama_port) { "AÇIK" } else { "KAPALI" }),
                format!("docker-agent ({}): {}", p.agent_api_port, if port_open(p.agent_api_port) { "AÇIK" } else { "KAPALI (yerleşik Rust kullanılıyor)" }),
                format!("session_db: {} ({})", p.session_db.exists(), p.session_db.display()),
                format!("memory_db: {} ({})", p.memory_db.exists(), p.memory_db.display()),
                format!("arac_index_db: {} ({})", p.arac_index_db.exists(), p.arac_index_db.display()),
                format!("modeller_ini: {}", p.modeller_ini.exists()),
                format!("kurallar_md: {}", p.kurallar_md.exists()),
                format!("skills_dir: {}", p.skills_dir.is_dir()),
                format!("notes_dir: {}", p.notes_dir.is_dir()),
            ];
            Json(json!({ "ok": true, "output": lines.join("\n") }))
        }
        _ => Json(json!({ "ok": false, "error": format!("Bilinmeyen action: {action}") })),
    }
}

pub(super) fn parse_qwen_yaml_summary(raw: &str) -> Value {
    let mut models = serde_json::Map::new();
    let mut toolsets = serde_json::Map::new();
    let mut runtime = serde_json::Map::new();
    let mut agents = serde_json::Map::new();

    let mut top_section = String::new();
    let mut sub_section = String::new();
    let mut in_use_toolsets = false;
    let mut current_agent_toolsets: Vec<String> = Vec::new();

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        if indent == 0 {
            if in_use_toolsets && !sub_section.is_empty() {
                if let Some(a) = agents.get_mut(&sub_section).and_then(|v| v.as_object_mut()) {
                    a.insert("use_toolsets".into(), json!(current_agent_toolsets));
                }
                current_agent_toolsets.clear();
                in_use_toolsets = false;
            }
            if let Some(key) = trimmed.strip_suffix(':') {
                top_section = key.trim().to_string();
                sub_section.clear();
            }
            continue;
        }
        if indent == 2 {
            if in_use_toolsets && !sub_section.is_empty() {
                if let Some(a) = agents.get_mut(&sub_section).and_then(|v| v.as_object_mut()) {
                    a.insert("use_toolsets".into(), json!(current_agent_toolsets));
                }
                current_agent_toolsets.clear();
                in_use_toolsets = false;
            }
            match top_section.as_str() {
                "models" => {
                    if let Some(k) = trimmed.strip_suffix(':') {
                        models.insert(k.trim().to_string(), json!({}));
                    }
                }
                "toolsets" => {
                    if let Some(k) = trimmed.strip_suffix(':') {
                        toolsets.insert(k.trim().to_string(), json!({}));
                    }
                }
                "runtime" => {
                    if let Some((k, v)) = trimmed.split_once(':') {
                        runtime.insert(k.trim().to_string(), json!(v.trim().trim_matches('\'')));
                    }
                }
                "agents" => {
                    if let Some(k) = trimmed.strip_suffix(':') {
                        sub_section = k.trim().to_string();
                        agents.entry(sub_section.clone()).or_insert_with(|| json!({}));
                    }
                }
                _ => {}
            }
            continue;
        }
        if top_section == "agents" && !sub_section.is_empty() {
            if indent == 4 {
                if in_use_toolsets && !trimmed.starts_with('-') {
                    if let Some(a) = agents.get_mut(&sub_section).and_then(|v| v.as_object_mut()) {
                        a.insert("use_toolsets".into(), json!(current_agent_toolsets));
                    }
                    current_agent_toolsets.clear();
                    in_use_toolsets = false;
                }
                if trimmed == "use_toolsets:" {
                    in_use_toolsets = true;
                    continue;
                }
                if let Some((k, v)) = trimmed.split_once(':') {
                    let key = k.trim();
                    let val = v.trim().trim_matches('\'').trim_matches('"');
                    let parsed = match key {
                        "max_iterations" | "max_consecutive_tool_calls" | "max_tool_result_tokens" => {
                            val.parse::<i64>().map(|n| json!(n)).unwrap_or_else(|_| json!(val))
                        }
                        "skills" => json!(val == "true"),
                        "model" => json!(val),
                        _ => continue,
                    };
                    if let Some(a) = agents.get_mut(&sub_section).and_then(|v| v.as_object_mut()) {
                        a.insert(key.to_string(), parsed);
                    }
                }
            } else if in_use_toolsets && trimmed.starts_with('-') {
                let item = trimmed.trim_start_matches('-').trim().trim_matches('\'').to_string();
                if !item.is_empty() {
                    current_agent_toolsets.push(item);
                }
            }
        }
    }
    if in_use_toolsets && !sub_section.is_empty()
        && let Some(a) = agents.get_mut(&sub_section).and_then(|v| v.as_object_mut()) {
            a.insert("use_toolsets".into(), json!(current_agent_toolsets));
        }

    json!({
        "models": models,
        "toolsets": toolsets,
        "runtime": runtime,
        "agents": agents
    })
}

pub(super) async fn api_get_config(State(state): State<Arc<AppState>>) -> Json<Value> {
    let res = tokio::task::spawn_blocking(move || {
        let yaml_raw = fs::read_to_string(&state.paths.qwen_yaml).unwrap_or_default();
        let yaml = parse_qwen_yaml_summary(&yaml_raw);
        json!({
            "yaml": yaml,
            "yaml_raw": yaml_raw,
            "kurallar": fs::read_to_string(&state.paths.kurallar_md).unwrap_or_default(),
            "tarayici_ayar": fs::read_to_string(&state.paths.tarayici_json).unwrap_or_else(|_| "{}".into())
        })
    })
    .await
    .unwrap_or_else(|_| json!({}));
    Json(res)
}

fn validate_qwen_yaml(raw: &str) -> Result<(), String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("YAML içeriği boş olamaz.".to_string());
    }
    let mut has_mapping = false;
    for (idx, line) in raw.lines().enumerate() {
        let leading: String = line.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        if leading.contains('\t') {
            return Err(format!("Satır {}: YAML girintilemesinde sekme (tab) kullanılamaz.", idx + 1));
        }
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') || t.starts_with("---") || t == "..." {
            continue;
        }
        if t.starts_with('-') {
            continue;
        }
        if !t.contains(':') {
            return Err(format!("Satır {}: geçerli YAML anahtar:değer sözdizimi bulunamadı.", idx + 1));
        }
        has_mapping = true;
    }
    if !has_mapping {
        return Err("Geçerli bir YAML anahtar:değer tanımı bulunamadı.".to_string());
    }
    Ok(())
}

pub(super) async fn api_post_config(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Response {
    let mut playwright_reset = false;
    if let Some(t_raw) = body.get("tarayici_ayar").and_then(|v| v.as_str()) {
        if let Err(e) = serde_json::from_str::<Value>(t_raw) {
            return (StatusCode::BAD_REQUEST, Json(json!({ "error": format!("Geçersiz JSON: {e}") }))).into_response();
        }
        if let Err(e) = fs::write(&state.paths.tarayici_json, t_raw) {
            return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e.to_string() }))).into_response();
        }
        let _ = tokio::task::spawn_blocking(|| mcp_client::pool_reset(Some("playwright"))).await;
        playwright_reset = true;
    }
    if let Some(y_raw) = body.get("yaml_raw").and_then(|v| v.as_str()) {
        if let Err(e) = validate_qwen_yaml(y_raw) {
            return (StatusCode::BAD_REQUEST, Json(json!({ "error": format!("Geçersiz YAML: {e}") }))).into_response();
        }
        if let Err(e) = fs::write(&state.paths.qwen_yaml, y_raw) {
            return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e.to_string() }))).into_response();
        }
    }
    if let Some(k_raw) = body.get("kurallar").and_then(|v| v.as_str()) {
        if let Err(e) = fs::write(&state.paths.kurallar_md, k_raw) {
            return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e.to_string() }))).into_response();
        }
        crate::server::chat::clear_all_session_prefix_caches();
    }
    let mut restarted = false;
    if body.get("restart_agent").and_then(|v| v.as_bool()).unwrap_or(false)
        && port_open(state.paths.agent_api_port)
    {
        let st1 = state.clone();
        let _ = tokio::task::spawn_blocking(move || stop_agent_api(&st1)).await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        let st2 = state.clone();
        let _ = tokio::task::spawn_blocking(move || start_agent_api(&st2)).await;
        restarted = true;
    }
    Json(json!({
        "ok": true,
        "agent_restarted": restarted,
        "playwright_reset": playwright_reset
    })).into_response()
}

pub(super) async fn api_tools(
    State(state): State<Arc<AppState>>,
    Query(q): Query<HashMap<String, String>>,
) -> Json<Value> {
    let ns_filter = q.get("ns").cloned().unwrap_or_default();
    let search = q.get("q").cloned().unwrap_or_default();
    let db = state.paths.arac_index_db.clone();
    let root = state.paths.root.clone();
    let res = tokio::task::spawn_blocking(move || {
        search_tools_with_root(&db, Some(&root), &ns_filter, &search)
    })
    .await
    .unwrap_or_else(|_| json!({ "tools": [], "namespaces": [] }));
    Json(res)
}


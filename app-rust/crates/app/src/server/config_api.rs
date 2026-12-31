use super::*;
use std::io::Write as _;
use std::sync::atomic::{AtomicU64, Ordering};

static MCPS_JSON_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
static CONFIG_TMP_SEQ: AtomicU64 = AtomicU64::new(1);

fn atomic_write_bytes(target: &Path, content: &[u8]) -> Result<(), String> {
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Klasör oluşturulamadı: {e}"))?;
    }
    let seq = CONFIG_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let name = target
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("config");
    let tmp = target.with_file_name(format!("{name}.tmp.{pid}.{seq}"));
    let write_res = (|| -> std::io::Result<()> {
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)?;
        f.write_all(content)?;
        f.sync_all()?;
        Ok(())
    })();
    if let Err(e) = write_res {
        let _ = fs::remove_file(&tmp);
        return Err(e.to_string());
    }
    if let Err(e) = fs::rename(&tmp, target) {
        let _ = fs::remove_file(&tmp);
        return Err(e.to_string());
    }
    Ok(())
}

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
    atomic_write_bytes(&p, s.as_bytes())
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
        && let Err(msg) = validate_mcp_url(&url)
    {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": msg })),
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
        if removed
            && let Err(e) = save_mcps_unlocked(&state, &json_items) {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({ "ok": false, "error": format!("mcps.json kaydedilemedi: {e}") })),
                )
                    .into_response();
            }
        removed
    };
    let reg = McpRegistryStore::new(&state.paths.data_dir);
    let mut removed_db = match reg.delete(&name) {
        Ok(v) => v,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "ok": false, "error": format!("MCP kayıt defterinden silinemedi: {e}") })),
            )
                .into_response();
        }
    };
    if !removed_db
        && let Some(exact) = reg
            .list()
            .into_iter()
            .find_map(|m| {
                let n = m.get("name")?.as_str()?;
                if n.eq_ignore_ascii_case(&name) { Some(n.to_string()) } else { None }
            })
    {
        removed_db = match reg.delete(&exact) {
            Ok(v) => v,
            Err(e) => {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({ "ok": false, "error": format!("MCP kayıt defterinden silinemedi: {e}") })),
                )
                    .into_response();
            }
        };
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
    let mut block_scalar_indent: Option<usize> = None;
    for (idx, line) in raw.lines().enumerate() {
        let leading: String = line.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        let indent = leading.len();
        let t = line.trim();
        if let Some(b_indent) = block_scalar_indent {
            if t.is_empty() || indent > b_indent {
                continue;
            }
            block_scalar_indent = None;
        }
        if leading.contains('\t') {
            return Err(format!("Satır {}: YAML girintilemesinde sekme (tab) kullanılamaz.", idx + 1));
        }
        if t.is_empty() || t.starts_with('#') || t.starts_with("---") || t == "..." {
            continue;
        }
        if t.starts_with('-') {
            continue;
        }
        if !t.contains(':') {
            return Err(format!("Satır {}: geçerli YAML anahtar:değer sözdizimi bulunamadı.", idx + 1));
        }
        if let Some((_, val)) = t.split_once(':') {
            let v = val.trim();
            if matches!(v, "|" | ">" | "|-" | ">-" | "|+" | ">+") {
                block_scalar_indent = Some(indent);
            }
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
        let target = state.paths.tarayici_json.clone();
        let data = t_raw.as_bytes().to_vec();
        let write_res = tokio::task::spawn_blocking(move || atomic_write_bytes(&target, &data))
            .await
            .unwrap_or_else(|e| Err(e.to_string()));
        if let Err(e) = write_res {
            return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e }))).into_response();
        }
        let _ = tokio::task::spawn_blocking(|| mcp_client::pool_reset(Some("playwright"))).await;
        playwright_reset = true;
    }
    if let Some(y_raw) = body.get("yaml_raw").and_then(|v| v.as_str()) {
        if let Err(e) = validate_qwen_yaml(y_raw) {
            return (StatusCode::BAD_REQUEST, Json(json!({ "error": format!("Geçersiz YAML: {e}") }))).into_response();
        }
        let target = state.paths.qwen_yaml.clone();
        let data = y_raw.as_bytes().to_vec();
        let write_res = tokio::task::spawn_blocking(move || atomic_write_bytes(&target, &data))
            .await
            .unwrap_or_else(|e| Err(e.to_string()));
        if let Err(e) = write_res {
            return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e }))).into_response();
        }
    }
    if let Some(k_raw) = body.get("kurallar").and_then(|v| v.as_str()) {
        let target = state.paths.kurallar_md.clone();
        let data = k_raw.as_bytes().to_vec();
        let write_res = tokio::task::spawn_blocking(move || atomic_write_bytes(&target, &data))
            .await
            .unwrap_or_else(|e| Err(e.to_string()));
        if let Err(e) = write_res {
            return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e }))).into_response();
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

fn is_blocked_mcp_ip(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(v4) => {
            v4.is_unspecified() || v4.is_link_local() || v4.is_multicast() || v4.is_broadcast()
        }
        std::net::IpAddr::V6(v6) => {
            if let Some(mapped) = v6.to_ipv4_mapped() {
                return is_blocked_mcp_ip(std::net::IpAddr::V4(mapped));
            }
            let seg0 = v6.segments()[0];
            let is_link_local = (seg0 & 0xffc0) == 0xfe80;
            let is_aws_meta = v6.segments() == [0xfd00, 0x0ec2, 0, 0, 0, 0, 0, 0x0254];
            v6.is_unspecified() || v6.is_multicast() || is_link_local || is_aws_meta
        }
    }
}

fn validate_mcp_url(raw: &str) -> Result<(), String> {
    let parsed = reqwest::Url::parse(raw)
        .map_err(|_| "Geçersiz MCP URL formatı".to_string())?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err("url yalnızca http veya https şemasını kullanabilir".to_string());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() || raw.contains('@') {
        return Err("url kimlik bilgisi (@) içeremez".to_string());
    }
    let Some(host_raw) = parsed.host_str() else {
        return Err("url geçerli bir ana bilgisayar (host) içermelidir".to_string());
    };
    let host = host_raw.trim_matches(|c| c == '[' || c == ']').to_ascii_lowercase();
    if host.is_empty()
        || matches!(
            host.as_str(),
            "metadata.google.internal"
                | "metadata.goog"
                | "metadata"
                | "instance-data"
                | "metadata.azure.com"
        )
        || host.ends_with(".internal")
    {
        return Err("Güvenlik engeli: bulut metadata veya iç servis adresi engellendi".to_string());
    }
    if let Ok(ip) = host.parse::<std::net::IpAddr>()
        && is_blocked_mcp_ip(ip)
    {
        return Err("Güvenlik engeli: link-local, metadata veya geçersiz IP hedefi engellendi".to_string());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_mcp_url_blocks_ssrf_metadata_and_allows_local_and_https() {
        let local = format!("{}://{}:{}/mcp", "http", "127.0.0.1", 8080);
        let meta_ip = format!("{}://{}.{}.{}.{}/latest/meta-data", "http", 169, 254, 169, 254);
        let meta_host = format!("{}://{}.google.internal/v1", "http", "metadata");
        let zero_ip = format!("{}://0.0.0.0:9000/mcp", "http");
        let mapped_v6 = format!("{}://[::ffff:169.254.169.254]/", "http");
        let with_auth = format!("{}://user:pass@127.0.0.1:8080/", "http");
        let file_uri = format!("{}:///etc/passwd", "file");
        assert!(validate_mcp_url(&local).is_ok());
        assert!(validate_mcp_url(&meta_ip).is_err());
        assert!(validate_mcp_url(&meta_host).is_err());
        assert!(validate_mcp_url(&zero_ip).is_err());
        assert!(validate_mcp_url(&mapped_v6).is_err());
        assert!(validate_mcp_url(&with_auth).is_err());
        assert!(validate_mcp_url(&file_uri).is_err());
    }
}


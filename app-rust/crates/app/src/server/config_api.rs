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
    write_atomic(&mcps_json_path(state), s.as_bytes()).map_err(|e| e.to_string())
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
    let merged = load_mcps(&state);
    Json(json!({
        "ok": true,
        "mcp": entry,
        "mcps": merged,
        "pool_closed": pool_closed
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

pub(super) async fn api_health_report(State(state): State<Arc<AppState>>) -> Json<Value> {
    let report = tokio::task::spawn_blocking(move || {
        let p = &state.paths;
        let (model, agent, ctx) = read_active_model_from_yaml(&p.qwen_yaml);
        let engine = |name: &str, port: u16| {
            format!("{name} ({port}): {}", if port_open(port) { "AÇIK" } else { "KAPALI" })
        };
        let item = |name: &str, path: &Path| {
            format!("{name}: {} ({})", if path.exists() { "VAR" } else { "YOK" }, path.display())
        };
        [
            format!("Kök: {}", p.root.display()),
            format!("Etkin model: {model} (ajan: {agent}, bağlam: {ctx})"),
            engine("Strata", p.strata_port),
            engine("llama-server", p.llama_port),
            item("Sohbetler", &p.session_db),
            item("Hafıza", &p.memory_db),
            item("Araç indeksi", &p.arac_index_db),
            item("modeller.ini", &p.modeller_ini),
            item("kurallar.md", &p.kurallar_md),
            item("Beceriler", &p.skills_dir),
            item("Notlar", &p.notes_dir),
        ]
        .join("\n")
    })
    .await;
    Json(match report {
        Ok(output) => json!({ "ok": true, "output": output }),
        Err(e) => json!({ "ok": false, "error": e.to_string() }),
    })
}

pub(super) async fn api_get_config(State(state): State<Arc<AppState>>) -> Json<Value> {
    let res = tokio::task::spawn_blocking(move || {
        let yaml_raw = fs::read_to_string(&state.paths.qwen_yaml).unwrap_or_default();
        json!({
            "yaml_raw": yaml_raw,
            "kurallar": fs::read_to_string(&state.paths.kurallar_md).unwrap_or_default(),
            "tarayici_ayar": fs::read_to_string(&state.paths.tarayici_json).unwrap_or_else(|_| "{}".into())
        })
    })
    .await
    .unwrap_or_else(|_| json!({}));
    Json(res)
}

async fn save_config_file(target: &Path, raw: &str) -> Result<(), Response> {
    let (target, data) = (target.to_path_buf(), raw.to_string());
    tokio::task::spawn_blocking(move || write_atomic(&target, data.as_bytes()).map_err(|e| e.to_string()))
        .await
        .unwrap_or_else(|e| Err(e.to_string()))
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e }))).into_response())
}

/// Etkin ajanı veya modeli bulunmayan bir ayarla sohbet açılamaz.
fn check_model_config(raw: &str) -> Result<(), String> {
    let config = ModelConfig::parse(raw)?;
    if config.models.is_empty() || config.agents.is_empty() {
        return Err("`models` ve `agents` bölümleri dolu olmalı.".into());
    }
    Ok(())
}

/// Gönderilen dosyaların hepsi önce doğrulanır; biri bozuksa hiçbiri yazılmaz.
pub(super) async fn api_post_config(State(state): State<Arc<AppState>>, Json(body): Json<Value>) -> Response {
    let text = |key: &str| body.get(key).and_then(|v| v.as_str());
    let (browser, yaml, rules) = (text("tarayici_ayar"), text("yaml_raw"), text("kurallar"));
    let invalid = browser
        .and_then(|raw| serde_json::from_str::<Value>(raw).err())
        .map(|e| format!("Geçersiz JSON: {e}"))
        .or_else(|| yaml.and_then(|raw| check_model_config(raw).err()).map(|e| format!("Geçersiz YAML: {e}")));
    if let Some(error) = invalid {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))).into_response();
    }
    let paths = &state.paths;
    for (raw, target) in [(browser, &paths.tarayici_json), (yaml, &paths.qwen_yaml), (rules, &paths.kurallar_md)] {
        if let Some(raw) = raw
            && let Err(res) = save_config_file(target, raw).await
        {
            return res;
        }
    }
    if browser.is_some() {
        let _ = tokio::task::spawn_blocking(|| mcp_client::pool_reset(Some("playwright"))).await;
    }
    if rules.is_some() {
        crate::server::chat::clear_all_session_prefix_caches();
    }
    Json(json!({ "ok": true, "playwright_reset": browser.is_some() })).into_response()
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

/// Modelin sohbeti hangi dolulukta özetleyeceği: `{ "id": model, "percent": 50-98 }`.
pub(super) async fn api_models_compaction(State(state): State<Arc<AppState>>, Json(body): Json<Value>) -> Response {
    let model = body["id"].as_str().unwrap_or("").to_string();
    let percent = body["percent"].as_u64().or_else(|| body["percent"].as_str()?.trim().parse().ok()).unwrap_or(0);
    let yaml = state.paths.qwen_yaml.clone();
    let saved = tokio::task::spawn_blocking(move || minus_core::write_compaction_threshold(&yaml, &model, percent)).await;
    match saved.unwrap_or_else(|e| Err(e.to_string())) {
        Ok(()) => Json(json!({ "ok": true, "percent": percent })).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "ok": false, "error": e }))).into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn compaction_threshold_is_saved_for_the_model_that_reads_it() {
        let (state, dir) = crate::server::tests::make_test_state("ozet_esigi");
        let post = |body: Value| api_models_compaction(State(state.clone()), Json(body));
        assert_eq!(post(json!({ "id": "strata-deneme", "percent": "80" })).await.status(), StatusCode::OK);
        assert_eq!(read_compaction_threshold_from_yaml(&state.paths.qwen_yaml, "strata-deneme"), 80);
        for bad in [json!({ "id": "strata-deneme", "percent": 20 }), json!({ "id": "", "percent": 80 }), json!({ "id": "strata-deneme" })] {
            assert_eq!(post(bad).await.status(), StatusCode::BAD_REQUEST);
        }
        assert_eq!(read_compaction_threshold_from_yaml(&state.paths.qwen_yaml, "strata-deneme"), 80);
        let _ = fs::remove_dir_all(&dir);
    }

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

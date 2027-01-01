use super::*;
static MCPS_JSON_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
pub(super) fn mcps_json_path(state: &AppState) -> PathBuf {
    state.paths.data_dir.join("mcps.json")
}

/// `mcps.json` içeriği: kayıt dizisi ya da başka uygulamalardan kopyalanan `{"mcpServers": {ad: kayıt}}`.
struct McpsFile {
    root: Value,
    items: Vec<Value>,
}

const SERVER_KEYS: [&str; 2] = ["mcpServers", "servers"];

/// Okunamayan dosya boş sayılmaz; yoksa sonraki kayıt kullanıcının bütün sunucularını silerdi.
fn read_mcps_file(state: &AppState) -> Result<McpsFile, String> {
    let path = mcps_json_path(state);
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(format!("mcps.json okunamadı: {e}")),
    };
    let text = text.trim_start_matches('\u{feff}').trim();
    let root: Value = if text.is_empty() { json!([]) } else { serde_json::from_str(text).map_err(|e| format!("mcps.json bozuk, düzeltilmeden değiştirilmez: {e}"))? };
    let items = match &root {
        Value::Array(items) => items.clone(),
        _ => SERVER_KEYS.iter().find_map(|k| root.get(*k)?.as_object()).ok_or("mcps.json bir sunucu listesi içermiyor; düzeltilmeden değiştirilmez.")?
            .iter().filter(|(_, cfg)| cfg.is_object()).map(|(name, cfg)| {
                let mut item = cfg.clone();
                item["name"] = json!(name);
                if let Some(off) = item.get("disabled").and_then(Value::as_bool) {
                    item["enable"] = json!(!off);
                }
                item
            }).collect(),
    };
    Ok(McpsFile { root, items })
}

pub(super) fn mcps_json_error(state: &AppState) -> Option<String> {
    read_mcps_file(state).err()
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
            .map(|text| minus_mcp_server::split_cli_tokens(text).unwrap_or_else(|_| text.split_whitespace().map(String::from).collect()))
            .unwrap_or_default()
    }
}

fn is_named(item: &Value, name: &str) -> bool {
    item.get("name").and_then(Value::as_str).is_some_and(|n| n.eq_ignore_ascii_case(name.trim()))
}

pub(super) fn load_mcps(state: &AppState) -> Vec<Value> {
    let mut items = read_mcps_file(state).map(|f| f.items).unwrap_or_else(|e| {
        eprintln!("[minus-mcp] {e}");
        Vec::new()
    });
    items.retain(Value::is_object);
    for it in &mut items {
        if let Some(obj) = it.as_object_mut() {
            obj.entry("source".to_string()).or_insert_with(|| json!("json"));
            obj.entry("permission_mode".to_string()).or_insert_with(|| json!("ask_before_changes"));
        }
    }
    let registered = McpRegistryStore::new(&state.paths.data_dir).list().unwrap_or_else(|e| {
        eprintln!("[minus-mcp] {e}");
        Vec::new()
    });
    for entry in registered {
        if let Some(name) = entry["name"].as_str().filter(|n| !items.iter().any(|x| is_named(x, n))).map(String::from)
            && !name.is_empty()
        {
            items.push(entry);
        }
    }
    items
}

/// Dosyayı bulunduğu biçimde yazar; sunucu listesi dışındaki alanlara dokunmaz.
fn write_mcps_file(state: &AppState, mut file: McpsFile) -> Result<(), String> {
    for obj in file.items.iter_mut().filter_map(Value::as_object_mut) {
        obj.remove("source");
    }
    match SERVER_KEYS.iter().find(|k| file.root.get(**k).is_some_and(Value::is_object)) {
        Some(key) => {
            file.root[*key] = file.items.into_iter().filter_map(|mut item| {
                let obj = item.as_object_mut()?;
                let name = obj.remove("name")?.as_str()?.to_string();
                if obj.contains_key("enable") {
                    obj.remove("disabled");
                }
                Some((name, item))
            }).collect::<Map<String, Value>>().into();
        }
        None => file.root = Value::Array(file.items),
    }
    let text = serde_json::to_string_pretty(&file.root).map_err(|e| e.to_string())?;
    write_atomic(&mcps_json_path(state), text.as_bytes()).map_err(|e| e.to_string())
}

const MASK: &str = "••••••";

/// Değişkenler ve başlıklar anahtar taşır; arayüze değeri değil, yalnızca adı gider. `${AD}` sır değildir.
fn masked(mut items: Vec<Value>) -> Vec<Value> {
    let secrets = items.iter_mut().flat_map(|item| item.as_object_mut().into_iter().flatten()).filter(|(k, _)| *k == "env" || *k == "headers");
    for value in secrets.filter_map(|(_, v)| v.as_object_mut()).flat_map(|m| m.values_mut()) {
        if !value.as_str().is_some_and(|v| v.contains("${")) {
            *value = json!(MASK);
        }
    }
    items
}

/// Gelen `env` / `headers` nesnesi; maskeli gelen değer kayıtlı olanla değiştirilir.
fn merged_secrets(new: &Value, old: Option<&Value>) -> Result<Value, String> {
    let map = new.as_object().ok_or("env ve headers bir nesne olmalı")?;
    let has_control = minus_mcp_server::has_control_chars;
    map.iter().map(|(key, value)| {
        let value = if value == MASK { old.and_then(|o| o.get(key)).ok_or_else(|| format!("'{key}' için değer gerekli"))? } else { value };
        let text = value.as_str().filter(|v| !has_control(v)).ok_or_else(|| format!("'{key}' değeri kontrol karaktersiz bir metin olmalı"))?;
        if key.trim().is_empty() || key.contains('=') || has_control(key) {
            return Err(format!("Geçersiz ad: '{key}'"));
        }
        Ok((key.clone(), json!(text)))
    }).collect::<Result<Map<_, _>, _>>().map(Value::Object)
}

fn mcp_refusal(status: StatusCode, error: impl Into<String>) -> Response {
    (status, Json(json!({ "ok": false, "error": error.into() }))).into_response()
}

pub(super) async fn api_mcps_list(State(state): State<Arc<AppState>>) -> Json<Value> {
    let (mcps, pool, error) = tokio::task::spawn_blocking(move || {
        let counts = tool_catalog::indexed_counts(&state.paths.arac_index_db);
        let mut mcps = masked(load_mcps(&state));
        for m in &mut mcps {
            m["tool_count"] = json!(counts.get(&m["name"].as_str().unwrap_or_default().to_lowercase()).copied().unwrap_or(0));
        }
        (mcps, mcp_client::pool_status(), mcps_json_error(&state))
    })
    .await
    .unwrap_or_default();
    Json(json!({ "ok": true, "mcps": mcps, "pool": pool, "config_error": error }))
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
    let saved = {
        let state = state.clone();
        tokio::task::spawn_blocking(move || save_mcp(&state, &body)).await.unwrap_or_else(|e| Err((StatusCode::INTERNAL_SERVER_ERROR, e.to_string())))
    };
    let entry = match saved {
        Ok(entry) => entry,
        Err((status, error)) => return mcp_refusal(status, error),
    };
    let pool_closed = mcp_call::forget(&state, entry["name"].as_str().unwrap_or_default()).await;
    let mcp = masked(vec![entry]).pop();
    Json(json!({ "ok": true, "mcp": mcp, "mcps": masked(load_mcps(&state)), "pool_closed": pool_closed })).into_response()
}

/// Kaydı ekler ya da günceller. İstekte bulunmayan alanlar (değişkenler, başlıklar, izin) kayıtlı hâliyle kalır.
fn save_mcp(state: &AppState, body: &Value) -> Result<Value, (StatusCode, String)> {
    let bad = |error: &str| (StatusCode::BAD_REQUEST, error.to_string());
    let text = |key: &str| body.get(key).and_then(Value::as_str).unwrap_or("").trim().to_string();
    let (name, command, url) = (text("name"), text("command"), text("url"));
    if !minus_mcp_server::is_valid_mcp_server_name(&name) {
        return Err(bad("Geçersiz MCP sunucu adı (yalnızca harf, rakam, '-', '_' ve '.' kabul edilir)"));
    }
    if command.is_empty() && url.is_empty() {
        return Err(bad("command veya url gerekli"));
    }
    let args = body.get("args").filter(|a| a.is_array()).cloned().unwrap_or_else(|| json!(text("args")));
    let arg_texts: Vec<Option<&str>> = args.as_array().map_or_else(|| vec![args.as_str()], |items| items.iter().map(Value::as_str).collect());
    if arg_texts.iter().any(Option::is_none) {
        return Err(bad("args yalnızca metin içerebilir"));
    }
    if [&command, &url].into_iter().map(String::as_str).chain(arg_texts.into_iter().flatten()).any(minus_mcp_server::has_control_chars) {
        return Err(bad("command, args veya url içinde kontrol karakterine izin verilmez"));
    }
    if !url.is_empty() {
        validate_mcp_url(&url).map_err(|e| bad(&e))?;
    }
    let permission = body.get("permission_mode").and_then(Value::as_str).map(|s| s.trim().to_ascii_lowercase());
    if permission.as_deref().is_some_and(|p| !matches!(p, "ask_before_changes" | "always_ask" | "always_allow")) {
        return Err(bad("permission_mode yalnızca ask_before_changes, always_ask veya always_allow olabilir"));
    }

    let _lock = MCPS_JSON_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut file = read_mcps_file(state).map_err(|e| (StatusCode::CONFLICT, e))?;
    let old = load_mcps(state).into_iter().find(|m| is_named(m, &name));
    if old.is_none() && minus_mcp_server::RESERVED_SERVER_NAMES.iter().any(|r| r.eq_ignore_ascii_case(&name)) {
        return Err(bad(&format!("'{name}' Minus'un kendi araçlarının adıdır; '{name}-mcp' gibi başka bir ad ver")));
    }
    let same = |key: &str, new: &str| old.as_ref().is_some_and(|o| o.get(key).and_then(Value::as_str).unwrap_or("").trim() == new);
    // Başka bir programa ya da adrese geçen kayda eskisinin anahtarları verilmez.
    let mut entry = if same("command", &command) && same("url", &url) { old.clone().unwrap_or_default() } else { json!({}) };
    for key in ["env", "headers"] {
        if let Some(new) = body.get(key) {
            entry[key] = merged_secrets(new, entry.get(key)).map_err(|e| bad(&e))?;
        }
    }
    // Arayüz argümanları tek metin olarak geri yollar; değişmediyse ayrık hâli korunur.
    let shown = |v: &Value| v.as_array().map_or_else(|| v.as_str().unwrap_or("").to_string(), |a| a.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" "));
    let unchanged = !args.is_array() && entry.get("args").or_else(|| entry.get("args_list")).is_some_and(|old| shown(old) == shown(&args));
    if !unchanged {
        entry.as_object_mut().map(|e| e.remove("args_list"));
        entry["args"] = args;
    }
    entry["name"] = json!(name);
    entry["command"] = json!(command);
    entry["url"] = json!(url);
    entry["enable"] = json!(body.get("enable").or_else(|| body.get("enabled")).and_then(Value::as_bool).unwrap_or(true));
    entry.as_object_mut().map(|e| e.remove("enabled"));
    let permission = permission.or_else(|| old.as_ref()?.get("permission_mode")?.as_str().map(String::from));
    entry["permission_mode"] = json!(permission.as_deref().unwrap_or("ask_before_changes"));
    match file.items.iter_mut().find(|m| is_named(m, &name)) {
        Some(slot) => *slot = entry.clone(),
        None => file.items.push(entry.clone()),
    }
    write_mcps_file(state, file).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    entry["source"] = json!("json");
    Ok(entry)
}

pub(super) async fn api_mcps_delete(
    State(state): State<Arc<AppState>>,
    AxumPath(name): AxumPath<String>,
) -> Response {
    let removed = {
        let (state, name) = (state.clone(), name.clone());
        tokio::task::spawn_blocking(move || delete_mcp(&state, &name)).await.unwrap_or_else(|e| Err((StatusCode::INTERNAL_SERVER_ERROR, e.to_string())))
    };
    match removed {
        Ok(true) => {}
        Ok(false) => return mcp_refusal(StatusCode::NOT_FOUND, "MCP bulunamadı"),
        Err((status, error)) => return mcp_refusal(status, error),
    }
    mcp_call::forget(&state, &name).await;
    if let Err(e) = minus_mcp_server::unindex_tools(&state.paths.arac_index_db, &name) {
        eprintln!("[minus-mcp] {name} dizinden çıkarılamadı: {e}");
    }
    Json(json!({ "ok": true, "deleted": name, "mcps": masked(load_mcps(&state)) })).into_response()
}

fn delete_mcp(state: &AppState, name: &str) -> Result<bool, (StatusCode, String)> {
    let failed = |e: String| (StatusCode::INTERNAL_SERVER_ERROR, e);
    let _lock = MCPS_JSON_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut file = read_mcps_file(state).map_err(|e| (StatusCode::CONFLICT, e))?;
    let before = file.items.len();
    file.items.retain(|m| !is_named(m, name));
    let in_file = file.items.len() != before;
    if in_file {
        write_mcps_file(state, file).map_err(|e| failed(format!("mcps.json kaydedilemedi: {e}")))?;
    }
    let in_db = McpRegistryStore::new(&state.paths.data_dir).delete(name).map_err(|e| failed(format!("MCP kayıt defterinden silinemedi: {e}")))?;
    Ok(in_file || in_db)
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
        let _ = tokio::task::spawn_blocking(|| mcp_client::pool_reset(Some("playwright")) + reset_playwright()).await;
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
    let res = tokio::task::spawn_blocking(move || {
        tool_catalog::list_for_ui(&state.paths.arac_index_db, &state.paths.root, &load_mcps(&state), &ns_filter, &search)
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

    async fn add(state: &Arc<AppState>, body: Value) -> (StatusCode, Value) {
        let res = api_mcps_add(State(state.clone()), Json(body)).await;
        let status = res.status();
        (status, serde_json::from_slice(&axum::body::to_bytes(res.into_body(), 1 << 20).await.unwrap()).unwrap())
    }

    fn on_disk(state: &AppState) -> Value {
        serde_json::from_str(&fs::read_to_string(mcps_json_path(state)).unwrap()).unwrap()
    }

    #[tokio::test]
    async fn a_broken_mcps_file_is_never_overwritten() {
        let (state, dir) = crate::server::tests::make_test_state("mcps_bozuk");
        for broken in ["[{\"name\": \"degerli\", \"command\": \"npx\",}]", "\"metin\"", "{\"baska\": 1}"] {
            fs::write(mcps_json_path(&state), broken).unwrap();
            let (status, _) = add(&state, json!({ "name": "yeni", "command": "npx" })).await;
            assert_eq!(status, StatusCode::CONFLICT);
            assert_eq!(api_mcps_delete(State(state.clone()), AxumPath("degerli".into())).await.status(), StatusCode::CONFLICT);
            assert_eq!(fs::read_to_string(mcps_json_path(&state)).unwrap(), broken);
            assert!(api_mcps_list(State(state.clone())).await.0["config_error"].is_string());
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn toggling_a_server_keeps_its_arguments_variables_and_permission() {
        let (state, dir) = crate::server::tests::make_test_state("mcps_ayar");
        let server = json!({ "name": "Git", "command": "npx", "args": ["-y", "C:/iki kelime/x"], "env": { "GIT_TOKEN": "gizli-deger", "YOL": "${HOME}" }, "permission_mode": "always_ask", "aciklama": "not" });
        // PowerShell ile kaydedilen dosya BOM ile başlar.
        fs::write(mcps_json_path(&state), format!("\u{feff}{}", json!([server]))).unwrap();

        let (status, reply) = add(&state, json!({ "name": "git", "command": "npx", "args": "-y C:/iki kelime/x", "url": "", "enable": false })).await;
        assert_eq!(status, StatusCode::OK, "{reply}");
        assert!(!reply.to_string().contains("gizli-deger"), "sır arayüze gitmemeli: {reply}");
        assert_eq!(reply["mcp"]["env"]["YOL"], "${HOME}");
        let saved = on_disk(&state)[0].clone();
        assert_eq!((saved["args"].clone(), saved["env"].clone(), saved["aciklama"].clone()), (server["args"].clone(), server["env"].clone(), json!("not")));
        assert_eq!((saved["permission_mode"].clone(), saved["enable"].clone()), (json!("always_ask"), json!(false)));

        // Maskeli gelen değer eskisini korur, yeni değer yazılır; başka programa geçen kayıt anahtarları almaz.
        add(&state, json!({ "name": "git", "command": "npx", "args": "", "env": { "GIT_TOKEN": MASK, "EK": "1" } })).await;
        assert_eq!(on_disk(&state)[0]["env"], json!({ "GIT_TOKEN": "gizli-deger", "EK": "1" }));
        add(&state, json!({ "name": "git", "command": "baska.exe" })).await;
        assert!(on_disk(&state)[0].get("env").is_none());

        assert_eq!(add(&state, json!({ "name": "memory", "command": "npx" })).await.0, StatusCode::BAD_REQUEST);
        assert_eq!(extract_mcp_args(&json!({ "args": r#"-y "C:\Program Files\x.js" --a"# })), ["-y", r"C:\Program Files\x.js", "--a"]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_file_copied_from_another_client_is_used_and_keeps_its_form() {
        let (state, dir) = crate::server::tests::make_test_state("mcps_nesne");
        let original = json!({ "mcpServers": { "a": { "command": "npx", "args": ["x"] }, "b": { "command": "uvx", "disabled": true } }, "tema": "koyu" });
        fs::write(mcps_json_path(&state), original.to_string()).unwrap();
        let loaded = load_mcps(&state);
        assert_eq!(loaded.iter().map(|m| (m["name"].as_str().unwrap(), mcp_is_enabled(m))).collect::<Vec<_>>(), [("a", true), ("b", false)]);
        add(&state, json!({ "name": "b", "command": "uvx", "enable": true })).await;
        let saved = on_disk(&state);
        assert_eq!((saved["tema"].clone(), saved["mcpServers"]["a"].clone()), (json!("koyu"), original["mcpServers"]["a"].clone()));
        assert!(load_mcps(&state).iter().all(mcp_is_enabled), "{saved}");
        let _ = fs::remove_dir_all(&dir);
    }
}

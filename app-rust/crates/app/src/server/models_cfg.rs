use super::*;
use std::io::Write as _;
use std::sync::atomic::{AtomicU64, Ordering};

static ENGINE_LIFECYCLE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
static CFG_TMP_SEQ: AtomicU64 = AtomicU64::new(1);

fn unique_tmp_path(target: &Path, suffix: &str) -> PathBuf {
    let seq = CFG_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let name = target
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("file");
    target.with_file_name(format!("{name}.{suffix}.{pid}.{seq}.tmp"))
}

fn atomic_write_with_bak(target: &Path, content: &[u8], make_bak: bool) -> Result<(), String> {
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Klasör oluşturulamadı: {e}"))?;
    }
    if make_bak && target.exists() {
        let bak = target.with_extension(
            target
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| format!("{e}.bak"))
                .unwrap_or_else(|| "bak".to_string()),
        );
        let _ = fs::copy(target, &bak);
    }
    let tmp = unique_tmp_path(target, "cfg");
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
        return Err(format!("Geçici dosya yazılamadı: {e}"));
    }
    if let Err(e) = fs::rename(&tmp, target) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("Atomik yeniden adlandırma başarısız: {e}"));
    }
    Ok(())
}

fn validate_raw_ini(raw: &str) -> Result<BTreeMap<String, BTreeMap<String, String>>, String> {
    if raw.contains('\0') {
        return Err("INI içeriğinde NUL karakteri kullanılamaz.".to_string());
    }
    if raw.trim().is_empty() {
        return Err("INI içeriği boş olamaz.".to_string());
    }
    let mut in_section = false;
    for (idx, line) in raw.lines().enumerate() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') || t.starts_with(';') {
            continue;
        }
        if t.starts_with('[') {
            if !t.ends_with(']') || t.len() <= 2 {
                return Err(format!("Satır {}: geçersiz INI bölüm başlığı.", idx + 1));
            }
            in_section = true;
            continue;
        }
        if !in_section {
            return Err(format!("Satır {}: bölüm başlığı dışında anahtar=değer tanımı.", idx + 1));
        }
        if !t.contains('=') {
            return Err(format!("Satır {}: '=' içeren anahtar=değer bekleniyor.", idx + 1));
        }
    }
    let parsed = parse_ini_sections(raw);
    if parsed.is_empty() {
        return Err("Geçerli bir INI bölümü bulunamadı.".to_string());
    }
    Ok(parsed)
}

fn sanitize_yaml_scalar(s: &str) -> String {
    s.chars()
        .filter(|&c| c != '\r' && c != '\n' && c != '\0')
        .collect::<String>()
        .trim()
        .to_string()
}

fn validate_model_path_with_roots(
    raw: &str,
    allowed_roots: &[PathBuf],
    allow_dir: bool,
) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    let canon = fs::canonicalize(trimmed)
        .map_err(|e| format!("Model/mmproj yolu doğrulanamadı ({trimmed}): {e}"))?;
    if crate::server::tools_fs::is_protected_windows_path(&canon) {
        return Err("Korumalı sistem dizini model yolu olarak kullanılamaz.".to_string());
    }
    if canon.is_dir() {
        if !allow_dir {
            return Err("mmproj yolu bir dosya olmalıdır.".to_string());
        }
    } else if canon.is_file() {
        let ext = canon
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        if !matches!(ext.as_str(), "gguf" | "strata" | "safetensors" | "bin") {
            return Err(format!("İzin verilmeyen model dosya uzantısı: .{ext}"));
        }
    } else {
        return Err("Model/mmproj yolu geçerli bir dosya veya model klasörü olmalıdır.".to_string());
    }
    if !allowed_roots.is_empty() && !allowed_roots.iter().any(|r| canon.starts_with(r)) {
        return Err("Model/mmproj yolu izin verilen kök dizinlerin dışında.".to_string());
    }
    Ok(canon.to_string_lossy().to_string())
}

fn collect_allowed_model_roots(state: &AppState) -> Vec<PathBuf> {
    let mut allowed_roots: Vec<PathBuf> = Vec::new();
    let mut push_canon = |p: &std::path::Path| {
        if let Ok(c) = fs::canonicalize(p)
            && !allowed_roots.iter().any(|r| r == &c)
        {
            allowed_roots.push(c);
        }
    };
    push_canon(&state.paths.root);
    push_canon(&state.paths.data_dir);
    push_canon(&find_hf_hub_dir());
    if let Ok(home) = std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")) {
        let h = PathBuf::from(&home);
        push_canon(&h.join(".strata"));
        push_canon(&h.join(".cache").join("huggingface"));
        push_canon(&h.join("AppData").join("Local").join("Programs").join("Strata"));
    }
    // Kullanıcı tarafından kaydedilmiş Strata profillerinin model klasörlerini ve modeller.ini köklerini ekle
    for cfg in list_strata_native_configs() {
        if let Some(mp) = cfg.get("model_path").and_then(|v| v.as_str()) {
            let p = PathBuf::from(mp);
            if p.is_dir() {
                push_canon(&p);
            } else if let Some(parent) = p.parent() {
                push_canon(parent);
            }
        }
    }
    if let Ok(ini_raw) = fs::read_to_string(&state.paths.modeller_ini) {
        for sec in parse_ini_sections(&ini_raw).values() {
            for key in ["model", "mmproj"] {
                if let Some(val) = sec.get(key) {
                    let p = PathBuf::from(val.trim());
                    if p.is_dir() {
                        push_canon(&p);
                    } else if let Some(parent) = p.parent() {
                        push_canon(parent);
                    }
                }
            }
        }
    }
    allowed_roots
}

fn validate_model_file_path(raw: &str, state: &AppState, allow_dir: bool) -> Result<String, String> {
    let allowed_roots = collect_allowed_model_roots(state);
    validate_model_path_with_roots(raw, &allowed_roots, allow_dir)
}

fn validate_numeric_model_param(key: &str, val: &str) -> Result<(), String> {
    let v = val.trim();
    if v.is_empty() {
        return Ok(());
    }
    match key {
        "ctx-size" => {
            if v.eq_ignore_ascii_case("auto") || v == "0" {
                return Ok(());
            }
            let n: u64 = v.parse().map_err(|_| format!("{key} tam sayı olmalıdır."))?;
            if !(128..=2_097_152).contains(&n) {
                return Err(format!("{key} 128..=2097152 aralığında olmalıdır."));
            }
        }
        "max_tokens" => {
            if v.eq_ignore_ascii_case("auto") || v == "0" {
                return Ok(());
            }
            let n: u64 = v.parse().map_err(|_| format!("{key} tam sayı olmalıdır."))?;
            if !(1..=1_048_576).contains(&n) {
                return Err(format!("{key} 1..=1048576 aralığında olmalıdır."));
            }
        }
        "n-gpu-layers" => {
            if v.eq_ignore_ascii_case("auto") || v.eq_ignore_ascii_case("all") {
                return Ok(());
            }
            let n: i64 = v.parse().map_err(|_| format!("{key} tam sayı, 'auto' veya 'all' olmalıdır."))?;
            if !(-1..=1000).contains(&n) {
                return Err(format!("{key} -1..=1000 aralığında olmalıdır."));
            }
        }
        "batch-size" | "ubatch-size" => {
            if v.eq_ignore_ascii_case("auto") {
                return Ok(());
            }
            let n: u64 = v.parse().map_err(|_| format!("{key} tam sayı olmalıdır."))?;
            if !(1..=65_536).contains(&n) {
                return Err(format!("{key} 1..=65536 aralığında olmalıdır."));
            }
        }
        "parallel" => {
            if v.eq_ignore_ascii_case("auto") {
                return Ok(());
            }
            let n: u64 = v.parse().map_err(|_| format!("{key} tam sayı olmalıdır."))?;
            if !(1..=64).contains(&n) {
                return Err(format!("{key} 1..=64 aralığında olmalıdır."));
            }
        }
        "temp" => {
            let n: f64 = v.parse().map_err(|_| format!("{key} sayı olmalıdır."))?;
            if !n.is_finite() || !(0.0..=5.0).contains(&n) {
                return Err(format!("{key} 0.0..=5.0 aralığında sonlu bir sayı olmalıdır."));
            }
        }
        "top-p" => {
            let n: f64 = v.parse().map_err(|_| format!("{key} sayı olmalıdır."))?;
            if !n.is_finite() || !(0.0..=1.0).contains(&n) {
                return Err(format!("{key} 0.0..=1.0 aralığında sonlu bir sayı olmalıdır."));
            }
        }
        "top-k" => {
            let n: u64 = v.parse().map_err(|_| format!("{key} tam sayı olmalıdır."))?;
            if n > 10_000 {
                return Err(format!("{key} 0..=10000 aralığında olmalıdır."));
            }
        }
        _ => {}
    }
    Ok(())
}

pub(super) async fn api_models_ini(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Response {
    if let Some(raw) = body.get("raw").and_then(|v| v.as_str()) {
        if let Err(e) = validate_raw_ini(raw) {
            return (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response();
        }
        let ini_path = state.paths.modeller_ini.clone();
        let raw_owned = raw.to_string();
        let write_res = tokio::task::spawn_blocking(move || {
            atomic_write_with_bak(&ini_path, raw_owned.as_bytes(), true)
        })
        .await
        .unwrap_or_else(|e| Err(e.to_string()));
        if let Err(e) = write_res {
            return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e }))).into_response();
        }
    } else if let Some(sec_val) = body.get("sections").and_then(|v| v.as_object()) {
        let validate_ini_token = |label: &str, val: &str, is_header_or_key: bool| -> Result<(), String> {
            if val.contains('\r') || val.contains('\n') || val.contains('\0') {
                return Err(format!("Geçersiz {label}: satır sonu veya NUL içeremez"));
            }
            if is_header_or_key
                && (val.trim().is_empty() || val.contains('[') || val.contains(']') || val.contains('='))
            {
                return Err(format!("Geçersiz {label}: boş veya ayrıştırıcı karakter ([ ] =) içeremez"));
            }
            Ok(())
        };
        let mut sections: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
        for (k, v) in sec_val {
            if let Err(e) = validate_ini_token("bölüm adı", k, true) {
                return (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response();
            }
            let mut inner = BTreeMap::new();
            if let Some(obj) = v.as_object() {
                for (ik, iv) in obj {
                    if let Err(e) = validate_ini_token("anahtar", ik, true) {
                        return (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response();
                    }
                    let val_str = iv.as_str().map(|s| s.to_string()).unwrap_or_else(|| iv.to_string());
                    if let Err(e) = validate_ini_token("değer", &val_str, false) {
                        return (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response();
                    }
                    inner.insert(ik.clone(), val_str);
                }
            }
            sections.insert(k.clone(), inner);
        }
        let ini_path = state.paths.modeller_ini.clone();
        let write_res = tokio::task::spawn_blocking(move || {
            if ini_path.exists() {
                let bak = ini_path.with_extension("ini.bak");
                let _ = fs::copy(&ini_path, &bak);
            }
            write_ini_sections(&ini_path, &sections)
        })
        .await
        .unwrap_or_else(|e| Err(std::io::Error::other(e.to_string())));
        if let Err(e) = write_res {
            return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e.to_string() }))).into_response();
        }
    } else {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "raw veya sections gerekli" }))).into_response();
    }

    let mut restarted = false;
    if body.get("restart_llama").and_then(|v| v.as_bool()).unwrap_or(false) {
        let st = state.clone();
        let res = tokio::task::spawn_blocking(move || {
            let _lock = ENGINE_LIFECYCLE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            let _ = stop_llama_server(&st);
            std::thread::sleep(Duration::from_millis(800));
            start_llama_server(&st)
        })
        .await
        .unwrap_or_else(|e| json!({ "ok": false, "error": e.to_string() }));
        restarted = res.get("ok").and_then(|v| v.as_bool()).unwrap_or(false);
    }
    Json(json!({ "ok": true, "llama_restarted": restarted })).into_response()
}

pub(super) async fn api_models_server(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Json<Value> {
    let action = body.get("action").and_then(|v| v.as_str()).unwrap_or("start");
    match action {
        "start" => {
            let st = state.clone();
            let res = tokio::task::spawn_blocking(move || {
                let _lock = ENGINE_LIFECYCLE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                start_llama_server(&st)
            })
                .await
                .unwrap_or_else(|e| json!({ "ok": false, "error": e.to_string() }));
            Json(res)
        }
        "stop" => {
            let st = state.clone();
            let res = tokio::task::spawn_blocking(move || {
                let _lock = ENGINE_LIFECYCLE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                stop_llama_server(&st)
            })
                .await
                .unwrap_or_else(|e| json!({ "ok": false, "error": e.to_string() }));
            Json(res)
        }
        "restart" => {
            let st = state.clone();
            let res = tokio::task::spawn_blocking(move || {
                let _lock = ENGINE_LIFECYCLE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                let _ = stop_llama_server(&st);
                std::thread::sleep(Duration::from_millis(800));
                start_llama_server(&st)
            })
                .await
                .unwrap_or_else(|e| json!({ "ok": false, "error": e.to_string() }));
            Json(res)
        }
        "load" | "unload" => {
            let model = body.get("model").and_then(|v| v.as_str()).unwrap_or("");
            let mut started_server = false;
            if action == "load" && !port_open(state.paths.llama_port) {
                let st = state.clone();
                let start_res = tokio::task::spawn_blocking(move || {
                    let _lock = ENGINE_LIFECYCLE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                    start_llama_server(&st)
                })
                    .await
                    .unwrap_or_else(|e| json!({ "ok": false, "error": e.to_string() }));
                if !port_open(state.paths.llama_port) {
                    return Json(json!({
                        "ok": false,
                        "started_server": false,
                        "error": start_res.get("error").and_then(|v| v.as_str()).unwrap_or("llama-server başlatılamadı; logs\\llama-server.log dosyasını kontrol et."),
                        "start_result": start_res
                    }));
                }
                started_server = true;
            }
            let res = state
                .http
                .post(format!("{}/models/{action}", state.paths.llama_base()))
                .json(&json!({ "model": model }))
                .timeout(Duration::from_secs(if action == "load" { 120 } else { 30 }))
                .send()
                .await;
            match res {
                Ok(r) => {
                    let ok = r.status().is_success();
                    let data = r.json::<Value>().await.unwrap_or(json!({}));
                    Json(json!({ "ok": ok, "started_server": started_server, "data": data }))
                }
                Err(e) => Json(json!({ "ok": false, "started_server": started_server, "error": e.to_string() })),
            }
        }
        _ => Json(json!({ "ok": false, "error": format!("Bilinmeyen action: {action}") })),
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn update_model_in_yaml(
    yaml_path: &Path,
    model_id: &str,
    activate: bool,
    max_tokens: Option<&str>,
    ctx_size: Option<&str>,
    temp: Option<&str>,
    top_p: Option<&str>,
    top_k: Option<&str>,
    reasoning_effort: Option<&str>,
) -> Result<(), String> {
    let raw = match fs::read_to_string(yaml_path) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(format!("YAML okunamadı: {e}")),
    };
    let clean_model_id = sanitize_yaml_scalar(model_id);
    let max_tokens_clean = max_tokens.map(sanitize_yaml_scalar);
    let ctx_size_clean = ctx_size.map(sanitize_yaml_scalar);
    let temp_clean = temp.map(sanitize_yaml_scalar);
    let top_p_clean = top_p.map(sanitize_yaml_scalar);
    let top_k_clean = top_k.map(sanitize_yaml_scalar);
    let effort_clean = reasoning_effort.map(sanitize_yaml_scalar);

    let mut lines: Vec<String> = raw.lines().map(|l| l.to_string()).collect();
    let mut changed = false;

    // 1. Update fields under models.<model_id> if present (strata-<folder> için klasör eşleşmesi destekli)
    let folder_hint = clean_model_id
        .strip_prefix("strata-")
        .unwrap_or(&clean_model_id)
        .to_ascii_lowercase();
    let mut in_models = false;
    let mut in_target = false;
    for line in &mut lines {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        let indent = line.bytes().take_while(|&b| b == b' ').count();
        if indent == 0 {
            in_models = t == "models:";
            in_target = false;
            continue;
        }
        if in_models && indent == 2 && t.ends_with(':') {
            let sec = t.trim_end_matches(':').trim().to_ascii_lowercase();
            in_target = sec == clean_model_id.to_ascii_lowercase()
                || (clean_model_id.starts_with("strata-") && !folder_hint.is_empty() && sec == folder_hint);
            continue;
        }
        if in_models && in_target && indent >= 4 {
            let prefix = &line[..indent];
            if let Some(v) = max_tokens_clean.as_deref().filter(|s| !s.is_empty())
                && t.starts_with("max_tokens:") {
                    *line = format!("{prefix}max_tokens: {v}");
                    changed = true;
                    continue;
                }
            if let Some(v) = temp_clean.as_deref().filter(|s| !s.is_empty())
                && t.starts_with("temperature:") {
                    *line = format!("{prefix}temperature: {v}");
                    changed = true;
                    continue;
                }
            if let Some(v) = top_p_clean.as_deref().filter(|s| !s.is_empty())
                && t.starts_with("top_p:") {
                    *line = format!("{prefix}top_p: {v}");
                    changed = true;
                    continue;
                }
            if let Some(v) = top_k_clean.as_deref().filter(|s| !s.is_empty())
                && t.starts_with("top_k:") {
                    *line = format!("{prefix}top_k: {v}");
                    changed = true;
                    continue;
                }
            if let Some(v) = ctx_size_clean.as_deref().filter(|s| !s.is_empty())
                && t.starts_with("context_size:") {
                    *line = format!("{prefix}context_size: {v}");
                    changed = true;
                    continue;
                }
            if let Some(v) = effort_clean.as_deref().filter(|s| !s.is_empty()) {
                let low = v.to_ascii_lowercase();
                let thinking_on = !(low == "off" || low == "none");
                if t.starts_with("reasoning_effort:") {
                    *line = format!("{prefix}reasoning_effort: {}", if thinking_on { low.as_str() } else { "off" });
                    changed = true;
                    continue;
                }
                if t.starts_with("enable_thinking:") {
                    *line = format!("{prefix}enable_thinking: {thinking_on}");
                    changed = true;
                    continue;
                }
                if t.starts_with("preserve_thinking:") {
                    *line = format!("{prefix}preserve_thinking: {thinking_on}");
                    changed = true;
                    continue;
                }
            }
        }
    }

    // 2. If activate == true, update agents.<first_agent>.model
    if activate && !clean_model_id.is_empty() {
        let mut in_agents = false;
        let mut in_first_agent = false;
        for line in &mut lines {
            let t = line.trim();
            if t.is_empty() || t.starts_with('#') {
                continue;
            }
            let indent = line.len() - line.trim_start().len();
            if indent == 0 {
                in_agents = t == "agents:";
                in_first_agent = false;
                continue;
            }
            if in_agents && indent == 2 && t.ends_with(':') {
                in_first_agent = true;
                continue;
            }
            if in_agents && in_first_agent && indent >= 4 && t.starts_with("model:") {
                let prefix = &line[..indent];
                *line = format!("{prefix}model: {clean_model_id}");
                changed = true;
                break;
            }
        }
    }

    if changed {
        let mut out = lines.join("\n");
        if raw.ends_with('\n') {
            out.push('\n');
        }
        atomic_write_with_bak(yaml_path, out.as_bytes(), false)?;
    }
    Ok(())
}

pub(super) async fn api_models_configure(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Response {
    let id = body
        .get("id")
        .or_else(|| body.get("model"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let raw_path = body.get("path").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    let raw_mmproj = body.get("mmproj").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    let activate = body.get("activate").and_then(|v| v.as_bool()).unwrap_or(false);
    let load_vram = body.get("load_vram").and_then(|v| v.as_bool()).unwrap_or(false);
    if activate {
        let _ = minus_agent::cloud::deactivate_all_cloud_providers(&state.paths.data_dir);
    }
    let (active_model, _, _) = read_active_model_from_yaml(&state.paths.qwen_yaml);
    let has_strata_cfg_path = body
        .get("strata_config_path")
        .and_then(|v| v.as_str())
        .is_some_and(|s| !s.trim().is_empty());
    let is_strata_id = id.starts_with("strata-")
        || id.eq_ignore_ascii_case("strata")
        || has_strata_cfg_path
        || (id == active_model && port_open(state.paths.strata_port));
    // Strata / parçalı (sharded) modeller klasör yolu kullanır; mmproj her zaman dosya olmalıdır.
    let path = match validate_model_file_path(&raw_path, &state, true) {
        Ok(p) => p,
        Err(e) => return (StatusCode::BAD_REQUEST, Json(json!({ "ok": false, "error": e }))).into_response(),
    };
    let mmproj = match validate_model_file_path(&raw_mmproj, &state, false) {
        Ok(p) => p,
        Err(e) => return (StatusCode::BAD_REQUEST, Json(json!({ "ok": false, "error": e }))).into_response(),
    };

    let ini_keys = [
        "ctx-size",
        "n-gpu-layers",
        "flash-attn",
        "cache-type-k",
        "cache-type-v",
        "batch-size",
        "ubatch-size",
        "parallel",
        "temp",
        "top-p",
        "top-k",
        "reasoning-effort",
    ];

    let get_str_field = |k: &str| -> Option<String> {
        body.get(k).map(|val| {
            val.as_str()
                .map(|x| x.trim().to_string())
                .unwrap_or_else(|| val.to_string())
        })
    };

    for k in [
        "ctx-size",
        "max_tokens",
        "n-gpu-layers",
        "batch-size",
        "ubatch-size",
        "parallel",
        "temp",
        "top-p",
        "top-k",
    ] {
        if let Some(s) = get_str_field(k)
            && let Err(e) = validate_numeric_model_param(k, &s)
        {
            return (StatusCode::BAD_REQUEST, Json(json!({ "ok": false, "error": e }))).into_response();
        }
    }

    if !id.is_empty() && !is_strata_id {
        let id_low = id.to_ascii_lowercase();
        if id.contains('\r')
            || id.contains('\n')
            || id.contains('\0')
            || id.contains('[')
            || id.contains(']')
            || id.contains('=')
            || id.contains('/')
            || id.contains('\\')
            || matches!(id_low.as_str(), "*" | "global")
        {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "ok": false, "error": "Geçersiz veya ayrılmış model kimliği" })),
            )
                .into_response();
        }
        let ini_raw = fs::read_to_string(&state.paths.modeller_ini).unwrap_or_default();
        let mut sections = parse_ini_sections(&ini_raw);
        let entry = sections.entry(id.clone()).or_default();
        if !path.is_empty() {
            entry.insert("model".to_string(), path);
        }
        if !mmproj.is_empty() {
            entry.insert("mmproj".to_string(), mmproj);
        }
        for k in ini_keys {
            if let Some(s) = get_str_field(k)
                && !s.is_empty() {
                    if s.contains('\r') || s.contains('\n') || s.contains('\0') {
                        return (
                            StatusCode::BAD_REQUEST,
                            Json(json!({ "ok": false, "error": format!("Geçersiz {k} değeri: satır sonu veya NUL içeremez") })),
                        )
                            .into_response();
                    }
                    entry.insert(k.to_string(), s);
                }
        }
        if let Err(e) = write_ini_sections(&state.paths.modeller_ini, &sections) {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "ok": false, "error": format!("modeller.ini yazılamadı: {e}") })),
            )
                .into_response();
        }
    }

    // Sync active model & sampling/token limits into qwen4.yaml
    if !id.is_empty() {
        let max_tok = get_str_field("max_tokens");
        let ctx_sz = get_str_field("ctx-size");
        let temp = get_str_field("temp");
        let top_p = get_str_field("top-p");
        let top_k = get_str_field("top-k");
        let effort = get_str_field("reasoning-effort");
        if let Err(e) = update_model_in_yaml(
            &state.paths.qwen_yaml,
            &id,
            activate,
            max_tok.as_deref(),
            ctx_sz.as_deref(),
            temp.as_deref(),
            top_p.as_deref(),
            top_k.as_deref(),
            effort.as_deref(),
        ) {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "ok": false, "error": e })),
            )
                .into_response();
        }
    }

    let mut started_server = false;
    let mut load_ok = false;
    let mut load_triggered = false;
    let mut load_error: Option<String> = None;

    let mut strata_note: Option<String> = None;
    let mut strata_cfg_updated: Option<Value> = None;
    if !id.is_empty() && is_strata_id {
        let explicit_cfg = if let Some(raw_cfg) = get_str_field("strata_config_path").filter(|s| !s.is_empty()) {
            let p = PathBuf::from(&raw_cfg);
            let Ok(canon) = std::fs::canonicalize(&p) else {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({ "ok": false, "error": "Geçersiz strata_config_path: dosya bulunamadı" })),
                )
                    .into_response();
            };
            let ext_ok = canon
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "toml" | "json" | "yaml" | "yml"));
            let mut allowed_roots = collect_allowed_model_roots(&state);
            if let Ok(home) = std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")) {
                let h = PathBuf::from(&home);
                for extra in [
                    h.join("AppData").join("Local").join("Strata"),
                    h.join("AppData").join("Roaming").join("Strata"),
                ] {
                    if let Ok(c) = std::fs::canonicalize(&extra) {
                        allowed_roots.push(c);
                    }
                }
            }
            let in_allowed = allowed_roots.iter().any(|cr| canon.starts_with(cr));
            if !canon.is_file() || !ext_ok || !in_allowed || crate::server::tools_fs::is_protected_windows_path(&canon) {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({ "ok": false, "error": "Güvenlik engeli: strata_config_path izin verilen Strata/Minus kök dizini dışında" })),
                )
                    .into_response();
            }
            Some(canon)
        } else {
            None
        };
        let resolved_cfg = explicit_cfg.or_else(|| {
            find_strata_config_for_model(&id)
                .and_then(|v| v.get("config_path").and_then(|x| x.as_str()).map(PathBuf::from))
        });

        if let Some(ref cfg_p) = resolved_cfg {
            match minus_agent::strata_mgr::update_strata_native_config(cfg_p, &body) {
                Ok(updated) => {
                    strata_cfg_updated = Some(updated);
                }
                Err(e) => {
                    load_error = Some(e);
                }
            }
        }

        let restart_strata = body
            .get("restart_strata")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        if activate || restart_strata {
            let cfg_str = resolved_cfg.as_ref().map(|p| p.to_string_lossy().to_string());
            let strata_is_up = port_open(state.paths.strata_port);
            let managed = is_strata_managed_by_minus(&state);

            let switching_profile = resolved_cfg
                .as_deref()
                .is_some_and(|p| !minus_agent::strata_mgr::is_active_strata_config(p));

            if !strata_is_up {
                let st_start = state.clone();
                let res = tokio::task::spawn_blocking(move || {
                    let _lock = ENGINE_LIFECYCLE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                    let _ = stop_llama_server(&st_start);
                    start_strata_server(&st_start, cfg_str.as_deref())
                })
                .await
                .unwrap_or_else(|e| json!({ "ok": false, "error": e.to_string() }));
                if res.get("ok").and_then(|v| v.as_bool()).unwrap_or(false) {
                    started_server = true;
                    load_triggered = true;
                    load_ok = true;
                    strata_note = res
                        .get("output")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string())
                        .or_else(|| Some("Strata motoru Minus tarafından başlatıldı.".to_string()));
                } else {
                    load_error = res
                        .get("error")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string())
                        .or_else(|| Some("Strata headless motoru başlatılamadı.".to_string()));
                }
            } else if (restart_strata || (activate && switching_profile)) && managed {
                let st_re = state.clone();
                let res = tokio::task::spawn_blocking(move || {
                    let _lock = ENGINE_LIFECYCLE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                    let _ = stop_llama_server(&st_re);
                    let _ = stop_strata_server(&st_re);
                    std::thread::sleep(Duration::from_millis(500));
                    start_strata_server(&st_re, cfg_str.as_deref())
                })
                .await
                .unwrap_or_else(|e| json!({ "ok": false, "error": e.to_string() }));
                if res.get("ok").and_then(|v| v.as_bool()).unwrap_or(false) {
                    started_server = true;
                    load_triggered = true;
                    load_ok = true;
                    strata_note = Some(if switching_profile && !restart_strata {
                        "Yeni Strata modeline geçildi ve motor Minus tarafından yeniden başlatıldı.".to_string()
                    } else {
                        "Strata ayarları kaydedildi ve motor Minus tarafından yeniden başlatıldı.".to_string()
                    });
                } else {
                    load_error = res.get("error").and_then(|v| v.as_str()).map(|s| s.to_string());
                }
            } else {
                let st_stop = state.clone();
                let _ = tokio::task::spawn_blocking(move || {
                    let _lock = ENGINE_LIFECYCLE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                    stop_llama_server(&st_stop)
                })
                .await;
                load_triggered = true;
                load_ok = true;
                strata_note = Some(if managed {
                    "Strata ayarları kaydedildi. Motor değişikliğinin uygulanması için Strata'yı yeniden başlatabilirsiniz.".to_string()
                } else {
                    "Strata ayarları doğrudan yapılandırmaya kaydedildi (harici Strata yeniden başlatıldığında geçerli olur).".to_string()
                });
            }
        } else if strata_cfg_updated.is_some() {
            strata_note = Some("Strata yapılandırması doğrudan güncellendi.".to_string());
        }
    }

    if (activate || load_vram) && !id.is_empty() && !is_strata_id {
        if !port_open(state.paths.llama_port) {
            let st = state.clone();
            let start_res = tokio::task::spawn_blocking(move || {
                let _lock = ENGINE_LIFECYCLE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                start_llama_server(&st)
            })
                .await
                .unwrap_or_else(|e| json!({ "ok": false, "error": e.to_string() }));
            if port_open(state.paths.llama_port) {
                started_server = true;
            } else {
                load_error = start_res
                    .get("error")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string())
                    .or_else(|| Some("llama-server başlatılamadı; logs\\llama-server.log dosyasını kontrol et.".to_string()));
            }
        }
        if port_open(state.paths.llama_port) {
            load_triggered = true;
            let res = state
                .http
                .post(format!("{}/models/load", state.paths.llama_base()))
                .json(&json!({ "model": id }))
                .timeout(Duration::from_secs(120))
                .send()
                .await;
            match res {
                Ok(r) if r.status().is_success() => {
                    load_ok = true;
                }
                _ => {
                    // Tekli llama-server modunda /models/load başarısızsa sunucuyu yeni modeller.ini ile yeniden başlat
                    let st = state.clone();
                    let restart_res = tokio::task::spawn_blocking(move || {
                        let _lock = ENGINE_LIFECYCLE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                        let _ = stop_llama_server(&st);
                        std::thread::sleep(Duration::from_millis(350));
                        start_llama_server(&st)
                    })
                    .await
                    .unwrap_or_else(|e| json!({ "ok": false, "error": e.to_string() }));
                    if port_open(state.paths.llama_port) {
                        started_server = true;
                        let r2 = state
                            .http
                            .post(format!("{}/models/load", state.paths.llama_base()))
                            .json(&json!({ "model": id }))
                            .timeout(Duration::from_secs(120))
                            .send()
                            .await;
                        match r2 {
                            Ok(r) if r.status().is_success() => load_ok = true,
                            Ok(r) => load_error = Some(format!("HTTP {}", r.status())),
                            Err(e) => load_error = Some(e.to_string()),
                        }
                    } else {
                        load_error = restart_res
                            .get("error")
                            .and_then(|v| v.as_str())
                            .map(|s| s.to_string())
                            .or_else(|| Some("llama-server yeniden başlatılamadı".to_string()));
                    }
                }
            }
        }
    }

    let mut agent_restarted = false;
    if body.get("restart_agent").and_then(|v| v.as_bool()).unwrap_or(false) && load_error.is_none() {
        let st1 = state.clone();
        let _ = tokio::task::spawn_blocking(move || stop_agent_api(&st1)).await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        let st2 = state.clone();
        let res = tokio::task::spawn_blocking(move || start_agent_api(&st2))
            .await
            .unwrap_or_else(|_| json!({ "ok": false }));
        agent_restarted = res.get("ok").and_then(|v| v.as_bool()).unwrap_or(false);
    }

    Json(json!({
        "ok": load_error.is_none(),
        "id": id,
        "activated": activate,
        "started_server": started_server,
        "load_triggered": load_triggered,
        "load_ok": load_ok,
        "load_error": load_error,
        "llama_running": port_open(state.paths.llama_port),
        "strata_running": port_open(state.paths.strata_port),
        "strata_managed": is_strata_managed_by_minus(&state),
        "strata_config": strata_cfg_updated,
        "agent_restarted": agent_restarted,
        "note": strata_note.map(Value::String).unwrap_or(Value::Null),
        "error": load_error
    }))
    .into_response()
}

pub(super) async fn api_strata_server(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Json<Value> {
    let action = body.get("action").and_then(|v| v.as_str()).unwrap_or("start");
    let config_path = body
        .get("config_path")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| {
            let m = body.get("model").and_then(|v| v.as_str()).unwrap_or("");
            if !m.is_empty() {
                find_strata_config_for_model(m)
                    .and_then(|v| v.get("config_path").and_then(|x| x.as_str()).map(|s| s.to_string()))
            } else {
                None
            }
        });

    match action {
        "start" => {
            let st = state.clone();
            let res = tokio::task::spawn_blocking(move || {
                let _lock = ENGINE_LIFECYCLE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                start_strata_server(&st, config_path.as_deref())
            })
                .await
                .unwrap_or_else(|e| json!({ "ok": false, "error": e.to_string() }));
            Json(res)
        }
        "stop" => {
            let st = state.clone();
            let res = tokio::task::spawn_blocking(move || {
                let _lock = ENGINE_LIFECYCLE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                stop_strata_server(&st)
            })
                .await
                .unwrap_or_else(|e| json!({ "ok": false, "error": e.to_string() }));
            Json(res)
        }
        "restart" => {
            let st = state.clone();
            let res = tokio::task::spawn_blocking(move || {
                let _lock = ENGINE_LIFECYCLE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                let stop_res = stop_strata_server(&st);
                if stop_res.get("ok").and_then(|v| v.as_bool()) == Some(false) {
                    return stop_res;
                }
                std::thread::sleep(Duration::from_millis(600));
                start_strata_server(&st, config_path.as_deref())
            })
            .await
            .unwrap_or_else(|e| json!({ "ok": false, "error": e.to_string() }));
            Json(res)
        }
        _ => Json(json!({ "ok": false, "error": format!("Bilinmeyen Strata action: {action}") })),
    }
}

pub(super) async fn api_strata_scan(Json(body): Json<Value>) -> Json<Value> {
    let target = body
        .get("path")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let res = tokio::task::spawn_blocking(move || scan_strata_model_path(&target))
        .await
        .unwrap_or_else(|e| json!({ "ok": false, "error": e.to_string() }));
    Json(res)
}

pub(super) async fn api_strata_adopt(Json(body): Json<Value>) -> Json<Value> {
    let res = tokio::task::spawn_blocking(move || adopt_strata_model_profile(&body))
        .await
        .unwrap_or_else(|e| json!({ "ok": false, "error": e.to_string() }));
    Json(res)
}

pub(super) async fn api_strata_profile_delete(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Response {
    let raw_path = body
        .get("config_path")
        .or_else(|| body.get("path"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if raw_path.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "config_path gerekli." })),
        )
            .into_response();
    }
    let st = state.clone();
    let res = tokio::task::spawn_blocking(move || delete_strata_profile(&st, Path::new(&raw_path)))
        .await
        .unwrap_or_else(|e| Err(e.to_string()));
    match res {
        Ok(val) => Json(val).into_response(),
        Err(err) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": err })),
        )
            .into_response(),
    }
}

fn clean_release_notes(body: &str, release_tag: &str) -> Vec<String> {
    let mut in_comment = false;
    let mut in_tag = false;
    let mut out: Vec<String> = Vec::new();
    let tag_lower = release_tag.trim().trim_start_matches('v').to_ascii_lowercase();
    for raw_line in body.lines() {
        let mut s = raw_line.trim();
        if s.is_empty() {
            continue;
        }
        // HTML yorum bloklarını atla
        if in_comment {
            if s.contains("-->") {
                in_comment = false;
            }
            continue;
        }
        if s.contains("<!--") {
            if !s.contains("-->") {
                in_comment = true;
            }
            continue;
        }
        // HTML etiketlerini satırlar arası koruyarak temizle (<p align="center">, çok satırlı <img ...>, <picture>)
        // Düz metindeki karşılaştırma operatörleri ("x < 5") etiket sanılarak sonraki metni yutmasın.
        let mut stripped = String::with_capacity(s.len());
        let mut chars = s.chars().peekable();
        while let Some(ch) = chars.next() {
            match ch {
                '<' if !in_tag => {
                    let starts_html = chars
                        .peek()
                        .is_some_and(|next| next.is_ascii_alphabetic() || matches!(next, '/' | '!'));
                    if starts_html {
                        in_tag = true;
                    } else {
                        stripped.push(ch);
                    }
                }
                '>' if in_tag => in_tag = false,
                _ if !in_tag => stripped.push(ch),
                _ => {}
            }
        }
        s = stripped.trim();
        if s.is_empty() {
            continue;
        }
        // Ayraç satırlarını atla (---, ***, ___)
        if s.len() >= 3 && s.chars().all(|c| c == '-' || c == '*' || c == '_' || c == ' ') {
            continue;
        }
        // Markdown görsel / rozet satırlarını atla
        if s.starts_with("![") || s.starts_with("[![") {
            continue;
        }
        // Başlık/madde işaretlerini ve inline markdown'ı temizle
        let clean = s
            .trim_start_matches(['#', '-', '*', '>', ' '])
            .replace("**", "")
            .replace('`', "");
        // [metin](url) -> metin
        let mut plain = String::with_capacity(clean.len());
        let mut chars = clean.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '[' {
                let mut label = String::new();
                let mut closed = false;
                for nc in chars.by_ref() {
                    if nc == ']' {
                        closed = true;
                        break;
                    }
                    label.push(nc);
                }
                if closed && chars.peek() == Some(&'(') {
                    chars.next();
                    let mut depth = 1;
                    for nc in chars.by_ref() {
                        if nc == '(' {
                            depth += 1;
                        } else if nc == ')' {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                    }
                    plain.push_str(&label);
                } else {
                    plain.push('[');
                    plain.push_str(&label);
                    if closed {
                        plain.push(']');
                    }
                }
            } else {
                plain.push(c);
            }
        }
        let plain = plain.trim();
        if plain.is_empty() {
            continue;
        }
        // Yalnızca URL olan satırları atla
        if plain.starts_with("http://") || plain.starts_with("https://") {
            continue;
        }
        // Etikette zaten yazan "Strata 0.2.45" gibi salt sürüm başlığını atla
        let lower = plain.to_ascii_lowercase();
        if !tag_lower.is_empty() && (lower == format!("strata {tag_lower}") || lower == format!("strata v{tag_lower}") || lower == tag_lower) {
            continue;
        }
        let final_line = if plain.chars().count() > 140 {
            format!("{}…", plain.chars().take(139).collect::<String>())
        } else {
            plain.to_string()
        };
        out.push(final_line);
        if out.len() >= 4 {
            break;
        }
    }
    out
}

pub(super) async fn api_strata_updates(State(state): State<Arc<AppState>>) -> Json<Value> {
    let mut res = tokio::task::spawn_blocking(check_strata_updates)
        .await
        .unwrap_or_else(|e| json!({ "ok": false, "has_update": false, "error": e.to_string() }));

    // Best-effort: GitHub releases/latest üzerinden kısa sürüm notlarını ekle (çevrimdışıysa sessizce geç)
    if let Ok(resp) = state
        .http
        .get("https://api.github.com/repos/Niko1221/Strata/releases/latest")
        .header("User-Agent", "Minus-App")
        .header("Accept", "application/vnd.github+json")
        .timeout(Duration::from_secs(4))
        .send()
        .await
        && resp.status().is_success()
            && let Ok(rel) = resp.json::<Value>().await
                && let Some(obj) = res.as_object_mut() {
                    let tag_str = rel
                        .get("tag_name")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    if !tag_str.is_empty() {
                        obj.insert("release_tag".into(), json!(tag_str));
                    }
                    if let Some(url) = rel.get("html_url").and_then(|v| v.as_str()) {
                        obj.insert("release_url".into(), json!(url));
                    }
                    if let Some(body) = rel.get("body").and_then(|v| v.as_str()) {
                        let short = clean_release_notes(body, &tag_str);
                        if !short.is_empty() {
                            obj.insert("release_notes".into(), json!(short));
                        }
                    }
                }
    Json(res)
}

pub(super) async fn api_strata_update_progress() -> Json<Value> {
    Json(get_strata_update_progress())
}

pub(super) async fn api_strata_update(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Json<Value> {
    let action = body
        .get("action")
        .and_then(|v| v.as_str())
        .unwrap_or("update")
        .to_string();
    let st = state.clone();
    let res = tokio::task::spawn_blocking(move || match action.as_str() {
        "rollback" => rollback_strata_engine(&st),
        "update" => apply_strata_update(&st),
        other => json!({ "ok": false, "error": format!("Bilinmeyen Strata update action: {other}") }),
    })
    .await
    .unwrap_or_else(|e| json!({ "ok": false, "error": e.to_string() }));
    Json(res)
}

pub(super) async fn api_io_guard_get(State(state): State<Arc<AppState>>) -> Json<Value> {
    Json(get_io_guard_status(&state))
}

pub(super) async fn api_io_guard_post(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Json<Value> {
    Json(update_io_guard_config(&state, &body))
}

pub(super) async fn api_dialog_pick(Json(body): Json<Value>) -> Json<Value> {
    let mode = body
        .get("mode")
        .and_then(|v| v.as_str())
        .unwrap_or("folder")
        .trim()
        .to_ascii_lowercase();
    let title = body
        .get("title")
        .and_then(|v| v.as_str())
        .unwrap_or(if mode == "file" {
            "Dosya Seç"
        } else {
            "Model Klasörü Seç"
        })
        .to_string();
    let filter = body
        .get("filter")
        .and_then(|v| v.as_str())
        .unwrap_or("Model dosyaları (*.gguf;*.strata;*.safetensors;*.bin)|*.gguf;*.strata;*.safetensors;*.bin|Tüm dosyalar (*.*)|*.*")
        .to_string();
    let initial = body
        .get("initial_dir")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();

    let res = tokio::task::spawn_blocking(move || {
        #[cfg(windows)]
        {
            match pick_path_native_win32(&mode, &title, &filter, &initial) {
                Ok(Some(chosen)) => json!({ "ok": true, "cancelled": false, "path": chosen }),
                Ok(None) => json!({ "ok": true, "cancelled": true, "path": "" }),
                Err(e) => json!({ "ok": false, "error": format!("Dosya/klasör seçici açılamadı: {e}") }),
            }
        }
        #[cfg(not(windows))]
        {
            let _ = (mode, title, filter, initial);
            json!({ "ok": false, "error": "Yerel dosya seçici yalnızca Windows'ta desteklenir." })
        }
    })
    .await
    .unwrap_or_else(|e| json!({ "ok": false, "error": e.to_string() }));
    Json(res)
}

#[cfg(windows)]
fn parse_dialog_filter_specs(filter: &str) -> Vec<(Vec<u16>, Vec<u16>)> {
    use std::os::windows::ffi::OsStrExt;
    let parts: Vec<&str> = filter.split('|').collect();
    let mut specs = Vec::new();
    for pair in parts.as_chunks::<2>().0 {
        let name = pair[0].trim();
        let spec = pair[1].trim();
        if name.is_empty() || spec.is_empty() {
            continue;
        }
        let name_w: Vec<u16> = std::ffi::OsStr::new(name)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let spec_w: Vec<u16> = std::ffi::OsStr::new(spec)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        specs.push((name_w, spec_w));
    }
    specs
}

#[cfg(windows)]
fn pick_path_native_win32(
    mode: &str,
    title: &str,
    filter: &str,
    initial: &str,
) -> Result<Option<String>, String> {
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::Foundation::ERROR_CANCELLED;
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
        COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
    use windows::Win32::UI::Shell::{
        FileOpenDialog, IFileOpenDialog, IShellItem, SHCreateItemFromParsingName,
        FOS_FORCEFILESYSTEM, FOS_NOCHANGEDIR, FOS_PATHMUSTEXIST, FOS_PICKFOLDERS,
        SIGDN_FILESYSPATH,
    };

    unsafe {
        let hr_init = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let should_uninit = hr_init.is_ok();
        let _guard = scopeguard_uninit(should_uninit, CoUninitialize);

        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL)
            .map_err(|e| format!("IFileOpenDialog oluşturulamadı: {e}"))?;

        let mut opts = dialog
            .GetOptions()
            .map_err(|e| format!("Dialog seçenekleri okunamadı: {e}"))?;
        opts |= FOS_FORCEFILESYSTEM | FOS_NOCHANGEDIR | FOS_PATHMUSTEXIST;
        if mode != "file" {
            opts |= FOS_PICKFOLDERS;
        }
        dialog
            .SetOptions(opts)
            .map_err(|e| format!("Dialog seçenekleri ayarlanamadı: {e}"))?;

        let title_w: Vec<u16> = std::ffi::OsStr::new(title)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let _ = dialog.SetTitle(PCWSTR(title_w.as_ptr()));

        let filter_bufs = if mode == "file" {
            parse_dialog_filter_specs(filter)
        } else {
            Vec::new()
        };
        if !filter_bufs.is_empty() {
            let specs: Vec<COMDLG_FILTERSPEC> = filter_bufs
                .iter()
                .map(|(n, s)| COMDLG_FILTERSPEC {
                    pszName: PCWSTR(n.as_ptr()),
                    pszSpec: PCWSTR(s.as_ptr()),
                })
                .collect();
            let _ = dialog.SetFileTypes(&specs);
            let _ = dialog.SetFileTypeIndex(1);
        }

        if !initial.is_empty() {
            let p = Path::new(initial);
            let dir_opt = if p.is_dir() {
                Some(p)
            } else {
                p.parent().filter(|parent| parent.is_dir())
            };
            if let Some(dir) = dir_opt {
                let dir_w: Vec<u16> = dir
                    .as_os_str()
                    .encode_wide()
                    .chain(std::iter::once(0))
                    .collect();
                if let Ok(folder_item) =
                    SHCreateItemFromParsingName::<_, _, IShellItem>(PCWSTR(dir_w.as_ptr()), None)
                {
                    let _ = dialog.SetFolder(&folder_item);
                }
            }
        }

        if let Err(e) = dialog.Show(None) {
            if e.code() == windows::core::HRESULT::from_win32(ERROR_CANCELLED.0) {
                return Ok(None);
            }
            return Err(format!("Dialog gösterilemedi: {e}"));
        }

        let item = dialog
            .GetResult()
            .map_err(|e| format!("Seçilen yol alınamadı: {e}"))?;
        let raw: PWSTR = item
            .GetDisplayName(SIGDN_FILESYSPATH)
            .map_err(|e| format!("Yol metne çevrilemedi: {e}"))?;
        let path_str = raw
            .to_string()
            .map_err(|e| format!("UTF-16 yol çözülemedi: {e}"));
        CoTaskMemFree(Some(raw.0 as *const _));
        let path_str = path_str?;
        if path_str.trim().is_empty() {
            Ok(None)
        } else {
            Ok(Some(path_str))
        }
    }
}

#[cfg(windows)]
struct ComUninitGuard(bool);

#[cfg(windows)]
impl Drop for ComUninitGuard {
    fn drop(&mut self) {
        if self.0 {
            unsafe {
                windows::Win32::System::Com::CoUninitialize();
            }
        }
    }
}

#[cfg(windows)]
fn scopeguard_uninit(active: bool, _uninit: unsafe fn()) -> ComUninitGuard {
    ComUninitGuard(active)
}


#[cfg(test)]
mod tests {
    use super::{
        atomic_write_with_bak, clean_release_notes, update_model_in_yaml,
        validate_numeric_model_param, validate_raw_ini,
    };

    #[test]
    fn validate_raw_ini_rejects_malformed_and_nul() {
        assert!(validate_raw_ini("").is_err());
        assert!(validate_raw_ini("no_section = 1").is_err());
        assert!(validate_raw_ini("[sec\nmodel = x").is_err());
        assert!(validate_raw_ini("[sec]\nbad_line_without_equals").is_err());
        assert!(validate_raw_ini("[sec]\nmodel = x\0y").is_err());
        let ok = validate_raw_ini("[sec]\nmodel = test.gguf\nctx-size = 4096\n").unwrap();
        assert_eq!(ok.get("sec").and_then(|m| m.get("model")).map(|s| s.as_str()), Some("test.gguf"));
    }

    #[test]
    fn atomic_write_with_bak_creates_bak_and_replaces_target() {
        let dir = std::env::temp_dir().join(format!("minus_models_cfg_test_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let target = dir.join("modeller.ini");
        std::fs::write(&target, "[a]\nmodel = old.gguf\n").unwrap();
        atomic_write_with_bak(&target, b"[a]\nmodel = new.gguf\n", true).unwrap();
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "[a]\nmodel = new.gguf\n");
        assert_eq!(std::fs::read_to_string(dir.join("modeller.ini.bak")).unwrap(), "[a]\nmodel = old.gguf\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn update_model_in_yaml_sanitizes_newlines_and_returns_result() {
        let dir = std::env::temp_dir().join(format!("minus_yaml_test_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let yaml = dir.join("qwen.yaml");
        std::fs::write(&yaml, "models:\n  m1:\n    max_tokens: 100\nagents:\n  a1:\n    model: old\n").unwrap();
        update_model_in_yaml(
            &yaml,
            "m1\r\nevil: true",
            true,
            Some("2048\nevil: 1"),
            None,
            None,
            None,
            None,
            None,
        )
        .unwrap();
        let out = std::fs::read_to_string(&yaml).unwrap();
        assert!(!out.contains("\nevil:"));
        assert!(out.contains("model: m1evil: true"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn validate_numeric_model_param_enforces_bounds() {
        assert!(validate_numeric_model_param("ctx-size", "4096").is_ok());
        assert!(validate_numeric_model_param("ctx-size", "auto").is_ok());
        assert!(validate_numeric_model_param("ctx-size", "16").is_err());
        assert!(validate_numeric_model_param("n-gpu-layers", "auto").is_ok());
        assert!(validate_numeric_model_param("n-gpu-layers", "all").is_ok());
        assert!(validate_numeric_model_param("n-gpu-layers", "-1").is_ok());
        assert!(validate_numeric_model_param("n-gpu-layers", "99").is_ok());
        assert!(validate_numeric_model_param("n-gpu-layers", "bogus").is_err());
        assert!(validate_numeric_model_param("top-p", "1.5").is_err());
        assert!(validate_numeric_model_param("top-p", "NaN").is_err());
        assert!(validate_numeric_model_param("parallel", "0").is_err());
        assert!(validate_numeric_model_param("parallel", "100").is_err());
    }

    #[test]
    fn clean_release_notes_strips_html_badges_comments_and_title() {
        let body = r#"
# Strata 0.2.45
<!--
  hidden comment line
  another hidden line
-->
<p align="center">
<picture>
<img
  src="https://example.com/banner.png"
  alt="Strata banner"
/>
</picture>
</p>
---
[![Build](https://img.shields.io/badge/build-ok-green)](https://example.com)
https://example.com/bare-link
- **Faster** KV cache eviction on [RTX 4090](https://example.com/gpu)
* Fixed `strata update` progress reporting
- Third real note line
- Fourth real note line
- Fifth line should be dropped
"#;
        let out = clean_release_notes(body, "v0.2.45");
        assert_eq!(out.len(), 4);
        assert_eq!(out[0], "Faster KV cache eviction on RTX 4090");
        assert_eq!(out[1], "Fixed strata update progress reporting");
        assert_eq!(out[2], "Third real note line");
        assert_eq!(out[3], "Fourth real note line");
    }

    #[test]
    fn clean_release_notes_handles_only_html_and_long_lines() {
        assert!(clean_release_notes("<p align=\"center\"><img src=\"x\"></p>", "0.2.45").is_empty());
        let long = "a".repeat(200);
        let out = clean_release_notes(&long, "0.2.45");
        assert_eq!(out.len(), 1);
        assert!(out[0].ends_with('…'));
        assert_eq!(out[0].chars().count(), 140);
    }

    #[test]
    fn validate_model_path_allows_strata_dir_and_rejects_mmproj_dir() {
        let root = std::env::temp_dir().join(format!(
            "minus_model_path_test_{}",
            std::process::id()
        ));
        let model_dir = root.join("qwen4-35b-strata");
        std::fs::create_dir_all(&model_dir).unwrap();
        let gguf = model_dir.join("model.gguf");
        std::fs::write(&gguf, b"gguf").unwrap();
        let bad = model_dir.join("bad.exe");
        std::fs::write(&bad, b"exe").unwrap();
        let canon_root = std::fs::canonicalize(&root).unwrap();

        assert!(super::validate_model_path_with_roots(
            model_dir.to_str().unwrap(),
            std::slice::from_ref(&canon_root),
            true
        )
        .is_ok());
        assert!(super::validate_model_path_with_roots(
            model_dir.to_str().unwrap(),
            std::slice::from_ref(&canon_root),
            false
        )
        .is_err());
        assert!(super::validate_model_path_with_roots(
            gguf.to_str().unwrap(),
            std::slice::from_ref(&canon_root),
            false
        )
        .is_ok());
        assert!(super::validate_model_path_with_roots(
            bad.to_str().unwrap(),
            &[canon_root],
            false
        )
        .is_err());

        let _ = std::fs::remove_dir_all(&root);
    }
}


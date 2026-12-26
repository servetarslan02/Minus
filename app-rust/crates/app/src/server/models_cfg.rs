use super::*;
pub(super) async fn api_models_ini(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Response {
    if let Some(raw) = body.get("raw").and_then(|v| v.as_str()) {
        if let Err(e) = fs::write(&state.paths.modeller_ini, raw) {
            return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e.to_string() }))).into_response();
        }
    } else if let Some(sec_val) = body.get("sections").and_then(|v| v.as_object()) {
        let mut sections: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
        for (k, v) in sec_val {
            let mut inner = BTreeMap::new();
            if let Some(obj) = v.as_object() {
                for (ik, iv) in obj {
                    inner.insert(ik.clone(), iv.as_str().map(|s| s.to_string()).unwrap_or_else(|| iv.to_string()));
                }
            }
            sections.insert(k.clone(), inner);
        }
        if let Err(e) = write_ini_sections(&state.paths.modeller_ini, &sections) {
            return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e.to_string() }))).into_response();
        }
    } else {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "raw veya sections gerekli" }))).into_response();
    }

    let mut restarted = false;
    if body.get("restart_llama").and_then(|v| v.as_bool()).unwrap_or(false) {
        let st1 = state.clone();
        let _ = tokio::task::spawn_blocking(move || stop_llama_server(&st1)).await;
        tokio::time::sleep(Duration::from_millis(800)).await;
        let st2 = state.clone();
        let res = tokio::task::spawn_blocking(move || start_llama_server(&st2))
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
            let res = tokio::task::spawn_blocking(move || start_llama_server(&st))
                .await
                .unwrap_or_else(|e| json!({ "ok": false, "error": e.to_string() }));
            Json(res)
        }
        "stop" => {
            let st = state.clone();
            let res = tokio::task::spawn_blocking(move || stop_llama_server(&st))
                .await
                .unwrap_or_else(|e| json!({ "ok": false, "error": e.to_string() }));
            Json(res)
        }
        "restart" => {
            let st1 = state.clone();
            let _ = tokio::task::spawn_blocking(move || stop_llama_server(&st1)).await;
            tokio::time::sleep(Duration::from_millis(800)).await;
            let st2 = state.clone();
            let res = tokio::task::spawn_blocking(move || start_llama_server(&st2))
                .await
                .unwrap_or_else(|e| json!({ "ok": false, "error": e.to_string() }));
            Json(res)
        }
        "load" | "unload" => {
            let model = body.get("model").and_then(|v| v.as_str()).unwrap_or("");
            let mut started_server = false;
            if action == "load" && !port_open(state.paths.llama_port) {
                let st = state.clone();
                let start_res = tokio::task::spawn_blocking(move || start_llama_server(&st))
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
) {
    let Ok(raw) = fs::read_to_string(yaml_path) else {
        return;
    };
    let mut lines: Vec<String> = raw.lines().map(|l| l.to_string()).collect();
    let mut changed = false;

    // 1. Update fields under models.<model_id> if present (strata-<folder> için klasör eşleşmesi destekli)
    let folder_hint = model_id
        .strip_prefix("strata-")
        .unwrap_or(model_id)
        .to_ascii_lowercase();
    let mut in_models = false;
    let mut in_target = false;
    for line in &mut lines {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        if indent == 0 {
            in_models = t == "models:";
            in_target = false;
            continue;
        }
        if in_models && indent == 2 && t.ends_with(':') {
            let sec = t.trim_end_matches(':').trim().to_ascii_lowercase();
            in_target = sec == model_id.to_ascii_lowercase()
                || (model_id.starts_with("strata-") && sec.contains(&folder_hint));
            continue;
        }
        if in_models && in_target && indent >= 4 {
            let prefix = &line[..indent];
            if let Some(v) = max_tokens.filter(|s| !s.is_empty()) {
                if t.starts_with("max_tokens:") {
                    *line = format!("{prefix}max_tokens: {v}");
                    changed = true;
                    continue;
                }
            }
            if let Some(v) = temp.filter(|s| !s.is_empty()) {
                if t.starts_with("temperature:") {
                    *line = format!("{prefix}temperature: {v}");
                    changed = true;
                    continue;
                }
            }
            if let Some(v) = top_p.filter(|s| !s.is_empty()) {
                if t.starts_with("top_p:") {
                    *line = format!("{prefix}top_p: {v}");
                    changed = true;
                    continue;
                }
            }
            if let Some(v) = top_k.filter(|s| !s.is_empty()) {
                if t.starts_with("top_k:") {
                    *line = format!("{prefix}top_k: {v}");
                    changed = true;
                    continue;
                }
            }
            if let Some(v) = ctx_size.filter(|s| !s.is_empty()) {
                if t.starts_with("context_size:") {
                    *line = format!("{prefix}context_size: {v}");
                    changed = true;
                    continue;
                }
            }
            if let Some(v) = reasoning_effort.filter(|s| !s.is_empty()) {
                if t.starts_with("reasoning_effort:") {
                    *line = format!("{prefix}reasoning_effort: {v}");
                    changed = true;
                    continue;
                }
            }
        }
    }

    // 2. If activate == true, update agents.<first_agent>.model
    if activate && !model_id.is_empty() {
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
                *line = format!("{prefix}model: {model_id}");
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
        let tmp_path = yaml_path.with_extension("yaml.tmp");
        if fs::write(&tmp_path, &out).is_ok() {
            if fs::rename(&tmp_path, yaml_path).is_err() {
                let _ = fs::write(yaml_path, &out);
                let _ = fs::remove_file(&tmp_path);
            }
        } else {
            let _ = fs::write(yaml_path, &out);
        }
    }
}

pub(super) async fn api_models_configure(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Json<Value> {
    let id = body.get("id").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    let path = body.get("path").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    let mmproj = body.get("mmproj").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    let activate = body.get("activate").and_then(|v| v.as_bool()).unwrap_or(false);
    let load_vram = body.get("load_vram").and_then(|v| v.as_bool()).unwrap_or(false);
    if activate {
        let _ = minus_agent::cloud::deactivate_all_cloud_providers(&state.paths.data_dir);
    }
    let (active_model, _, _) = read_active_model_from_yaml(&state.paths.qwen_yaml);
    let is_strata_id = id.starts_with("strata-")
        || id.eq_ignore_ascii_case("strata")
        || (id == active_model && port_open(state.paths.strata_port));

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

    if !id.is_empty() && !is_strata_id {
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
            if let Some(s) = get_str_field(k) {
                if !s.is_empty() {
                    entry.insert(k.to_string(), s);
                }
            }
        }
        let _ = write_ini_sections(&state.paths.modeller_ini, &sections);
    }

    // Sync active model & sampling/token limits into qwen4.yaml
    if !id.is_empty() {
        let max_tok = get_str_field("max_tokens");
        let ctx_sz = get_str_field("ctx-size");
        let temp = get_str_field("temp");
        let top_p = get_str_field("top-p");
        let top_k = get_str_field("top-k");
        let effort = get_str_field("reasoning-effort");
        update_model_in_yaml(
            &state.paths.qwen_yaml,
            &id,
            activate,
            max_tok.as_deref(),
            ctx_sz.as_deref(),
            temp.as_deref(),
            top_p.as_deref(),
            top_k.as_deref(),
            effort.as_deref(),
        );
    }

    let mut started_server = false;
    let mut load_ok = false;
    let mut load_triggered = false;
    let mut load_error: Option<String> = None;

    if activate && !id.is_empty() && is_strata_id {
        let st = state.clone();
        let _ = tokio::task::spawn_blocking(move || stop_llama_server(&st)).await;
        if port_open(state.paths.strata_port) {
            load_triggered = true;
            load_ok = true;
        } else {
            load_error = Some("Strata (:47831) kapalı. Önce Strata sunucusunu başlatın.".to_string());
        }
    }

    if (activate || load_vram) && !id.is_empty() && !is_strata_id {
        if !port_open(state.paths.llama_port) {
            let st = state.clone();
            let start_res = tokio::task::spawn_blocking(move || start_llama_server(&st))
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
        "agent_restarted": false,
        "note": if is_strata_id {
            Value::String("Strata ayarları doğrudan Strata uygulaması üzerinden yönetilir; modeller.ini dosyasına yazılmadı.".to_string())
        } else {
            Value::Null
        },
        "error": load_error
    }))
}

pub(super) async fn api_gemini_control(Json(_body): Json<Value>) -> Json<Value> {
    Json(json!({
        "ok": false,
        "running": false,
        "error": "Gemini köprüsü bu Rust sürümünde devre dışı; yerel llama-server kullanılıyor."
    }))
}


use super::*;
use minus_agent::cloud::{
    deactivate_all_cloud_providers, default_base_url, default_model_for, load_cloud_providers,
    save_cloud_providers, send_cloud_chat_once, CloudProviderConfig,
};

fn build_public_providers_resp(data_dir: &Path) -> Value {
    let loaded = load_cloud_providers(data_dir);
    let active_id = loaded
        .iter()
        .find(|(c, _)| c.active && c.enabled && !c.api_key.trim().is_empty())
        .map(|(c, _)| c.id.clone())
        .unwrap_or_else(|| "local".to_string());
    let providers: Vec<Value> = loaded
        .into_iter()
        .map(|(c, env_used)| c.to_public_json(env_used))
        .collect();
    json!({
        "ok": true,
        "active_id": active_id,
        "providers": providers
    })
}

pub(super) async fn api_cloud_providers_list(State(state): State<Arc<AppState>>) -> Json<Value> {
    let dir = state.paths.data_dir.clone();
    let v = tokio::task::spawn_blocking(move || build_public_providers_resp(&dir))
        .await
        .unwrap_or_else(|_| json!({ "ok": false, "providers": [] }));
    Json(v)
}

pub(super) async fn api_cloud_providers_upsert(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Response {
    let id = body
        .get("id")
        .or_else(|| body.get("provider"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if id.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "id veya provider gerekli" })),
        )
            .into_response();
    }
    let dir = state.paths.data_dir.clone();
    let res = tokio::task::spawn_blocking(move || -> Result<Value, String> {
        let mut raw_list: Vec<CloudProviderConfig> = load_cloud_providers(&dir)
            .into_iter()
            .map(|(c, _)| c)
            .collect();
        let existing_idx = raw_list.iter().position(|x| x.id.eq_ignore_ascii_case(&id));
        let provider = body
            .get("provider")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| {
                existing_idx
                    .map(|i| raw_list[i].provider.clone())
                    .unwrap_or_else(|| id.clone())
            });

        let mut cfg = existing_idx
            .map(|i| raw_list[i].clone())
            .unwrap_or_else(|| CloudProviderConfig {
                id: id.clone(),
                provider: provider.clone(),
                name: id.clone(),
                base_url: default_base_url(&provider, ""),
                api_key: String::new(),
                account_id: String::new(),
                model: default_model_for(&provider).to_string(),
                context_size: 128_000,
                enabled: true,
                active: false,
            });

        cfg.provider = provider;
        if let Some(n) = body.get("name").and_then(|v| v.as_str()) {
            if !n.trim().is_empty() {
                cfg.name = n.trim().to_string();
            }
        }
        if let Some(b) = body.get("base_url").and_then(|v| v.as_str()) {
            cfg.base_url = b.trim().to_string();
        }
        if body.get("clear_api_key").and_then(|v| v.as_bool()) == Some(true) {
            cfg.api_key.clear();
        } else if let Some(k) = body.get("api_key").and_then(|v| v.as_str()) {
            if !k.trim().is_empty() {
                cfg.api_key = k.trim().to_string();
            }
        }
        if let Some(acc) = body.get("account_id").and_then(|v| v.as_str()) {
            if !acc.trim().is_empty() {
                cfg.account_id = acc.trim().to_string();
            }
        }
        if let Some(m) = body.get("model").and_then(|v| v.as_str()) {
            if !m.trim().is_empty() {
                cfg.model = m.trim().to_string();
            }
        }
        if let Some(ctx) = body.get("context_size").and_then(|v| v.as_u64()) {
            if ctx >= 4096 {
                cfg.context_size = ctx;
            }
        }
        if let Some(en) = body.get("enabled").and_then(|v| v.as_bool()) {
            cfg.enabled = en;
        } else if !cfg.api_key.trim().is_empty() {
            cfg.enabled = true;
        }
        if !cfg.enabled {
            cfg.active = false;
        }

        if let Some(i) = existing_idx {
            raw_list[i] = cfg;
        } else {
            raw_list.push(cfg);
        }
        save_cloud_providers(&dir, &raw_list)?;
        Ok(build_public_providers_resp(&dir))
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));

    match res {
        Ok(v) => Json(v).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": e })),
        )
            .into_response(),
    }
}

pub(super) async fn api_cloud_providers_activate(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Response {
    let target_id = body
        .get("id")
        .and_then(|v| v.as_str())
        .unwrap_or("local")
        .trim()
        .to_ascii_lowercase();
    let dir = state.paths.data_dir.clone();
    let res = tokio::task::spawn_blocking(move || -> Result<Value, String> {
        if target_id.is_empty() || target_id == "local" {
            deactivate_all_cloud_providers(&dir)?;
            return Ok(build_public_providers_resp(&dir));
        }
        let mut list: Vec<CloudProviderConfig> = load_cloud_providers(&dir)
            .into_iter()
            .map(|(c, _)| c)
            .collect();
        let Some(idx) = list.iter().position(|x| x.id.eq_ignore_ascii_case(&target_id)) else {
            return Err(format!("Bulut sağlayıcı bulunamadı: {target_id}"));
        };
        if list[idx].api_key.trim().is_empty() {
            return Err(format!("{} için önce API anahtarı girmelisin.", list[idx].name));
        }
        for (i, item) in list.iter_mut().enumerate() {
            if i == idx {
                item.enabled = true;
                item.active = true;
            } else {
                item.active = false;
            }
        }
        save_cloud_providers(&dir, &list)?;
        Ok(build_public_providers_resp(&dir))
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));

    match res {
        Ok(v) => Json(v).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "ok": false, "error": e }))).into_response(),
    }
}

pub(super) async fn api_cloud_providers_test(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Json<Value> {
    let target_id = body
        .get("id")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if target_id.is_empty() {
        return Json(json!({ "ok": false, "error": "id gerekli" }));
    }
    let dir = state.paths.data_dir.clone();
    let cfg_opt = tokio::task::spawn_blocking(move || {
        load_cloud_providers(&dir)
            .into_iter()
            .map(|(c, _)| c)
            .find(|c| c.id.eq_ignore_ascii_case(&target_id))
    })
    .await
    .ok()
    .flatten();
    let Some(cfg) = cfg_opt else {
        return Json(json!({ "ok": false, "error": "Sağlayıcı bulunamadı" }));
    };
    let model = cfg.resolved_model();
    let ping_payload = json!({
        "model": model,
        "max_tokens": 16,
        "temperature": 0.0,
        "messages": [{ "role": "user", "content": "Reply with OK only." }]
    });
    let t0 = std::time::Instant::now();
    match send_cloud_chat_once(&state.http, &cfg, &ping_payload).await {
        Ok(val) => {
            let reply = val
                .pointer("/choices/0/message/content")
                .and_then(|v| v.as_str())
                .unwrap_or("OK")
                .trim()
                .chars()
                .take(80)
                .collect::<String>();
            Json(json!({
                "ok": true,
                "id": cfg.id,
                "model": cfg.resolved_model(),
                "latency_ms": t0.elapsed().as_millis() as u64,
                "reply": reply
            }))
        }
        Err(e) => Json(json!({
            "ok": false,
            "id": cfg.id,
            "latency_ms": t0.elapsed().as_millis() as u64,
            "error": e
        })),
    }
}

pub(super) async fn api_cloud_providers_delete(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
) -> Response {
    let target = id.trim().to_ascii_lowercase();
    let dir = state.paths.data_dir.clone();
    let res = tokio::task::spawn_blocking(move || -> Result<Value, String> {
        let mut list: Vec<CloudProviderConfig> = load_cloud_providers(&dir)
            .into_iter()
            .map(|(c, _)| c)
            .collect();
        let before = list.len();
        if matches!(target.as_str(), "gemini" | "openai" | "anthropic" | "cloudflare") {
            if let Some(item) = list.iter_mut().find(|x| x.id == target) {
                item.api_key.clear();
                item.enabled = false;
                item.active = false;
            }
        } else {
            list.retain(|x| !x.id.eq_ignore_ascii_case(&target));
            if list.len() == before {
                return Err("Sağlayıcı bulunamadı".into());
            }
        }
        save_cloud_providers(&dir, &list)?;
        Ok(build_public_providers_resp(&dir))
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));

    match res {
        Ok(v) => Json(v).into_response(),
        Err(e) => (StatusCode::NOT_FOUND, Json(json!({ "ok": false, "error": e }))).into_response(),
    }
}

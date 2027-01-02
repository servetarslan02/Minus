//! Mesaj isteğini okur ve tur başlamadan denetler.

use super::*;

/// Denetimden geçmiş mesaj isteği.
pub(super) struct TurnRequest {
    pub content: String,
    pub image_data_url: String,
    pub web_enabled: bool,
    pub active_model: String,
    pub ctx_size: u64,
    pub reasoning_effort: String,
    pub booting_local_model: bool,
    pub agent_name: String,
}

pub(super) async fn parse(state: &Arc<AppState>, sid: &str, body: &Value) -> Result<TurnRequest, Response> {
    let sid_t = sid.trim();
    if sid_t.is_empty()
        || sid_t.len() > 128
        || sid_t.contains("..")
        || sid_t.contains('/')
        || sid_t.contains('\\')
        || sid_t.chars().any(|c| c.is_control())
    {
        return Err((StatusCode::BAD_REQUEST, Json(json!({ "error": "Geçersiz oturum kimliği" }))).into_response());
    }
    // Sıkıştırma sürüyorsa hemen 409 dönmek yerine sıkıştırmanın bitmesini bekle (en fazla 90 sn).
    if is_session_compacting(sid) {
        let wait_start = std::time::Instant::now();
        while is_session_compacting(sid) && wait_start.elapsed() < Duration::from_secs(90) {
            tokio::time::sleep(Duration::from_millis(120)).await;
        }
        if is_session_compacting(sid) {
            return Err((
                StatusCode::CONFLICT,
                Json(json!({ "error": "Oturum bağlamı şu an sıkıştırılıyor; birkaç saniye bekleyin." })),
            )
                .into_response());
        }
    }
    let content = body
        .get("content")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let image_data_url = body
        .get("image_data_url")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let web_enabled = body
        .get("web_enabled")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let (active_model, default_agent, ctx_size) = read_active_model_from_yaml(&state.paths.qwen_yaml);
    let reasoning_effort = match body
        .get("reasoning_effort")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_ascii_lowercase())
        .as_deref()
    {
        Some("off") | Some("none") => "off".to_string(),
        Some("auto") => "auto".to_string(),
        Some("low") => "low".to_string(),
        Some("medium") => "medium".to_string(),
        Some("high") => "high".to_string(),
        Some("xhigh") => "xhigh".to_string(),
        _ => default_reasoning_effort(state, &active_model),
    };
    if content.is_empty() && image_data_url.is_empty() {
        return Err((StatusCode::BAD_REQUEST, Json(json!({ "error": "Mesaj boş" }))).into_response());
    }
    if let Err(err) = validate_image_data_url(&image_data_url) {
        return Err((StatusCode::BAD_REQUEST, Json(json!({ "error": err }))).into_response());
    }
    let cloud_active = minus_agent::cloud::get_active_cloud_provider(&state.paths.data_dir).is_some();
    let (strata_up, llama_up) = {
        let sp = state.paths.strata_port;
        let lp = state.paths.llama_port;
        tokio::task::spawn_blocking(move || (port_open(sp), port_open(lp)))
            .await
            .unwrap_or((false, false))
    };
    // Çöken motorun iki portu da kapalıdır; mesajı geri çevirmek yerine motor açılıp beklenir.
    let booting_local_model = !cloud_active && !strata_up && !llama_up && {
        let st = state.clone();
        is_local_model_booting(state) || tokio::task::spawn_blocking(move || engine_watch::revive(&st)).await.unwrap_or(false)
    };
    if !(cloud_active || strata_up || llama_up || booting_local_model) {
        return Err((
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "error": "Çalışan model yok. Strata'yı açın ya da Modeller'den bir yerel veya bulut model başlatın." })),
        )
            .into_response());
    }

    let agent_name = body
        .get("agent")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(&default_agent)
        .to_string();
    Ok(TurnRequest { content, image_data_url, web_enabled, active_model, ctx_size, reasoning_effort, booting_local_model, agent_name })
}

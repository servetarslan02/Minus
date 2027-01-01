use super::*;
use minus_agent::cloud::{
    deactivate_all_cloud_providers, default_base_url, default_model_for,
    is_valid_cloudflare_account_id, load_cloud_providers, mutate_cloud_providers,
    send_cloud_chat_once, CloudProviderConfig,
};

fn is_builtin_cloud_provider(provider_or_id: &str) -> bool {
    matches!(
        provider_or_id.trim().to_ascii_lowercase().as_str(),
        "gemini" | "openai" | "anthropic" | "cloudflare"
    )
}

#[cfg(test)]
fn validate_cloud_base_url(raw: &str, provider_or_id: &str) -> Result<(), String> {
    validate_cloud_base_url_inner(raw, is_builtin_cloud_provider(provider_or_id)).map(|_| ())
}

fn check_cloud_ip(ip: std::net::IpAddr, is_builtin: bool) -> Result<(), String> {
    let check_v4 = |v4: std::net::Ipv4Addr| -> Result<(), String> {
        let oct = v4.octets();
        let is_cgnat_or_meta = oct[0] == 100 && (oct[1] & 0xc0) == 64;
        if v4.is_link_local()
            || v4.is_unspecified()
            || v4.is_broadcast()
            || v4.is_multicast()
            || is_cgnat_or_meta
        {
            return Err("Güvenlik engeli: link-local / metadata IP adreslerine izin verilmez.".into());
        }
        if is_builtin && (v4.is_loopback() || v4.is_private()) {
            return Err("Yerleşik bulut sağlayıcıları yerel/özel IP adresine yönlendirilemez.".into());
        }
        Ok(())
    };
    match ip {
        std::net::IpAddr::V4(v4) => check_v4(v4),
        std::net::IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                check_v4(v4)
            } else {
                let seg0 = v6.segments()[0];
                let is_link_local = (seg0 & 0xffc0) == 0xfe80;
                let is_ula = (seg0 & 0xfe00) == 0xfc00;
                if is_link_local || v6.is_unspecified() || v6.is_multicast() {
                    return Err("Güvenlik engeli: link-local / geçersiz IPv6 adresine izin verilmez.".into());
                }
                if is_builtin && (v6.is_loopback() || is_ula) {
                    return Err("Yerleşik bulut sağlayıcıları yerel IPv6 adresine yönlendirilemez.".into());
                }
                Ok(())
            }
        }
    }
}

fn resolve_host_with_timeout(host: &str, port: u16, timeout: Duration) -> Result<Vec<std::net::SocketAddr>, String> {
    let host_owned = host.to_string();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let res = std::net::ToSocketAddrs::to_socket_addrs(&(host_owned.as_str(), port))
            .map(|iter| iter.collect::<Vec<_>>())
            .map_err(|e| format!("DNS çözümlenemedi: {e}"));
        let _ = tx.send(res);
    });
    match rx.recv_timeout(timeout) {
        Ok(Ok(addrs)) if !addrs.is_empty() => Ok(addrs),
        Ok(Ok(_)) => Err("DNS çözümlemesi boş adres döndürdü.".to_string()),
        Ok(Err(e)) => Err(e),
        Err(_) => Err("DNS çözümlemesi zaman aşımına uğradı (2s).".to_string()),
    }
}

fn validate_cloud_base_url_inner(
    raw: &str,
    is_builtin: bool,
) -> Result<Option<(String, Vec<std::net::SocketAddr>)>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    // Cloudflare `{account_id}` şablonunu erken çıkışla atlamak yerine güvenli yer tutucuyla tam URL doğrulamasından geçir.
    let normalized = if trimmed.contains("{account_id}") {
        trimmed.replace("{account_id}", "00000000000000000000000000000000")
    } else {
        trimmed.to_string()
    };
    let parsed = reqwest::Url::parse(&normalized)
        .map_err(|_| "Geçersiz Base URL biçimi.".to_string())?;
    let scheme = parsed.scheme();
    if scheme != "http" && scheme != "https" {
        return Err("Base URL http:// veya https:// ile başlamalı.".into());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("Base URL içinde kimlik bilgisi (@) kullanılamaz.".into());
    }
    let Some(host_raw) = parsed.host_str() else {
        return Err("Base URL geçerli bir sunucu adı (host) içermeli.".into());
    };
    if is_builtin && scheme != "https" {
        return Err("Yerleşik bulut sağlayıcıları yalnızca https:// kullanabilir.".into());
    }
    let host_trimmed = host_raw.trim_matches(|c| c == '[' || c == ']');
    let port = parsed
        .port_or_known_default()
        .unwrap_or(if scheme == "https" { 443 } else { 80 });
    match host_trimmed.parse::<std::net::IpAddr>() {
        Ok(ip) => {
            check_cloud_ip(ip, is_builtin)?;
            Ok(Some((host_trimmed.to_string(), vec![std::net::SocketAddr::new(ip, port)])))
        }
        Err(_) => {
            let dl = host_trimmed.to_ascii_lowercase();
            if dl == "metadata.google.internal"
                || dl.ends_with(".internal")
                || dl.ends_with(".local")
            {
                return Err("Güvenlik engeli: dahili metadata/yerel alan adına izin verilmez.".into());
            }
            if is_builtin && (dl == "localhost" || dl.ends_with(".localhost")) {
                return Err("Yerleşik bulut sağlayıcıları localhost'a yönlendirilemez.".into());
            }
            let addrs = resolve_host_with_timeout(host_trimmed, port, Duration::from_secs(2))?;
            for sa in &addrs {
                check_cloud_ip(sa.ip(), is_builtin)?;
            }
            Ok(Some((host_trimmed.to_string(), addrs)))
        }
    }
}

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
    let prov_hint = body
        .get("provider")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&id);
    let is_builtin = is_builtin_cloud_provider(&id) || is_builtin_cloud_provider(prov_hint);
    if let Some(acc) = body.get("account_id").and_then(|v| v.as_str())
        && !acc.trim().is_empty()
        && !is_valid_cloudflare_account_id(acc)
    {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "Geçersiz Cloudflare Account ID biçimi (yalnızca harf, rakam, '-' ve '_')." })),
        )
            .into_response();
    }
    let dir = state.paths.data_dir.clone();
    let base_url_check = body
        .get("base_url")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let res = tokio::task::spawn_blocking(move || -> Result<Value, (StatusCode, String)> {
        if let Some(ref b) = base_url_check {
            validate_cloud_base_url_inner(b, is_builtin)
                .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
        }
        mutate_cloud_providers(&dir, |raw_list| {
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
                    max_tokens: 0,
                    enabled: true,
                    active: false,
                });

            cfg.provider = provider;
            if let Some(n) = body.get("name").and_then(|v| v.as_str())
                && !n.trim().is_empty()
            {
                cfg.name = n.trim().to_string();
            }
            if let Some(b) = body.get("base_url").and_then(|v| v.as_str()) {
                cfg.base_url = b.trim().to_string();
            }
            if body.get("clear_api_key").and_then(|v| v.as_bool()) == Some(true) {
                cfg.api_key.clear();
            } else if let Some(k) = body.get("api_key").and_then(|v| v.as_str())
                && !k.trim().is_empty()
            {
                cfg.api_key = k.trim().to_string();
            }
            if let Some(acc) = body.get("account_id").and_then(|v| v.as_str())
                && !acc.trim().is_empty()
            {
                cfg.account_id = acc.trim().to_string();
            }
            if cfg.provider.eq_ignore_ascii_case("cloudflare") && !cfg.account_id.trim().is_empty() {
                let b_low = cfg.base_url.trim().to_ascii_lowercase();
                if b_low.is_empty()
                    || b_low.contains("{account_id}")
                    || b_low.starts_with("https://api.cloudflare.com/client/v4/accounts/")
                {
                    cfg.base_url = default_base_url("cloudflare", &cfg.account_id);
                }
            }
            if let Some(m) = body.get("model").and_then(|v| v.as_str())
                && !m.trim().is_empty()
            {
                cfg.model = m.trim().to_string();
            }
            if let Some(ctx) = body.get("context_size").and_then(|v| v.as_u64())
                && ctx >= 4096
            {
                cfg.context_size = ctx;
            }
            if let Some(limit) = body.get("max_tokens").and_then(|v| v.as_u64().or_else(|| v.as_str()?.trim().parse().ok())) {
                cfg.max_tokens = limit.min(1_048_576);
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
            Ok(())
        })
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
        Ok(build_public_providers_resp(&dir))
    })
    .await
    .unwrap_or_else(|e| Err((StatusCode::INTERNAL_SERVER_ERROR, e.to_string())));

    match res {
        Ok(v) => Json(v).into_response(),
        Err((status, e)) => (status, Json(json!({ "ok": false, "error": e }))).into_response(),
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
        let resolved = load_cloud_providers(&dir);
        let Some((target_cfg, _)) = resolved
            .iter()
            .find(|(x, _)| x.id.eq_ignore_ascii_case(&target_id))
        else {
            return Err(format!("Bulut sağlayıcı bulunamadı: {target_id}"));
        };
        if target_cfg.api_key.trim().is_empty() {
            return Err(format!("{} için önce API anahtarı girmelisin.", target_cfg.name));
        }
        mutate_cloud_providers(&dir, |raw_list| {
            for item in raw_list.iter_mut() {
                if item.id.eq_ignore_ascii_case(&target_id) {
                    item.enabled = true;
                    item.active = true;
                } else {
                    item.active = false;
                }
            }
            Ok(())
        })?;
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
    let is_builtin = is_builtin_cloud_provider(&cfg.id) || is_builtin_cloud_provider(&cfg.provider);
    let url_to_check = if cfg.base_url.trim().is_empty() {
        default_base_url(&cfg.provider, &cfg.account_id)
    } else if cfg.provider.eq_ignore_ascii_case("cloudflare") && !cfg.account_id.trim().is_empty() {
        cfg.base_url.replace("{account_id}", cfg.account_id.trim())
    } else {
        cfg.base_url.clone()
    };
    let resolved_res = tokio::task::spawn_blocking(move || validate_cloud_base_url_inner(&url_to_check, is_builtin))
        .await
        .unwrap_or_else(|e| Err(e.to_string()));
    let pinned_host_addrs = match resolved_res {
        Ok(v) => v,
        Err(e) => {
            return Json(json!({
                "ok": false,
                "id": cfg.id,
                "error": format!("Güvenlik doğrulaması başarısız: {e}")
            }));
        }
    };
    let mut client_builder = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(30));
    if let Some((ref host, ref addrs)) = pinned_host_addrs {
        client_builder = client_builder.resolve_to_addrs(host, addrs);
    }
    let pinned_http = match client_builder.build() {
        Ok(c) => c,
        Err(e) => {
            return Json(json!({
                "ok": false,
                "id": cfg.id,
                "error": format!("HTTP istemcisi oluşturulamadı: {e}")
            }));
        }
    };
    let model = cfg.resolved_model();
    let ping_payload = json!({
        "model": model,
        "max_tokens": 512,
        "temperature": 0.0,
        "messages": [{ "role": "user", "content": "Reply with OK only." }]
    });
    let t0 = std::time::Instant::now();
    match send_cloud_chat_once(&pinned_http, &cfg, &ping_payload).await {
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
        mutate_cloud_providers(&dir, |list| {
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
            Ok(())
        })?;
        Ok(build_public_providers_resp(&dir))
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));

    match res {
        Ok(v) => Json(v).into_response(),
        Err(e) => (StatusCode::NOT_FOUND, Json(json!({ "ok": false, "error": e }))).into_response(),
    }
}

#[cfg(test)]
mod cloud_url_tests {
    use super::validate_cloud_base_url;

    #[test]
    fn validate_cloud_base_url_blocks_ssrf_userinfo_and_plaintext_builtin() {
        assert!(validate_cloud_base_url("https://api.openai.com/v1", "openai").is_ok());
        assert!(validate_cloud_base_url("http://127.0.0.1:11434/v1", "custom").is_ok());
        assert!(validate_cloud_base_url("http://api.openai.com/v1", "openai").is_err());
        assert!(validate_cloud_base_url("http://127.0.0.1:18081/v1", "openai").is_err());
        assert!(validate_cloud_base_url("http://169.254.169.254/latest/meta-data", "custom").is_err());
        assert!(validate_cloud_base_url("https://api.openai.com@evil.example/v1", "openai").is_err());
        assert!(validate_cloud_base_url("https://metadata.google.internal/v1", "custom").is_err());
        assert!(validate_cloud_base_url("http://[::ffff:169.254.169.254]/latest/meta-data", "custom").is_err());
        assert!(validate_cloud_base_url("https://[::ffff:127.0.0.1]:18081/v1", "openai").is_err());
        assert!(validate_cloud_base_url("https://[fc00::1]/v1", "openai").is_err());

        // P0-2: `{account_id}` şablonu yalnızca geçerli HTTPS Cloudflare URL'si için geçmeli; SSRF/metadata/http atlamamalı
        let cf_ok = format!("{}api.cloudflare.com/client/v4/accounts/{{account_id}}/ai/v1", concat!("https", "://"));
        let cf_meta_bypass = format!("{}169.254.169.254/latest?x={{account_id}}", concat!("http", "://"));
        let cf_local_bypass = format!("{}127.0.0.1:18081/{{account_id}}", concat!("http", "://"));
        let cf_http_bypass = format!("{}api.cloudflare.com/{{account_id}}", concat!("http", "://"));
        assert!(validate_cloud_base_url(&cf_ok, "cloudflare").is_ok());
        assert!(validate_cloud_base_url(&cf_meta_bypass, "custom").is_err());
        assert!(validate_cloud_base_url(&cf_local_bypass, "openai").is_err());
        assert!(validate_cloud_base_url(&cf_http_bypass, "cloudflare").is_err());

        // Custom sağlayıcılarda da metadata/link-local/CGNAT ve çözümlenemeyen DNS engellenmeli
        assert!(validate_cloud_base_url("http://100.64.0.1/v1", "custom").is_err());
        assert!(validate_cloud_base_url("http://[fe80::1]/v1", "custom").is_err());
        assert!(validate_cloud_base_url("http://nonexistent.invalid.example.test/v1", "custom").is_err());
    }
}

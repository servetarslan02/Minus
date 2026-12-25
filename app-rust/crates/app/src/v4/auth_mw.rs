//! Axum uzaktan erişim kimlik doğrulama ara katmanı (`RemoteAuthConfig`).
//! Varsayılan olarak `enabled = false` (yerel tek kullanıcı `127.0.0.1` sıfır engel).

use axum::{
    extract::Request,
    http::StatusCode,
    middleware::Next,
    response::{IntoResponse, Response},
    Json,
};
use minus_auth::RemoteAuthConfig;
use serde_json::{json, Value};
use std::sync::{OnceLock, RwLock};

pub fn global_auth_config() -> &'static RwLock<RemoteAuthConfig> {
    static CFG: OnceLock<RwLock<RemoteAuthConfig>> = OnceLock::new();
    CFG.get_or_init(|| RwLock::new(RemoteAuthConfig::default()))
}

pub(crate) fn extract_host_only(host: &str) -> String {
    let trimmed = host.trim();
    let inner = if let Some(rest) = trimmed.strip_prefix('[') {
        rest.split(']').next().unwrap_or("")
    } else {
        trimmed.split(':').next().unwrap_or("")
    };
    inner.trim().to_ascii_lowercase()
}

pub async fn remote_auth_middleware(req: Request, next: Next) -> Response {
    let path = req.uri().path();
    let is_protected = path.starts_with("/api/") || path.starts_with("/v1/") || path == "/mcp";
    if !is_protected || path == "/api/ping" || path == "/api/capabilities" {
        return next.run(req).await;
    }

    let check = {
        let cfg = global_auth_config().read().unwrap_or_else(|e| e.into_inner());
        if !cfg.enabled {
            Ok(())
        } else {
            let host = req.headers().get("host").and_then(|v| v.to_str().ok()).unwrap_or("");
            let forwarded = req.headers().contains_key("x-forwarded-for")
                || req.headers().contains_key("x-real-ip")
                || req.headers().contains_key("forwarded")
                || req.headers().contains_key("cf-connecting-ip");
            let host_only = extract_host_only(host);
            let is_direct_local =
                !forwarded && matches!(host_only.as_str(), "127.0.0.1" | "localhost" | "::1");
            if is_direct_local {
                Ok(())
            } else if !host.is_empty() && !cfg.is_host_allowed(host) {
                Err("Host allowlist dışında.")
            } else {
                let api_key = req.headers().get("x-api-key").and_then(|v| v.to_str().ok());
                let auth = req.headers().get("authorization").and_then(|v| v.to_str().ok());
                cfg.authorize(api_key, auth)
            }
        }
    };

    match check {
        Ok(()) => next.run(req).await,
        Err(msg) => (StatusCode::UNAUTHORIZED, Json(json!({ "ok": false, "error": msg }))).into_response(),
    }
}

pub async fn api_remote_config_get() -> Json<Value> {
    let cfg = global_auth_config().read().unwrap_or_else(|e| e.into_inner());
    Json(json!({
        "ok": true,
        "enabled": cfg.enabled,
        "bind_lan": cfg.bind_lan,
        "disable_tools_remote": cfg.disable_tools_remote,
        "key_count": cfg.api_keys.len()
    }))
}

pub async fn api_remote_config_post(Json(body): Json<Value>) -> Json<Value> {
    let mut cfg = global_auth_config().write().unwrap_or_else(|e| e.into_inner());
    if let Some(en) = body.get("enabled").and_then(|v| v.as_bool()) {
        cfg.enabled = en;
    }
    if let Some(lan) = body.get("bind_lan").and_then(|v| v.as_bool()) {
        cfg.bind_lan = lan;
    }
    if let Some(dt) = body.get("disable_tools_remote").and_then(|v| v.as_bool()) {
        cfg.disable_tools_remote = dt;
    }
    let generated_key = if body.get("generate_key").and_then(|v| v.as_bool()) == Some(true) {
        Some(cfg.generate_api_key())
    } else {
        None
    };
    Json(json!({
        "ok": true,
        "enabled": cfg.enabled,
        "bind_lan": cfg.bind_lan,
        "disable_tools_remote": cfg.disable_tools_remote,
        "key_count": cfg.api_keys.len(),
        "new_api_key": generated_key
    }))
}

#[cfg(test)]
mod tests {
    use super::extract_host_only;

    #[test]
    fn extract_host_only_handles_ipv6_and_case() {
        assert_eq!(extract_host_only("[::1]:8765"), "::1");
        assert_eq!(extract_host_only("[::1]"), "::1");
        assert_eq!(extract_host_only("LOCALHOST:8765"), "localhost");
        assert_eq!(extract_host_only("127.0.0.1:8765"), "127.0.0.1");
        assert_eq!(extract_host_only("MyHost.local:443"), "myhost.local");
    }
}

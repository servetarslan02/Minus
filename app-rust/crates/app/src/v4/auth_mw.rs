//! Axum uzaktan erişim kimlik doğrulama, Origin/CSRF, CSP ve araç kısıtlama ara katmanı (`RemoteAuthConfig`).
//! Varsayılan olarak `enabled = false` (yerel tek kullanıcı `127.0.0.1` sıfır engel).

use axum::{
    extract::Request,
    http::{header::HeaderName, HeaderValue, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
    Json,
};
use minus_auth::RemoteAuthConfig;
use minus_core::AppPaths;
use serde_json::{json, Value};
use std::{
    fs,
    path::PathBuf,
    sync::{OnceLock, RwLock},
};

const CSP_POLICY: &str = "default-src 'self'; script-src 'self' 'unsafe-inline' 'unsafe-eval'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob: https:; media-src 'self' data: blob:; connect-src 'self' data: blob: ws: wss:; font-src 'self' data:; frame-ancestors 'self'";

fn auth_config_path() -> PathBuf {
    AppPaths::from_env().data_dir.join("auth.json")
}

fn load_auth_config() -> RemoteAuthConfig {
    let path = auth_config_path();
    let Ok(raw) = fs::read_to_string(&path) else {
        return RemoteAuthConfig::default();
    };
    serde_json::from_str::<RemoteAuthConfig>(&raw).unwrap_or_default()
}

fn save_auth_config(cfg: &RemoteAuthConfig) -> Result<(), String> {
    let path = auth_config_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("auth dizini oluşturulamadı: {e}"))?;
    }
    let payload = serde_json::to_string_pretty(cfg)
        .map_err(|e| format!("auth yapılandırması serileştirilemedi: {e}"))?;
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, &payload).map_err(|e| format!("geçici auth dosyası yazılamadı: {e}"))?;
    if fs::rename(&tmp, &path).is_err() {
        fs::write(&path, &payload).map_err(|e| format!("auth dosyası yazılamadı: {e}"))?;
        let _ = fs::remove_file(&tmp);
    }
    Ok(())
}

pub fn global_auth_config() -> &'static RwLock<RemoteAuthConfig> {
    static CFG: OnceLock<RwLock<RemoteAuthConfig>> = OnceLock::new();
    CFG.get_or_init(|| RwLock::new(load_auth_config()))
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

pub fn is_allowed_origin(origin: &str) -> bool {
    let trimmed = origin.trim();
    let Some((scheme, rest)) = trimmed.split_once("://") else {
        return false;
    };
    if !matches!(scheme.to_ascii_lowercase().as_str(), "http" | "https") {
        return false;
    }
    let authority = rest.split('/').next().unwrap_or("");
    let host = extract_host_only(authority);
    if matches!(host.as_str(), "127.0.0.1" | "localhost" | "::1") {
        // Aktif sunucu portu biliniyorsa yalnızca o port (ve Vite dev 5173/5174) kabul edilir;
        // yerel makinedeki ilgisiz portlardaki sayfalardan çapraz köken POST saldırısını engeller.
        if let Some(active_port) = crate::server::actual_web_port() {
            let port_opt = if let Some(rest_v6) = authority.strip_prefix('[') {
                rest_v6.split_once("]:").and_then(|(_, p)| p.parse::<u16>().ok())
            } else {
                authority.rsplit_once(':').and_then(|(_, p)| p.parse::<u16>().ok())
            };
            if let Some(p) = port_opt {
                return p == active_port || p == 5173 || p == 5174;
            }
        }
        return true;
    }
    let cfg = global_auth_config().read().unwrap_or_else(|e| e.into_inner());
    cfg.enabled && cfg.is_host_allowed(authority)
}

pub(crate) fn is_tool_execution_path(path: &str) -> bool {
    matches!(
        path,
        "/api/shell"
            | "/api/tools/call"
            | "/api/mcp/call"
            | "/api/mcps"
            | "/api/unity/call"
            | "/api/chat/compare"
            | "/api/battle/compare"
            | "/api/file"
            | "/api/local-media"
            | "/api/local-image"
            | "/api/reveal-file"
            | "/api/agent/control"
            | "/api/models/server"
            | "/api/strata/server"
            | "/api/scheduled-tasks"
            | "/mcp"
    ) || path.starts_with("/api/file/")
        || path.starts_with("/api/hooks/")
        || path.starts_with("/api/remote/")
        || path.starts_with("/api/mcp/")
        || path.starts_with("/api/mcps/")
        || path.starts_with("/api/cloud/")
        || path.starts_with("/api/workspace/")
        || path.starts_with("/api/project/git")
        || path.starts_with("/api/browser/")
        || path.starts_with("/api/cdp/")
        || (path.starts_with("/api/sessions/") && path.ends_with("/send"))
}

fn attach_security_headers(mut resp: Response) -> Response {
    let headers = resp.headers_mut();
    headers.entry(HeaderName::from_static("content-security-policy"))
        .or_insert_with(|| HeaderValue::from_static(CSP_POLICY));
    headers.entry(HeaderName::from_static("x-content-type-options"))
        .or_insert_with(|| HeaderValue::from_static("nosniff"));
    headers.entry(HeaderName::from_static("referrer-policy"))
        .or_insert_with(|| HeaderValue::from_static("no-referrer"));
    resp
}

pub async fn remote_auth_middleware(req: Request, next: Next) -> Response {
    let path = req.uri().path().to_string();
    let is_protected = path.starts_with("/api/")
        || path.starts_with("/v1/")
        || path.starts_with("/lean/v1/")
        || path == "/mcp";
    if !is_protected || path == "/api/ping" || path == "/api/capabilities" {
        return attach_security_headers(next.run(req).await);
    }

    if let Some(origin) = req.headers().get("origin").and_then(|v| v.to_str().ok())
        && !origin.trim().is_empty() && !is_allowed_origin(origin) {
            return attach_security_headers(
                (
                    StatusCode::FORBIDDEN,
                    Json(json!({ "ok": false, "error": "Origin izin listesi dışında." })),
                )
                    .into_response(),
            );
        }

    let check: Result<(), (StatusCode, &'static str)> = {
        let cfg = global_auth_config().read().unwrap_or_else(|e| e.into_inner());
        let host = req.headers().get("host").and_then(|v| v.to_str().ok()).unwrap_or("");
        let host_only = extract_host_only(host);
        if !cfg.enabled {
            // DNS rebinding koruması: uzaktan erişim kapalıyken bile Host başlığı yalnızca yerel loopback olabilir.
            if !host.is_empty() && !matches!(host_only.as_str(), "127.0.0.1" | "localhost" | "::1") {
                Err((StatusCode::FORBIDDEN, "DNS rebinding engeli: yalnızca yerel Host başlığına izin verilir."))
            } else {
                Ok(())
            }
        } else {
            let forwarded = req.headers().contains_key("x-forwarded-for")
                || req.headers().contains_key("x-real-ip")
                || req.headers().contains_key("forwarded")
                || req.headers().contains_key("cf-connecting-ip");
            let peer_is_loopback = req
                .extensions()
                .get::<axum::extract::ConnectInfo<std::net::SocketAddr>>()
                .map(|ci| ci.0.ip().is_loopback())
                .unwrap_or(!cfg.bind_lan);
            let is_direct_local = !forwarded
                && peer_is_loopback
                && matches!(host_only.as_str(), "127.0.0.1" | "localhost" | "::1");
            if is_direct_local {
                Ok(())
            } else if !host.is_empty() && !cfg.is_host_allowed(host) {
                Err((StatusCode::UNAUTHORIZED, "Host allowlist dışında."))
            } else {
                let api_key = req.headers().get("x-api-key").and_then(|v| v.to_str().ok());
                let auth = req.headers().get("authorization").and_then(|v| v.to_str().ok());
                match cfg.authorize(api_key, auth) {
                    Err(msg) => Err((StatusCode::UNAUTHORIZED, msg)),
                    Ok(()) => {
                        if cfg.disable_tools_remote && is_tool_execution_path(&path) {
                            Err((
                                StatusCode::FORBIDDEN,
                                "Uzaktan erişimde araç çalıştırma kapalı (disable_tools_remote).",
                            ))
                        } else {
                            Ok(())
                        }
                    }
                }
            }
        }
    };

    let resp = match check {
        Ok(()) => next.run(req).await,
        Err((status, msg)) => {
            (status, Json(json!({ "ok": false, "error": msg }))).into_response()
        }
    };
    attach_security_headers(resp)
}

pub async fn api_remote_config_get() -> Json<Value> {
    let cfg = global_auth_config().read().unwrap_or_else(|e| e.into_inner());
    let active_bind_lan = crate::server::actual_bind_lan();
    Json(json!({
        "ok": true,
        "enabled": cfg.enabled,
        "bind_lan": cfg.bind_lan,
        "active_bind_lan": active_bind_lan,
        "restart_required": cfg.bind_lan != active_bind_lan,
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
    let persisted = save_auth_config(&cfg).is_ok();
    let active_bind_lan = crate::server::actual_bind_lan();
    Json(json!({
        "ok": true,
        "enabled": cfg.enabled,
        "bind_lan": cfg.bind_lan,
        "active_bind_lan": active_bind_lan,
        "restart_required": cfg.bind_lan != active_bind_lan,
        "disable_tools_remote": cfg.disable_tools_remote,
        "key_count": cfg.api_keys.len(),
        "new_api_key": generated_key,
        "persisted": persisted
    }))
}

#[cfg(test)]
mod tests {
    use super::{extract_host_only, is_allowed_origin, is_tool_execution_path};

    #[test]
    fn extract_host_only_handles_ipv6_and_case() {
        assert_eq!(extract_host_only("[::1]:8765"), "::1");
        assert_eq!(extract_host_only("[::1]"), "::1");
        assert_eq!(extract_host_only("LOCALHOST:8765"), "localhost");
        assert_eq!(extract_host_only("127.0.0.1:8765"), "127.0.0.1");
        assert_eq!(extract_host_only("MyHost.local:443"), "myhost.local");
    }

    #[test]
    fn allowed_origin_permits_loopback_and_blocks_external() {
        let local_ip = format!("{}://{}", "http", "127.0.0.1:8765");
        let local_host = format!("{}://{}", "http", "localhost:5173");
        let local_v6 = format!("{}://{}", "http", "[::1]:8765");
        let external = format!("{}://{}", "https", "evil.example.invalid");
        assert!(is_allowed_origin(&local_ip));
        assert!(is_allowed_origin(&local_host));
        assert!(is_allowed_origin(&local_v6));
        assert!(!is_allowed_origin(&external));
        assert!(!is_allowed_origin("null"));
    }

    #[test]
    fn tool_execution_paths_match_expected_endpoints() {
        assert!(is_tool_execution_path("/api/shell"));
        assert!(is_tool_execution_path("/api/tools/call"));
        assert!(is_tool_execution_path("/api/hooks/check-shell"));
        assert!(is_tool_execution_path("/mcp"));
        assert!(!is_tool_execution_path("/api/ping"));
        assert!(!is_tool_execution_path("/api/sessions"));
    }
}

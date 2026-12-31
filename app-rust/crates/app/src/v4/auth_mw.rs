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

#[cfg(not(debug_assertions))]
const CSP_POLICY: &str = "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob: https:; media-src 'self' data: blob:; connect-src 'self' data: blob: ws: wss:; font-src 'self' data:; object-src 'none'; base-uri 'self'; frame-ancestors 'self'";
#[cfg(debug_assertions)]
const CSP_POLICY: &str = "default-src 'self'; script-src 'self' 'unsafe-inline' 'unsafe-eval'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob: https:; media-src 'self' data: blob:; connect-src 'self' data: blob: ws: wss:; font-src 'self' data:; object-src 'none'; base-uri 'self'; frame-ancestors 'self'";

fn auth_config_path() -> PathBuf {
    AppPaths::from_env().data_dir.join("auth.json")
}

pub(crate) fn parse_auth_config_raw(raw: &str) -> RemoteAuthConfig {
    match serde_json::from_str::<RemoteAuthConfig>(raw) {
        Ok(cfg) => cfg,
        Err(e) => {
            eprintln!(
                "[minus] UYARI: auth.json ayrıştırılamadı, güvenli kilitli (fail-closed) moda geçildi: {e}"
            );
            RemoteAuthConfig {
                enabled: true,
                bind_lan: false,
                disable_tools_remote: true,
                ..Default::default()
            }
        }
    }
}

fn load_auth_config() -> RemoteAuthConfig {
    let path = auth_config_path();
    let Ok(raw) = fs::read_to_string(&path) else {
        return RemoteAuthConfig::default();
    };
    parse_auth_config_raw(&raw)
}

fn save_auth_config(cfg: &RemoteAuthConfig) -> Result<(), String> {
    use std::io::Write as _;
    use std::sync::atomic::{AtomicU64, Ordering};
    static AUTH_TMP_SEQ: AtomicU64 = AtomicU64::new(1);

    let path = auth_config_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("auth dizini oluşturulamadı: {e}"))?;
    }
    let payload = serde_json::to_string_pretty(cfg)
        .map_err(|e| format!("auth yapılandırması serileştirilemedi: {e}"))?;
    let seq = AUTH_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let tmp = path.with_file_name(format!("auth.json.tmp.{pid}.{seq}"));
    let write_res = (|| -> std::io::Result<()> {
        let mut opts = fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut f = opts.open(&tmp)?;
        f.write_all(payload.as_bytes())?;
        f.sync_all()?;
        Ok(())
    })();
    if let Err(e) = write_res {
        let _ = fs::remove_file(&tmp);
        return Err(format!("geçici auth dosyası yazılamadı: {e}"));
    }
    if let Err(e) = fs::rename(&tmp, &path) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("auth dosyası atomik olarak kaydedilemedi: {e}"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

pub fn global_auth_config() -> &'static RwLock<RemoteAuthConfig> {
    static CFG: OnceLock<RwLock<RemoteAuthConfig>> = OnceLock::new();
    CFG.get_or_init(|| RwLock::new(load_auth_config()))
}

pub const INTERNAL_RECALL_HEADER: &str = "x-minus-internal-recall";

/// Süreç içi loopback arka plan hatırlatması (recall) için yalnızca bellekte yaşayan 256-bit CSPRNG belirteci.
pub fn internal_recall_token() -> &'static str {
    static TOK: OnceLock<String> = OnceLock::new();
    TOK.get_or_init(|| {
        minus_auth::generate_ephemeral_secret().unwrap_or_else(|_| {
            let pid = std::process::id();
            let ns = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            minus_auth::hash_api_key(&format!("fallback-recall-{pid}-{ns}"))
        })
    })
}

fn is_valid_internal_recall(path: &str, method: &axum::http::Method, host_only: &str, req: &Request) -> bool {
    if *method != axum::http::Method::POST {
        return false;
    }
    if !matches!(host_only, "127.0.0.1" | "localhost" | "::1") {
        return false;
    }
    let Some(rest) = path.strip_prefix("/api/sessions/") else {
        return false;
    };
    let Some(sid) = rest.strip_suffix("/send") else {
        return false;
    };
    if sid.is_empty() || sid.contains('/') {
        return false;
    }
    if req.headers().get("origin").is_some() {
        return false;
    }
    let Some(provided) = req
        .headers()
        .get(INTERNAL_RECALL_HEADER)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return false;
    };
    minus_auth::constant_time_eq(provided.as_bytes(), internal_recall_token().as_bytes())
}

pub(crate) fn extract_host_only(host: &str) -> String {
    let trimmed = host.trim();
    if trimmed.is_empty()
        || trimmed.contains('@')
        || trimmed.contains('\\')
        || trimmed.contains('?')
        || trimmed.contains('#')
        || trimmed.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return String::new();
    }
    let inner = if let Some(rest) = trimmed.strip_prefix('[') {
        let Some((ipv6, tail)) = rest.split_once(']') else {
            return String::new();
        };
        if !tail.is_empty()
            && !tail
                .strip_prefix(':')
                .is_some_and(|p| !p.is_empty() && p.parse::<u16>().is_ok())
        {
            return String::new();
        }
        ipv6
    } else {
        match trimmed.split_once(':') {
            Some((h, p)) if !p.is_empty() && p.parse::<u16>().is_ok() => h,
            Some(_) => return String::new(),
            None => trimmed,
        }
    };
    inner.trim().to_ascii_lowercase()
}

pub fn is_allowed_origin(origin: &str) -> bool {
    is_allowed_origin_with_port(origin, crate::server::actual_web_port())
}

pub(crate) fn is_allowed_origin_with_port(origin: &str, active_port_opt: Option<u16>) -> bool {
    let trimmed = origin.trim();
    if trimmed.is_empty()
        || trimmed.contains('@')
        || trimmed.contains('\\')
        || trimmed.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return false;
    }
    let Ok(parsed) = reqwest::Url::parse(trimmed) else {
        return false;
    };
    if !matches!(parsed.scheme(), "http" | "https") {
        return false;
    }
    if !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.query().is_some()
        || parsed.fragment().is_some()
        || !matches!(parsed.path(), "" | "/")
    {
        return false;
    }
    let Some(host_raw) = parsed.host_str() else {
        return false;
    };
    let host = host_raw.trim_start_matches('[').trim_end_matches(']').to_ascii_lowercase();
    if matches!(host.as_str(), "127.0.0.1" | "localhost" | "::1") {
        // Aktif sunucu portu bilinmiyorsa fail-closed (false) davran.
        let Some(active_port) = active_port_opt else {
            return false;
        };
        let port_opt = parsed.port_or_known_default();
        let allow_dev_ports = cfg!(debug_assertions)
            || std::env::var("MINUS_ALLOW_DEV_ORIGINS").ok().as_deref() == Some("1");
        return matches!(port_opt, Some(p) if p == active_port || (allow_dev_ports && (p == 5173 || p == 5174)));
    }
    let authority = match parsed.port() {
        Some(p) => format!("{host_raw}:{p}"),
        None => host_raw.to_string(),
    };
    let cfg = global_auth_config().read().unwrap_or_else(|e| e.into_inner());
    cfg.enabled && cfg.is_host_allowed(&authority)
}

pub(crate) fn is_tool_execution_path(path: &str) -> bool {
    matches!(
        path,
        "/api/shell"
            | "/api/tools/call"
            | "/api/tools/cache/clear"
            | "/api/mcp/call"
            | "/api/mcps"
            | "/api/unity/call"
            | "/api/chat/compare"
            | "/api/battle/compare"
            | "/api/eval/run"
            | "/api/file"
            | "/api/file-history"
            | "/api/local-media"
            | "/api/local-image"
            | "/api/reveal-file"
            | "/api/agent/control"
            | "/api/dialog/pick"
            | "/api/audio/control"
            | "/api/models/server"
            | "/api/models/ini"
            | "/api/models/configure"
            | "/api/strata/server"
            | "/api/scheduled-tasks"
            | "/api/upload-drop"
            | "/api/undo/revert-files"
            | "/api/maintenance"
            | "/api/backup"
            | "/api/config"
            | "/api/skills"
            | "/api/logs"
            | "/api/hooks"
            | "/api/notes"
            | "/api/todos"
            | "/api/memory/backup"
            | "/api/memory/prune"
            | "/api/memory/global-summary"
            | "/api/sessions/retention"
            | "/api/sessions/clean-images"
            | "/api/rag/sync-folder"
            | "/api/rag/search"
            | "/api/rag/stats"
            | "/api/rag/ingest"
            | "/api/rag/ingest-file"
            | "/api/rag/archive-sessions"
            | "/api/rag/embed/config"
            | "/api/rag/embed/control"
            | "/api/rag/embed/test"
            | "/api/notes/search"
            | "/api/sessions/search"
            | "/api/file-history/diff"
            | "/api/memory"
            | "/api/monitor"
            | "/api/library/templates"
            | "/api/characters"
            | "/api/agents/launch-profile"
            | "/api/youtube/transcript"
            | "/api/chat/extract-attachment"
            | "/api/tool-tasks"
            | "/api/web-search"
            | "/api/research/run"
            | "/mcp"
    ) || path.starts_with("/api/file/")
        || path.starts_with("/api/monitor/")
        || path.starts_with("/api/library/")
        || path.starts_with("/api/characters/")
        || path.starts_with("/api/file-history/")
        || path.starts_with("/api/audio/")
        || path.starts_with("/api/queue/")
        || path.starts_with("/api/hooks/")
        || path.starts_with("/api/notes/")
        || path.starts_with("/api/todos/")
        || path.starts_with("/api/tools/cache/")
        || path.starts_with("/api/remote/")
        || path.starts_with("/api/mcp/")
        || path.starts_with("/api/mcps/")
        || path.starts_with("/api/cloud/")
        || path.starts_with("/api/workspace/")
        || path.starts_with("/api/project/git")
        || path.starts_with("/api/browser/")
        || path.starts_with("/api/cdp/")
        || path.starts_with("/api/kaggle/")
        || path.starts_with("/api/scheduled-tasks/")
        || path.starts_with("/api/strata/")
        || path.starts_with("/api/maintenance/")
        || path.starts_with("/api/engine/kv-slot/")
        || path.starts_with("/api/tool-tasks/")
        || path.starts_with("/api/logs/")
        || path.starts_with("/api/unity/")
        || path.starts_with("/api/memory/")
        || path.starts_with("/v1/")
        || path.starts_with("/lean/v1/")
        || path.starts_with("/mcp/")
        || path.starts_with("/api/skills/")
        || path.starts_with("/api/system/")
        || (path.starts_with("/api/sessions/")
            && (path.ends_with("/send")
                || path.ends_with("/truncate")
                || path.ends_with("/compact")
                || path.ends_with("/fork")))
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
    let cfg = global_auth_config().read().unwrap_or_else(|e| e.into_inner()).clone();
    remote_auth_middleware_with_cfg(req, next, &cfg).await
}

pub(crate) async fn remote_auth_middleware_with_cfg(
    req: Request,
    next: Next,
    cfg: &RemoteAuthConfig,
) -> Response {
    let path = req.uri().path().to_string();
    let method = req.method().clone();
    let is_protected = path.starts_with("/api/")
        || path.starts_with("/v1/")
        || path.starts_with("/lean/v1/")
        || path == "/mcp"
        || path.starts_with("/mcp/")
        || path == "/metrics";
    if !is_protected || path == "/api/ping" {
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

    let is_mutating_method = matches!(
        method,
        axum::http::Method::POST | axum::http::Method::PUT | axum::http::Method::DELETE | axum::http::Method::PATCH
    );
    if is_mutating_method
        && req.headers().get("origin").is_none()
        && let Some(sfs) = req.headers().get("sec-fetch-site").and_then(|v| v.to_str().ok())
        && sfs.trim().eq_ignore_ascii_case("cross-site")
    {
        return attach_security_headers(
            (
                StatusCode::FORBIDDEN,
                Json(json!({ "ok": false, "error": "Cross-site mutating istek engellendi (Sec-Fetch-Site)." })),
            )
                .into_response(),
        );
    }

    let check: Result<(), (StatusCode, &'static str)> = {
        let host = req.headers().get("host").and_then(|v| v.to_str().ok()).unwrap_or("");
        let host_only = extract_host_only(host);
        if host.is_empty() || host_only.is_empty() {
            Err((StatusCode::FORBIDDEN, "Geçersiz veya boş Host başlığı."))
        } else if path == "/api/capabilities" {
            // /api/capabilities için yalnızca Host/Origin doğrulaması zorunludur; kimlik doğrulama gerekmez
            // ancak uzaktan erişim kapalıyken yalnızca yerel Host başlığına izin verilir.
            if !cfg.enabled && !cfg.bind_lan && !matches!(host_only.as_str(), "127.0.0.1" | "localhost" | "::1") {
                Err((StatusCode::FORBIDDEN, "DNS rebinding engeli: yalnızca yerel Host başlığına izin verilir."))
            } else if (cfg.enabled || cfg.bind_lan) && !cfg.is_host_allowed(host) {
                Err((StatusCode::UNAUTHORIZED, "Host allowlist dışında."))
            } else {
                Ok(())
            }
        } else if !cfg.enabled && !cfg.bind_lan {
            // DNS rebinding koruması: uzaktan erişim ve LAN bind kapalıyken Host başlığı yalnızca yerel loopback olabilir.
            if !matches!(host_only.as_str(), "127.0.0.1" | "localhost" | "::1") {
                Err((StatusCode::FORBIDDEN, "DNS rebinding engeli: yalnızca yerel Host başlığına izin verilir."))
            } else {
                Ok(())
            }
        } else if is_valid_internal_recall(&path, &method, &host_only, &req) {
            Ok(())
        } else if !cfg.is_host_allowed(host) {
            Err((StatusCode::UNAUTHORIZED, "Host allowlist dışında."))
        } else {
            let api_key = req.headers().get("x-api-key").and_then(|v| v.to_str().ok());
            let auth = req.headers().get("authorization").and_then(|v| v.to_str().ok());
            match cfg.authorize(api_key, auth) {
                Err(msg) => Err((StatusCode::UNAUTHORIZED, msg)),
                Ok(()) => {
                    let is_mutating_protected = is_mutating_method
                        && (path.starts_with("/api/")
                            || path == "/mcp"
                            || path.starts_with("/mcp/")
                            || path.starts_with("/v1/")
                            || path.starts_with("/lean/v1/"));
                    if cfg.disable_tools_remote && (is_tool_execution_path(&path) || is_mutating_protected) {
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

pub async fn api_remote_config_post(Json(body): Json<Value>) -> Response {
    static CONFIG_WRITE_LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
    let _write_guard = CONFIG_WRITE_LOCK
        .get_or_init(|| tokio::sync::Mutex::new(()))
        .lock()
        .await;

    let (next_cfg, generated_key) = {
        let mut candidate = global_auth_config()
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        if let Some(en) = body.get("enabled").and_then(|v| v.as_bool()) {
            candidate.enabled = en;
        }
        if let Some(lan) = body.get("bind_lan").and_then(|v| v.as_bool()) {
            candidate.bind_lan = lan;
        }
        if let Some(dt) = body.get("disable_tools_remote").and_then(|v| v.as_bool()) {
            candidate.disable_tools_remote = dt;
        }
        let generated_key = if body.get("generate_key").and_then(|v| v.as_bool()) == Some(true) {
            if candidate.api_keys.len() >= 32 {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({
                        "ok": false,
                        "error": "En fazla 32 API anahtarı oluşturulabilir."
                    })),
                )
                    .into_response();
            }
            Some(candidate.generate_api_key())
        } else {
            None
        };
        (candidate, generated_key)
    };

    let enabled = next_cfg.enabled;
    let bind_lan = next_cfg.bind_lan;
    let disable_tools_remote = next_cfg.disable_tools_remote;
    let key_count = next_cfg.api_keys.len();

    let to_save = next_cfg.clone();
    let save_res = tokio::task::spawn_blocking(move || save_auth_config(&to_save))
        .await
        .unwrap_or_else(|e| Err(format!("auth kayıt görevi başarısız: {e}")));

    let active_bind_lan = crate::server::actual_bind_lan();
    match save_res {
        Ok(()) => {
            *global_auth_config().write().unwrap_or_else(|e| e.into_inner()) = next_cfg;
            Json(json!({
                "ok": true,
                "enabled": enabled,
                "bind_lan": bind_lan,
                "active_bind_lan": active_bind_lan,
                "restart_required": bind_lan != active_bind_lan,
                "disable_tools_remote": disable_tools_remote,
                "key_count": key_count,
                "new_api_key": generated_key,
                "persisted": true
            }))
            .into_response()
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({
                "ok": false,
                "error": e,
                "persisted": false
            })),
        )
            .into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::{extract_host_only, is_allowed_origin_with_port, is_tool_execution_path, parse_auth_config_raw};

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
        assert!(is_allowed_origin_with_port(&local_ip, Some(8765)));
        assert!(!is_allowed_origin_with_port(&local_ip, None), "fail-closed when actual_web_port is None");
        if cfg!(debug_assertions) {
            assert!(is_allowed_origin_with_port(&local_host, Some(8765)));
        }
        assert!(is_allowed_origin_with_port(&local_v6, Some(8765)));
        assert!(!is_allowed_origin_with_port(&external, Some(8765)));
        assert!(!is_allowed_origin_with_port("null", Some(8765)));
    }

    #[test]
    fn tool_execution_paths_match_expected_endpoints() {
        assert!(is_tool_execution_path("/api/shell"));
        assert!(is_tool_execution_path("/api/tools/call"));
        assert!(is_tool_execution_path("/api/hooks/check-shell"));
        assert!(is_tool_execution_path("/api/kaggle/jobs"));
        assert!(is_tool_execution_path("/api/upload-drop"));
        assert!(is_tool_execution_path("/api/undo/revert-files"));
        assert!(is_tool_execution_path("/api/scheduled-tasks/run"));
        assert!(is_tool_execution_path("/api/config"));
        assert!(is_tool_execution_path("/api/skills/test"));
        assert!(is_tool_execution_path("/api/file-history"));
        assert!(is_tool_execution_path("/api/file-history/undo"));
        assert!(is_tool_execution_path("/api/maintenance/backup-all"));
        assert!(is_tool_execution_path("/api/strata/scan"));
        assert!(is_tool_execution_path("/api/models/configure"));
        assert!(is_tool_execution_path("/api/dialog/pick"));
        assert!(is_tool_execution_path("/api/logs/server.log"));
        assert!(is_tool_execution_path("/api/engine/kv-slot/save"));
        assert!(is_tool_execution_path("/api/notes"));
        assert!(is_tool_execution_path("/api/notes/gizli.md"));
        assert!(is_tool_execution_path("/api/todos/clear"));
        assert!(is_tool_execution_path("/api/tools/cache/clear"));
        assert!(is_tool_execution_path("/api/hooks"));
        assert!(is_tool_execution_path("/api/sessions/s1/truncate"));
        assert!(is_tool_execution_path("/api/sessions/s1/compact"));
        assert!(is_tool_execution_path("/api/sessions/s1/fork"));
        assert!(is_tool_execution_path("/api/agents/launch-profile"));
        assert!(is_tool_execution_path("/api/audio/stt"));
        assert!(is_tool_execution_path("/api/youtube/transcript"));
        assert!(is_tool_execution_path("/api/chat/extract-attachment"));
        assert!(is_tool_execution_path("/api/rag/ingest"));
        assert!(is_tool_execution_path("/api/rag/archive-sessions"));
        assert!(is_tool_execution_path("/api/queue/status"));
    }

    #[test]
    fn corrupt_auth_json_fails_closed() {
        let cfg = parse_auth_config_raw("{ bozuk json ");
        assert!(cfg.enabled);
        assert!(!cfg.bind_lan);
        assert!(cfg.disable_tools_remote);
        assert!(cfg.api_keys.is_empty());
        assert!(is_tool_execution_path("/mcp"));
        assert!(is_tool_execution_path("/api/monitor"));
        assert!(is_tool_execution_path("/api/monitor/replay/42"));
        assert!(is_tool_execution_path("/api/rag/embed/test"));
        assert!(is_tool_execution_path("/api/library/templates"));
        assert!(is_tool_execution_path("/api/characters"));
        assert!(!is_tool_execution_path("/api/ping"));
        assert!(!is_tool_execution_path("/api/sessions"));
        #[cfg(not(debug_assertions))]
        assert!(!super::CSP_POLICY.contains("'unsafe-eval'"));
    }

    #[test]
    fn origin_and_host_parsers_block_userinfo_backslash_and_junk() {
        use super::{extract_host_only, is_allowed_origin};
        assert_eq!(extract_host_only("127.0.0.1@evil.com:8765"), "");
        assert_eq!(extract_host_only("localhost\\evil.com"), "");
        assert_eq!(extract_host_only("[::1]junk"), "");
        assert_eq!(extract_host_only("127.0.0.1:abc"), "");
        assert_eq!(extract_host_only("127.0.0.1:8765"), "127.0.0.1");
        assert_eq!(extract_host_only("[::1]:8765"), "::1");

        assert!(!is_allowed_origin("http://127.0.0.1@evil.com:8765"));
        assert!(!is_allowed_origin("http://localhost:8765@evil.com"));
        assert!(!is_allowed_origin("http://127.0.0.1\\evil.com:8765"));
        assert!(!is_allowed_origin("http://127.0.0.1:8765/api/status"));
        assert!(!is_allowed_origin("http://127.0.0.1:8765?foo=bar"));
        assert!(!is_allowed_origin("javascript:alert(1)"));
    }

    #[tokio::test]
    async fn remote_auth_middleware_returns_403_on_userinfo_origin_and_bad_hosts() {
        use axum::{routing::get, Router};

        let app = Router::new()
            .route("/api/sessions", get(|| async { "ok" }))
            .layer(axum::middleware::from_fn(super::remote_auth_middleware));

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let srv = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        async fn send_raw(addr: std::net::SocketAddr, req: &str) -> String {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            let mut s = tokio::net::TcpStream::connect(addr).await.unwrap();
            s.write_all(req.as_bytes()).await.unwrap();
            let mut buf = Vec::new();
            let _ = tokio::time::timeout(std::time::Duration::from_secs(2), s.read_to_end(&mut buf)).await;
            String::from_utf8_lossy(&buf).into_owned()
        }

        // 1. Userinfo (@) içeren Origin -> 403
        let r1 = send_raw(
            addr,
            &format!("GET /api/sessions HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nOrigin: http://127.0.0.1@evil.com:{}\r\nConnection: close\r\n\r\n", addr.port(), addr.port()),
        ).await;
        assert!(r1.starts_with("HTTP/1.1 403"), "userinfo Origin 403 dönmeli: {r1}");

        // 2. Userinfo (@) içeren Host -> 403
        let r2 = send_raw(
            addr,
            "GET /api/sessions HTTP/1.1\r\nHost: 127.0.0.1@evil.com\r\nConnection: close\r\n\r\n",
        ).await;
        assert!(r2.starts_with("HTTP/1.1 403"), "userinfo Host 403 dönmeli: {r2}");

        // 3. Boş Host (HTTP/1.0) -> 403
        let r3 = send_raw(
            addr,
            "GET /api/sessions HTTP/1.0\r\n\r\n",
        ).await;
        assert!(r3.starts_with("HTTP/1.1 403") || r3.starts_with("HTTP/1.0 403"), "boş Host 403 dönmeli: {r3}");

        // 4. Bozuk IPv6 Host -> 403
        let r4 = send_raw(
            addr,
            "GET /api/sessions HTTP/1.1\r\nHost: [::1]junk\r\nConnection: close\r\n\r\n",
        ).await;
        assert!(r4.starts_with("HTTP/1.1 403"), "bozuk IPv6 Host 403 dönmeli: {r4}");

        srv.abort();
    }

    #[tokio::test]
    async fn destructive_internal_recall_auth_blocks_sha256_hash_forged_headers_and_allows_loopback_send() {
        use axum::{routing::post, Router};
        use std::sync::Arc;

        let mut cfg = minus_auth::RemoteAuthConfig {
            enabled: true,
            bind_lan: false,
            disable_tools_remote: true,
            ..Default::default()
        };
        let raw_key = cfg.generate_api_key().expect("api key üretilmeli");
        let stored_hash = cfg.api_keys.iter().next().expect("hash kaydedilmeli").clone();
        assert!(stored_hash.starts_with("sha256:"), "api_keys hash formatında olmalı: {stored_hash}");

        let cfg = Arc::new(cfg);
        let cfg_mw = cfg.clone();
        let app = Router::new()
            .route("/api/sessions/{sid}/send", post(|| async { "recall_ok" }))
            .route("/api/shell", post(|| async { "shell_ok" }))
            .layer(axum::middleware::from_fn(move |req, next| {
                let c = cfg_mw.clone();
                async move { super::remote_auth_middleware_with_cfg(req, next, &c).await }
            }));

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let srv = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        async fn send_raw(addr: std::net::SocketAddr, req: &str) -> String {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            let mut s = tokio::net::TcpStream::connect(addr).await.unwrap();
            s.write_all(req.as_bytes()).await.unwrap();
            let mut buf = Vec::new();
            let _ = tokio::time::timeout(std::time::Duration::from_secs(2), s.read_to_end(&mut buf)).await;
            String::from_utf8_lossy(&buf).into_owned()
        }

        let port = addr.port();
        let tok = super::internal_recall_token();
        let hdr = super::INTERNAL_RECALL_HEADER;

        // 1. Eski bozuk davranış: api_keys içindeki sha256:... hash'i Bearer olarak gönderilirse 401 dönmeli
        let r_hash = send_raw(
            addr,
            &format!("POST /api/sessions/s1/send HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {stored_hash}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"),
        ).await;
        assert!(r_hash.starts_with("HTTP/1.1 401"), "sha256 hash Bearer 401 dönmeli: {r_hash}");

        // 2. Ham geçerli API anahtarı bile disable_tools_remote=true iken /send'de 403 dönmeli
        let r_raw_key = send_raw(
            addr,
            &format!("POST /api/sessions/s1/send HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {raw_key}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"),
        ).await;
        assert!(r_raw_key.starts_with("HTTP/1.1 403"), "disable_tools_remote=true iken uzaktan /send 403 dönmeli: {r_raw_key}");

        // 3. Yanlış internal recall belirteci -> 401
        let r_wrong = send_raw(
            addr,
            &format!("POST /api/sessions/s1/send HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n{hdr}: yanlis_belirtec\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"),
        ).await;
        assert!(r_wrong.starts_with("HTTP/1.1 401"), "yanlış recall token 401 dönmeli: {r_wrong}");

        // 4. Geçerli belirteç ama loopback dışı Host -> 401
        let r_host = send_raw(
            addr,
            &format!("POST /api/sessions/s1/send HTTP/1.1\r\nHost: evil.example.invalid:{port}\r\n{hdr}: {tok}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"),
        ).await;
        assert!(r_host.starts_with("HTTP/1.1 401"), "loopback dışı Host 401 dönmeli: {r_host}");

        // 5. Geçerli belirteç ama tarayıcı Origin başlığı var -> 401 veya 403
        let r_origin = send_raw(
            addr,
            &format!("POST /api/sessions/s1/send HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: http://127.0.0.1:{port}\r\n{hdr}: {tok}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"),
        ).await;
        assert!(
            r_origin.starts_with("HTTP/1.1 401") || r_origin.starts_with("HTTP/1.1 403"),
            "Origin başlığı olan recall isteği reddedilmeli: {r_origin}"
        );

        // 6. Geçerli belirteç ama /api/shell gibi başka uç nokta -> 401
        let r_shell = send_raw(
            addr,
            &format!("POST /api/shell HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n{hdr}: {tok}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"),
        ).await;
        assert!(r_shell.starts_with("HTTP/1.1 401"), "recall belirteci /api/shell için 401 dönmeli: {r_shell}");

        // 7. Geçerli belirteç + loopback Host + Origin yok + POST /api/sessions/s1/send -> 200 OK
        let r_ok = send_raw(
            addr,
            &format!("POST /api/sessions/s1/send HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n{hdr}: {tok}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"),
        ).await;
        assert!(r_ok.starts_with("HTTP/1.1 200") && r_ok.contains("recall_ok"), "geçerli iç recall 200 dönmeli: {r_ok}");

        srv.abort();
    }
}

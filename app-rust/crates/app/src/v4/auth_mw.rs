//! Kimin içeri gireceği. Bu bilgisayardan gelen istek engelsizdir; dışarıdan gelen istek uzaktan erişimin açık olmasını ve
//! geçerli bir anahtar taşımasını gerektirir. Ayrımı istemcinin yazdığı `Host` değil, bağlantının adresi belirler.

use axum::{
    extract::{ConnectInfo, Request, State},
    http::{header, header::HeaderName, HeaderMap, HeaderValue, Method, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
    Json,
};
use minus_agent::AppState;
use minus_auth::{constant_time_eq, generate_ephemeral_secret, sha256_hex, RemoteAuthConfig};
use minus_core::AppPaths;
use serde_json::{json, Value};
use std::{
    net::{IpAddr, SocketAddr},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock, RwLock},
    time::{Duration, Instant},
};

#[cfg(not(debug_assertions))]
const CSP_POLICY: &str = "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob: https:; media-src 'self' data: blob:; connect-src 'self' data: blob: ws: wss:; font-src 'self' data:; object-src 'none'; base-uri 'self'; frame-ancestors 'self'";
#[cfg(debug_assertions)]
const CSP_POLICY: &str = "default-src 'self'; script-src 'self' 'unsafe-inline' 'unsafe-eval'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob: https:; media-src 'self' data: blob:; connect-src 'self' data: blob: ws: wss:; font-src 'self' data:; object-src 'none'; base-uri 'self'; frame-ancestors 'self'";

fn config_path(data_dir: &Path) -> PathBuf {
    data_dir.join("auth.json")
}

pub fn global_auth_config() -> &'static RwLock<RemoteAuthConfig> {
    static CONFIG: OnceLock<RwLock<RemoteAuthConfig>> = OnceLock::new();
    CONFIG.get_or_init(Default::default)
}

/// Kayıtlı ayarı açılışta, sunucu dinlemeye başlamadan okur.
pub fn load_auth_config(paths: &AppPaths) {
    *global_auth_config().write().unwrap_or_else(|e| e.into_inner()) = RemoteAuthConfig::load(&config_path(&paths.data_dir));
}

/// İsteğin geldiği yer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Caller {
    /// Bu bilgisayardaki uygulama ya da tarayıcı.
    Local,
    /// Ağdaki başka cihaz ya da bu bilgisayardaki bir tünel üzerinden gelen.
    Remote,
}

/// Tünel ve vekil sunucular isteği bu bilgisayardan iletir; gerçek istemciyi bu başlıklarla söylerler.
const FORWARDED_BY: &[&str] = &["forwarded", "x-forwarded-for", "x-forwarded-host", "x-real-ip", "cf-connecting-ip", "cf-ray", "tailscale-user-login"];

fn is_loopback_name(host: &str) -> bool {
    matches!(host, "127.0.0.1" | "localhost" | "::1")
}

/// Yerel sayılmak için bağlantı bu bilgisayardan gelmeli, adres çubuğunda yerel ad yazmalı ve arada vekil olmamalı.
/// Yerel adı koşul yapmak, kendi alan adını 127.0.0.1'e yönlendiren siteleri (DNS rebinding) dışarıda bırakır.
fn caller_of(peer: Option<IpAddr>, host: &str, headers: &HeaderMap) -> Caller {
    let from_here = peer.is_some_and(|ip| ip.to_canonical().is_loopback());
    if from_here && is_loopback_name(host) && !FORWARDED_BY.iter().any(|name| headers.contains_key(*name)) { Caller::Local } else { Caller::Remote }
}

fn text(headers: &HeaderMap, name: impl header::AsHeaderName) -> Option<&str> {
    headers.get(name).and_then(|v| v.to_str().ok()).map(str::trim).filter(|v| !v.is_empty())
}

pub(crate) fn extract_host_only(host: &str) -> String {
    let host = host.trim().to_ascii_lowercase();
    let is_port = |port: &str| port.parse::<u16>().is_ok() && port.bytes().all(|b| b.is_ascii_digit());
    let (name, port) = match host.strip_prefix('[').and_then(|rest| rest.split_once(']')) {
        Some((name, "")) => (name, None),
        Some((name, tail)) => match tail.strip_prefix(':') {
            Some(port) => (name, Some(port)),
            None => return String::new(),
        },
        None => host.split_once(':').map_or((host.as_str(), None), |(name, port)| (name, Some(port))),
    };
    let clean = name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | ':'));
    if clean && port.is_none_or(is_port) { name.to_string() } else { String::new() }
}

/// Başka kaynaktan istek kabul edilen sayfalar: yalnızca bu bilgisayardaki arayüz.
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
    if !is_loopback_name(&host) {
        return false;
    }
    // Sunucunun portu bilinmiyorsa kimseye izin verilmez.
    let Some(active_port) = active_port_opt else {
        return false;
    };
    let allow_dev_ports = cfg!(debug_assertions) || std::env::var("MINUS_ALLOW_DEV_ORIGINS").is_ok_and(|v| v == "1");
    matches!(parsed.port_or_known_default(), Some(p) if p == active_port || (allow_dev_ports && (p == 5173 || p == 5174)))
}

/// Sayfa, isteği gönderdiği adresten mi açılmış?
fn is_same_origin(origin: &str, host: &str) -> bool {
    origin.split_once("://").is_some_and(|(scheme, authority)| matches!(scheme, "http" | "https") && authority.eq_ignore_ascii_case(host))
}

/// Bilgisayarın her yerindeki dosyayı okuyan uçlar. Başka bir sitenin `<img>` etiketi `Origin` göndermez; okuma da olsa geri çevrilir.
fn reads_files(path: &str) -> bool {
    matches!(path, "/api/file" | "/api/local-image" | "/api/local-media")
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
            | "/api/open-file"
            | "/api/health-report"
            | "/api/dialog/pick"
            | "/api/audio/control"
            | "/api/models/server"
            | "/api/models/ini"
            | "/api/models/configure"
            | "/api/models/compaction"
            | "/api/strata/server"
            | "/api/scheduled-tasks"
            | "/api/upload-drop"
            | "/api/undo/revert-files"
            | "/api/maintenance"
            | "/api/backup"
            | "/api/config"
            | "/api/skills"
            | "/api/logs"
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

const COOKIE: &str = "minus_remote";

/// `<img>` ve `<audio>` istekleri başlık taşıyamaz. Anahtarla giren tarayıcıya verilen bu çerez yalnızca okumaya yarar;
/// Minus kapanınca ya da anahtar iptal edilince geçersiz olur ve anahtarı içermez.
fn cookie_for(key_hash: &str) -> Option<String> {
    static SECRET: OnceLock<Option<String>> = OnceLock::new();
    let secret = SECRET.get_or_init(|| generate_ephemeral_secret().ok()).as_ref()?;
    Some(sha256_hex(format!("{secret}:{key_hash}").as_bytes()))
}

fn has_cookie(headers: &HeaderMap, config: &RemoteAuthConfig) -> bool {
    let sent: Vec<&str> = headers.get_all(header::COOKIE).iter().filter_map(|v| v.to_str().ok()).flat_map(|v| v.split(';')).filter_map(|c| c.trim().strip_prefix(COOKIE)?.strip_prefix('=')).collect();
    !sent.is_empty() && config.api_keys.iter().filter_map(|hash| cookie_for(hash)).any(|good| sent.iter().any(|c| constant_time_eq(c.as_bytes(), good.as_bytes())))
}

/// Yanlış anahtar denemesini günlüğe yazar; aynı kaynaktan gelenleri dakikada bir kez.
fn note_wrong_key(peer: Option<IpAddr>, headers: &HeaderMap) {
    static LAST: Mutex<Option<(String, Instant)>> = Mutex::new(None);
    let forwarded = ["cf-connecting-ip", "x-real-ip", "x-forwarded-for"].iter().find_map(|name| text(headers, *name)?.split(',').next_back()?.trim().parse().ok());
    let source = forwarded.or(peer).map_or("bilinmeyen adres".to_string(), |ip: IpAddr| ip.to_string());
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if last.as_ref().is_none_or(|(seen, at)| *seen != source || at.elapsed() > Duration::from_secs(60)) {
        eprintln!("[minus] uzaktan erişim: {source} yanlış anahtarla denedi.");
        *last = Some((source, Instant::now()));
    }
}

struct Pass {
    caller: Caller,
    cookie: Option<String>,
}

fn judge(method: &Method, path: &str, headers: &HeaderMap, peer: Option<IpAddr>, config: &RemoteAuthConfig) -> Result<Pass, (StatusCode, String)> {
    let deny = |status: StatusCode, why: &str| Err((status, why.to_string()));
    let host = text(headers, header::HOST).unwrap_or("");
    let host_only = extract_host_only(host);
    if host_only.is_empty() {
        return deny(StatusCode::FORBIDDEN, "Geçersiz veya boş Host başlığı.");
    }
    let caller = caller_of(peer, &host_only, headers);
    let changes = !matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS);
    if headers.contains_key(header::ORIGIN) {
        // Yerel istek anahtarsız geçtiğinden, ağdaki başka bir sayfanın bu bilgisayardaki tarayıcıyı kullanmasına izin verilmez.
        let allowed = text(headers, header::ORIGIN).is_some_and(|origin| match caller {
            Caller::Local => is_allowed_origin(origin),
            Caller::Remote => is_same_origin(origin, host),
        });
        if !allowed {
            return deny(StatusCode::FORBIDDEN, "Origin izin listesi dışında.");
        }
    } else if (changes || reads_files(path)) && text(headers, "sec-fetch-site").is_some_and(|site| site.eq_ignore_ascii_case("cross-site")) {
        return deny(StatusCode::FORBIDDEN, "Başka bir siteden gelen istek engellendi (Sec-Fetch-Site).");
    }
    if caller == Caller::Local {
        return Ok(Pass { caller, cookie: None });
    }
    // Kimlik istemez; ayrıntıyı yalnızca anahtarı olana gösterir.
    if path == "/api/capabilities" && config.enabled {
        return Ok(Pass { caller, cookie: None });
    }
    if !config.enabled {
        return deny(StatusCode::FORBIDDEN, "Uzaktan erişim kapalı. Bilgisayardaki Minus'ta Proxy sekmesinden açın.");
    }
    let (api_key, auth) = (text(headers, "x-api-key"), text(headers, header::AUTHORIZATION));
    let cookie = match config.authorize(api_key, auth) {
        Ok(key) => cookie_for(key),
        Err(_) if !changes && has_cookie(headers, config) => None,
        Err(why) => {
            if api_key.or(auth).is_some() {
                note_wrong_key(peer, headers);
            }
            return deny(StatusCode::UNAUTHORIZED, why);
        }
    };
    if changes && path.starts_with("/api/remote/") {
        return deny(StatusCode::FORBIDDEN, "Uzaktan erişim ayarı yalnızca bu bilgisayardan değiştirilir.");
    }
    if config.disable_tools_remote && (changes || is_tool_execution_path(path)) {
        return deny(StatusCode::FORBIDDEN, "Uzaktan erişimde araç çalıştırma kapalı (disable_tools_remote).");
    }
    Ok(Pass { caller, cookie })
}

fn is_protected_path(path: &str) -> bool {
    path != "/api/ping" && (["/api/", "/v1/", "/lean/v1/", "/mcp/"].iter().any(|p| path.starts_with(p)) || matches!(path, "/mcp" | "/metrics"))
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
    if !is_protected_path(req.uri().path()) {
        return attach_security_headers(next.run(req).await);
    }
    let verdict = {
        let config = global_auth_config().read().unwrap_or_else(|e| e.into_inner());
        check(&req, &config)
    };
    admit(req, next, verdict).await
}

fn check(req: &Request, config: &RemoteAuthConfig) -> Result<Pass, (StatusCode, String)> {
    // Gerçek sunucu adresi hep verir; yalnızca testler vermeden kurar.
    let peer = req.extensions().get::<ConnectInfo<SocketAddr>>().map(|c| c.0.ip()).or(cfg!(test).then_some(IpAddr::from([127, 0, 0, 1])));
    judge(req.method(), req.uri().path(), req.headers(), peer, config)
}

async fn admit(mut req: Request, next: Next, verdict: Result<Pass, (StatusCode, String)>) -> Response {
    let pass = match verdict {
        Ok(pass) => pass,
        Err((status, error)) => return attach_security_headers((status, Json(json!({ "ok": false, "error": error }))).into_response()),
    };
    let known = pass.cookie.as_ref().is_none_or(|c| req.headers().get_all(header::COOKIE).iter().any(|v| v.to_str().is_ok_and(|v| v.contains(c.as_str()))));
    let secure = text(req.headers(), "x-forwarded-proto") == Some("https");
    req.extensions_mut().insert(pass.caller);
    let mut response = next.run(req).await;
    if let Some(cookie) = pass.cookie.filter(|_| !known)
        && let Ok(value) = HeaderValue::from_str(&format!("{COOKIE}={cookie}; Path=/; HttpOnly; SameSite=Strict{}", if secure { "; Secure" } else { "" }))
    {
        response.headers_mut().append(header::SET_COOKIE, value);
    }
    attach_security_headers(response)
}

/// Bu bilgisayarın yerel ağdaki adresi. UDP soketi yalnızca yol seçer, paket göndermez.
fn lan_address() -> Option<String> {
    let socket = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("192.0.2.1:9").ok()?;
    let ip = socket.local_addr().ok()?.ip();
    let port = crate::server::actual_web_port()?;
    (!ip.is_loopback() && !ip.is_unspecified()).then(|| format!("http://{ip}:{port}"))
}

fn describe(config: &RemoteAuthConfig) -> Value {
    let active_bind_lan = crate::server::actual_bind_lan();
    json!({
        "ok": true,
        "enabled": config.enabled,
        "bind_lan": config.bind_lan,
        "active_bind_lan": active_bind_lan,
        "restart_required": config.bind_lan != active_bind_lan,
        "disable_tools_remote": config.disable_tools_remote,
        "lan_address": if active_bind_lan { lan_address() } else { None },
        "key_count": config.api_keys.len(),
        "keys": config.list_keys(),
    })
}

pub async fn api_remote_config_get() -> Json<Value> {
    Json(describe(&global_auth_config().read().unwrap_or_else(|e| e.into_inner())))
}

/// İstenen değişikliği uygular; yeni üretilen anahtarı döner. Erişimi açan istek anahtarsız bırakılmaz.
fn apply(config: &mut RemoteAuthConfig, body: &Value) -> Result<Option<String>, String> {
    let wish = |name: &str| body[name].as_bool();
    let was_open = config.enabled;
    config.enabled = wish("enabled").unwrap_or(config.enabled);
    if wish("bind_lan") == Some(true) && !config.bind_lan {
        // Ağa açılan kapı anahtar ister; ikisi birlikte açılır.
        config.enabled = true;
    }
    config.bind_lan = wish("bind_lan").unwrap_or(config.bind_lan);
    config.disable_tools_remote = wish("disable_tools_remote").unwrap_or(config.disable_tools_remote);
    if let Some(key) = body["revoke_key"].as_str()
        && !config.revoke_api_key(key)
    {
        return Err("İptal edilecek anahtar bulunamadı.".into());
    }
    let first_key = config.enabled && !was_open && config.api_keys.is_empty();
    if wish("generate_key") == Some(true) || first_key {
        return Ok(Some(config.generate_named_key(body["key_name"].as_str().unwrap_or(""))?));
    }
    Ok(None)
}

pub async fn api_remote_config_post(State(state): State<Arc<AppState>>, Json(body): Json<Value>) -> Response {
    static ONE_AT_A_TIME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _turn = ONE_AT_A_TIME.lock().await;
    let mut config = global_auth_config().read().unwrap_or_else(|e| e.into_inner()).clone();
    let new_key = match apply(&mut config, &body) {
        Ok(key) => key,
        Err(error) => return (StatusCode::BAD_REQUEST, Json(json!({ "ok": false, "error": error }))).into_response(),
    };
    let path = config_path(&state.paths.data_dir);
    let saved = tokio::task::spawn_blocking(move || {
        config.save(&path)?;
        if !config.enabled {
            minus_auth::stop_cloudflare_tunnel(&state.supervisor);
        }
        Ok::<_, String>(config)
    });
    match saved.await.unwrap_or_else(|e| Err(e.to_string())) {
        Ok(config) => {
            let mut report = describe(&config);
            report["new_api_key"] = json!(new_key);
            report["persisted"] = json!(true);
            *global_auth_config().write().unwrap_or_else(|e| e.into_inner()) = config;
            Json(report).into_response()
        }
        Err(error) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "ok": false, "error": error, "persisted": false }))).into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn origin_and_host_parsers_block_userinfo_backslash_and_junk() {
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

    #[test]
    fn sensitive_reads_are_tools_and_plain_ones_are_not() {
        assert!(is_tool_execution_path("/mcp"));
        assert!(is_tool_execution_path("/api/monitor"));
        assert!(is_tool_execution_path("/api/monitor/replay/42"));
        assert!(is_tool_execution_path("/api/rag/embed/test"));
        assert!(is_tool_execution_path("/api/library/templates"));
        assert!(is_tool_execution_path("/api/characters"));
        assert!(!is_tool_execution_path("/api/ping"));
        assert!(!is_tool_execution_path("/api/sessions"));
        #[cfg(not(debug_assertions))]
        assert!(!CSP_POLICY.contains("'unsafe-eval'"));
    }

    const HERE: [u8; 4] = [127, 0, 0, 1];
    const PHONE: [u8; 4] = [192, 168, 1, 50];

    /// `METHOD yol` isteğinin sonucu: 200 ya da ret kodu.
    fn ask(config: &RemoteAuthConfig, peer: [u8; 4], request: &str, headers: &[(&str, &str)]) -> u16 {
        let (method, path) = request.split_once(' ').unwrap();
        let mut map = HeaderMap::new();
        for (name, value) in headers {
            map.append(HeaderName::from_bytes(name.as_bytes()).unwrap(), HeaderValue::from_str(value).unwrap());
        }
        judge(&method.parse().unwrap(), path, &map, Some(peer.into()), config).map_or_else(|(status, _)| status.as_u16(), |_| 200)
    }

    fn open(tools: bool) -> (RemoteAuthConfig, String) {
        let mut config = RemoteAuthConfig { enabled: true, bind_lan: true, disable_tools_remote: !tools, ..Default::default() };
        let key = config.generate_api_key().unwrap();
        (config, key)
    }

    #[test]
    fn the_network_cannot_pretend_to_be_this_computer() {
        // Kapalı, yalnızca ağa açık ve açık ayarların hepsinde: Host başlığını saldırgan yazar.
        let lan_only = RemoteAuthConfig { bind_lan: true, ..Default::default() };
        for config in [RemoteAuthConfig::default(), lan_only, open(true).0] {
            for host in ["127.0.0.1:8765", "localhost:8765", "[::1]:8765", "192.168.1.10:8765", "evil.example"] {
                for request in ["POST /api/shell", "GET /api/sessions", "POST /api/remote/config"] {
                    let status = ask(&config, PHONE, request, &[("host", host)]);
                    assert!(matches!(status, 401 | 403), "{host} {request}: {status}");
                }
            }
        }
    }

    #[test]
    fn this_computer_is_never_locked_out_but_proxies_and_rebinding_are_remote() {
        for config in [RemoteAuthConfig::default(), open(false).0, RemoteAuthConfig { enabled: true, ..Default::default() }] {
            for host in ["127.0.0.1:8765", "localhost:8765", "[::1]:8765"] {
                assert_eq!(ask(&config, HERE, "POST /api/shell", &[("host", host)]), 200);
            }
            assert_ne!(ask(&config, HERE, "GET /api/sessions", &[("host", "evil.example:8765")]), 200, "DNS rebinding");
            for name in FORWARDED_BY {
                assert_ne!(ask(&config, HERE, "GET /api/sessions", &[("host", "127.0.0.1:8765"), (name, "1.2.3.4")]), 200, "{name}");
            }
            for host in ["", "127.0.0.1@evil.example", "[::1]junk", "127.0.0.1:abc", "127.0.0.1:"] {
                assert_eq!(ask(&config, HERE, "GET /api/sessions", &[("host", host)]), 403, "{host}");
            }
        }
    }

    #[test]
    fn a_key_opens_reading_and_tools_only_when_allowed() {
        let host = ("host", "192.168.1.10:8765");
        let (reader, key) = open(false);
        let (worker, worker_key) = open(true);
        assert_eq!(ask(&reader, PHONE, "GET /api/sessions", &[host, ("x-api-key", &key)]), 200);
        assert_eq!(ask(&reader, PHONE, "GET /api/sessions", &[host, ("authorization", &format!("Bearer {key}"))]), 200);
        assert_eq!(ask(&reader, PHONE, "GET /api/sessions", &[host, ("x-api-key", "yanlis")]), 401);
        for request in ["POST /api/shell", "POST /api/sessions/s1/send", "GET /api/file", "GET /api/remote/config"] {
            assert_eq!(ask(&reader, PHONE, request, &[host, ("x-api-key", &key)]), 403, "{request}");
            assert_eq!(ask(&worker, PHONE, request, &[host, ("x-api-key", &worker_key)]), 200, "{request}");
        }
        assert_eq!(ask(&worker, PHONE, "POST /api/remote/config", &[host, ("x-api-key", &worker_key)]), 403, "ayar dışarıdan değişmez");
        // Tünel: bağlantı bu bilgisayardan, ad dışarıdan.
        let tunnel = [("host", "ab.trycloudflare.com"), ("cf-connecting-ip", "1.2.3.4")];
        assert_eq!(ask(&reader, HERE, "GET /api/sessions", &tunnel), 401);
        assert_eq!(ask(&reader, HERE, "GET /api/sessions", &[tunnel[0], tunnel[1], ("x-api-key", &key)]), 200);
        assert_eq!(ask(&reader, PHONE, "GET /api/capabilities", &[host]), 200);
    }

    #[test]
    fn other_pages_cannot_use_the_browser_of_either_side() {
        let (config, key) = open(true);
        let local = ("host", "127.0.0.1:8765");
        // Ağdaki başka bir cihazın sayfası bu bilgisayarın tarayıcısında açılmış.
        for origin in ["http://192.168.1.77", "https://evil.example", "null", "http://127.0.0.1:1"] {
            assert_eq!(ask(&config, HERE, "POST /api/shell", &[local, ("origin", origin)]), 403, "{origin}");
        }
        assert_eq!(ask(&config, HERE, "POST /api/shell", &[local, ("sec-fetch-site", "cross-site")]), 403);
        for read in ["GET /api/file", "GET /api/local-image", "GET /api/local-media"] {
            assert_eq!(ask(&config, HERE, read, &[local, ("sec-fetch-site", "cross-site")]), 403, "{read}");
            assert_eq!(ask(&config, HERE, read, &[local, ("sec-fetch-site", "same-origin")]), 200, "{read}");
        }
        let remote = [("host", "192.168.1.10:8765"), ("x-api-key", key.as_str())];
        assert_eq!(ask(&config, PHONE, "POST /api/shell", &[remote[0], remote[1], ("origin", "http://192.168.1.10:8765")]), 200);
        assert_eq!(ask(&config, PHONE, "POST /api/shell", &[remote[0], remote[1], ("origin", "http://192.168.1.77:8765")]), 403);
    }

    #[test]
    fn the_cookie_reads_pictures_and_dies_with_the_key() {
        let (mut config, key) = open(true);
        let cookie = format!("a=b; {COOKIE}={}", cookie_for(config.find_key(&key).unwrap()).unwrap());
        let headers = [("host", "192.168.1.10:8765"), ("cookie", cookie.as_str())];
        assert!(!cookie.contains(&key));
        assert_eq!(ask(&config, PHONE, "GET /api/local-image", &headers), 200);
        assert_eq!(ask(&config, PHONE, "POST /api/shell", &headers), 401, "çerez değişiklik yapmaya yetmez");
        config.disable_tools_remote = true;
        assert_eq!(ask(&config, PHONE, "GET /api/local-image", &headers), 403);
        config.disable_tools_remote = false;
        assert!(config.revoke_api_key(&key));
        config.generate_api_key().unwrap();
        assert_eq!(ask(&config, PHONE, "GET /api/local-image", &headers), 401);
    }

    #[test]
    fn opening_the_door_always_comes_with_a_key() {
        // Arayüz iki düğmenin durumunu birlikte gönderir.
        let mut config = RemoteAuthConfig::default();
        let key = apply(&mut config, &json!({ "enabled": false, "bind_lan": true, "generate_key": false })).unwrap();
        assert!(config.enabled && config.bind_lan && key.is_some_and(|k| config.find_key(&k).is_some()));
        assert_eq!(apply(&mut config, &json!({ "enabled": false, "bind_lan": true })), Ok(None));
        assert!(!config.enabled, "kapat düğmesi kapatır");
        assert_eq!(apply(&mut config, &json!({ "enabled": true, "bind_lan": true })), Ok(None), "anahtar varken yenisi üretilmez");
        let id = config.list_keys()[0]["id"].as_str().unwrap().to_string();
        assert_eq!(apply(&mut config, &json!({ "revoke_key": id })), Ok(None));
        assert!(config.api_keys.is_empty() && apply(&mut config, &json!({ "revoke_key": id })).is_err());
        assert!(apply(&mut config, &json!({ "generate_key": true, "key_name": "Telefon" })).unwrap().is_some());
        assert_eq!(config.list_keys()[0]["name"], "Telefon");
    }

    #[tokio::test]
    async fn the_real_address_reaches_the_gate() {
        use axum::{routing::get, Extension, Router};
        let (config, key) = open(false);
        let gate = move |req: Request, next: Next| {
            let verdict = check(&req, &config);
            admit(req, next, verdict)
        };
        let app = Router::new()
            .route("/api/sessions", get(|Extension(caller): Extension<Caller>| async move { format!("{caller:?}") }))
            .layer(axum::middleware::from_fn(gate));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/api/sessions", listener.local_addr().unwrap());
        let server = tokio::spawn(axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>()).into_future());
        let client = reqwest::Client::new();
        assert_eq!(client.get(&base).send().await.unwrap().text().await.unwrap(), "Local");
        let remote = client.get(&base).header("x-api-key", &key).header("cf-ray", "1").header("x-forwarded-proto", "https").send().await.unwrap();
        let cookie = remote.headers()["set-cookie"].to_str().unwrap().to_string();
        assert!(cookie.contains("HttpOnly; SameSite=Strict; Secure") && !cookie.contains(&key), "{cookie}");
        assert_eq!(remote.text().await.unwrap(), "Remote");
        let again = client.get(&base).header("cf-ray", "1").header("cookie", cookie.split(';').next().unwrap()).send().await.unwrap();
        assert_eq!(again.status(), 200);
        assert_eq!(client.get(&base).header("cf-ray", "1").send().await.unwrap().status(), 401);
        server.abort();
    }
}

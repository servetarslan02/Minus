//! Kimin içeri gireceği. Bu bilgisayardan gelen istek engelsizdir; dışarıdan gelen istek uzaktan erişimin açık olmasını ve
//! eşleştirilmiş bir cihazın anahtarını taşımasını gerektirir. Ayrımı istemcinin yazdığı `Host` değil, bağlantının adresi belirler.
//! Dışarıya yalnızca `REMOTE_ROUTES` listesindeki uçlar açıktır; listeye yazılmayan, sonradan eklenen uç kapalı kalır.

use axum::{
    body::Body,
    extract::{ConnectInfo, MatchedPath, Request, State},
    http::{header, header::HeaderName, HeaderMap, HeaderValue, Method, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
    Json,
};
use minus_agent::AppState;
use futures_util::{FutureExt, StreamExt};
use minus_auth::{constant_time_eq, generate_ephemeral_secret, key_id, sha256_hex, Bucket, KeyError, Level, RemoteAuthConfig, Throttle};
use minus_core::{now_ms, AppPaths};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    io::Write,
    net::{IpAddr, SocketAddr},
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, Mutex, MutexGuard, OnceLock, RwLock},
    time::{Duration, Instant},
};
use tokio::sync::watch;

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

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn config() -> std::sync::RwLockReadGuard<'static, RemoteAuthConfig> {
    global_auth_config().read().unwrap_or_else(|e| e.into_inner())
}

/// Ayar değişince artar; süren uzak istekler izinlerini yeniden sorar.
static CHANGED: LazyLock<watch::Sender<u64>> = LazyLock::new(|| watch::channel(0).0);
static ONE_CHANGE_AT_A_TIME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn put(config: RemoteAuthConfig) {
    *global_auth_config().write().unwrap_or_else(|e| e.into_inner()) = config;
    CHANGED.send_modify(|n| *n += 1);
    super::remote_gate::stop_dead_turns();
}

/// Ayarı değiştirir ve diske yazar. Yazılamayan değişiklik uygulanmaz.
pub async fn change<T: Send + 'static>(state: &AppState, edit: impl FnOnce(&mut RemoteAuthConfig) -> Result<T, String>) -> Result<(T, RemoteAuthConfig), (StatusCode, String)> {
    let _turn = ONE_CHANGE_AT_A_TIME.lock().await;
    let mut next = config().clone();
    let out = edit(&mut next).map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    let (path, saved) = (config_path(&state.paths.data_dir), next.clone());
    let written = tokio::task::spawn_blocking(move || saved.save(&path)).await.unwrap_or_else(|e| Err(e.to_string()));
    written.map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    put(next.clone());
    Ok((out, next))
}

/// Her şeyi hemen keser: önce bellekte, sonra diskte. Disk yazılamasa da erişim kapanmıştır; `Err` yalnızca bunu bildirir.
pub async fn shut(state: &Arc<AppState>, keep_devices: bool) -> Result<(), String> {
    let close = |config: &mut RemoteAuthConfig| {
        config.enabled = false;
        if !keep_devices {
            config.api_keys.clear();
            config.key_info.clear();
        }
    };
    // Sürmekte olan bir ayar yazımı beklenmez; o bittiğinde de aşağıdaki ikinci tur aynı kararı yineler.
    let mut now = config().clone();
    close(&mut now);
    put(now);
    super::remote_gate::cut_everything(state);
    let (supervisor, _turn) = (state.supervisor.clone(), ONE_CHANGE_AT_A_TIME.lock().await);
    let mut next = config().clone();
    close(&mut next);
    put(next.clone());
    let path = config_path(&state.paths.data_dir);
    tokio::task::spawn_blocking(move || {
        minus_auth::stop_cloudflare_tunnel(&supervisor);
        next.save(&path)
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()))
}

/// İsteği gönderen eşleştirilmiş cihaz.
#[derive(Clone, Debug)]
pub struct Device {
    pub hash: String,
    pub name: String,
    /// Bu bağlantıdaki düzeyi.
    pub level: Level,
}

impl Device {
    pub fn id(&self) -> &str {
        key_id(&self.hash)
    }

    pub fn describe(&self) -> Value {
        json!({ "id": self.id(), "name": self.name })
    }
}

/// Cihazın şu anki düzeyi; erişimi kalmadıysa `None`.
pub fn current_level(hash: &str) -> Option<Level> {
    let config = config();
    config.is_live(hash, now_ms()).then(|| config.level_of(hash, false))
}

#[derive(Clone, Default)]
struct Seen {
    last_ms: i64,
    from: String,
    action: String,
    connections: usize,
}

static SEEN: LazyLock<Mutex<HashMap<String, Seen>>> = LazyLock::new(Default::default);
/// Yanlış anahtar ve yanlış kod ayrı sayılır: anahtarı iptal edilmiş telefonun eski sayfası yeni eşleştirmeyi kilitlemesin.
static WRONG: LazyLock<Mutex<HashMap<&'static str, Throttle>>> = LazyLock::new(Default::default);
static REQUESTS: LazyLock<Mutex<Bucket<String>>> = LazyLock::new(|| Mutex::new(Bucket::new(600, Duration::from_secs(60))));
static MESSAGES: LazyLock<Mutex<Bucket<String>>> = LazyLock::new(|| Mutex::new(Bucket::new(20, Duration::from_secs(60))));
const MAX_CONNECTIONS: usize = 16;
/// 8 MB görsel, base64 ve mesajla birlikte.
const SEND_BODY: usize = 12 * 1024 * 1024;
const SMALL_BODY: usize = 16 * 1024;
const LOG_BYTES: u64 = 1024 * 1024;

pub fn log_path(paths: &AppPaths) -> PathBuf {
    paths.logs_dir.join("uzaktan-erisim.log")
}

/// Uzaktan erişim günlüğüne bir satır. Anahtar, kod ve mesaj metni yazılmaz; onaylanan işin başı yazılır.
pub fn audit(state: &AppState, event: &str, device: Option<&Device>, detail: &str) {
    static ONE_LINE: Mutex<()> = Mutex::new(());
    let _turn = lock(&ONE_LINE);
    let path = log_path(&state.paths);
    let detail: String = detail.chars().take(600).collect();
    let line = json!({ "ms": now_ms(), "event": event, "device": device.map(Device::describe), "detail": detail });
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > LOG_BYTES) {
        let _ = std::fs::rename(&path, path.with_extension("log.onceki"));
    }
    let _ = std::fs::create_dir_all(&state.paths.logs_dir);
    let written = std::fs::OpenOptions::new().create(true).append(true).open(&path).and_then(|mut f| writeln!(f, "{line}"));
    if let Err(e) = written {
        eprintln!("[minus] uzaktan erişim günlüğü yazılamadı: {e}");
    }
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
const FORWARDED_BY: &[&str] = &[
    "forwarded", "x-forwarded-for", "x-forwarded-host", "x-forwarded-proto", "x-forwarded-port", "x-forwarded-server", "x-original-forwarded-for", "x-real-ip",
    "x-client-ip", "x-cluster-client-ip", "true-client-ip", "via", "cf-connecting-ip", "cf-ray", "tailscale-user-login", "tailscale-funnel-request",
];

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

/// Bir ucun dışarıdan kullanılması için gereken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Need {
    /// Eşleştirilmemiş cihaza da açık.
    Nothing,
    Level(Level),
}

/// Dışarıya açık uçların tamamı: yöntem, yol kalıbı, gereken düzey.
const REMOTE_ROUTES: &[(Method, &str, Need)] = &[
    (Method::GET, "/api/ping", Need::Nothing),
    (Method::GET, "/api/capabilities", Need::Nothing),
    (Method::POST, "/api/remote/pair/claim", Need::Nothing),
    (Method::POST, "/api/remote/pair/poll", Need::Nothing),
    (Method::GET, "/api/remote/me", Need::Level(Level::Read)),
    (Method::POST, "/api/remote/me/forget", Need::Level(Level::Read)),
    (Method::GET, "/api/status", Need::Level(Level::Read)),
    (Method::GET, "/api/sessions", Need::Level(Level::Read)),
    (Method::GET, "/api/sessions/{id}", Need::Level(Level::Read)),
    (Method::GET, "/api/sessions/{id}/stream", Need::Level(Level::Read)),
    (Method::POST, "/api/sessions", Need::Level(Level::Chat)),
    (Method::POST, SEND_ROUTE, Need::Level(Level::Chat)),
    (Method::POST, "/api/sessions/{id}/stop", Need::Level(Level::Chat)),
];
const SEND_ROUTE: &str = "/api/sessions/{id}/send";

fn need_of(method: &Method, route: &str) -> Option<Need> {
    let method = if *method == Method::HEAD { &Method::GET } else { method };
    REMOTE_ROUTES.iter().find(|(m, r, _)| m == method && *r == route).map(|(.., need)| *need)
}

#[cfg(test)]
pub(crate) fn is_open_to_devices(method: &str, route: &str) -> bool {
    need_of(&method.parse().unwrap(), route).is_some()
}

const COOKIE: &str = "minus_remote";

/// `<img>` ve `<audio>` istekleri başlık taşıyamaz. Anahtarla giren tarayıcıya verilen bu çerez yalnızca okumaya yarar;
/// Minus kapanınca ya da anahtar iptal edilince geçersiz olur ve anahtarı içermez.
fn cookie_for(key_hash: &str) -> Option<String> {
    static SECRET: OnceLock<Option<String>> = OnceLock::new();
    let secret = SECRET.get_or_init(|| generate_ephemeral_secret().ok()).as_ref()?;
    Some(sha256_hex(format!("{secret}:{key_hash}").as_bytes()))
}

/// Çerezin sahibi olan anahtarın özeti.
fn cookie_owner<'a>(headers: &HeaderMap, config: &'a RemoteAuthConfig) -> Option<&'a String> {
    let sent: Vec<&str> = headers.get_all(header::COOKIE).iter().filter_map(|v| v.to_str().ok()).flat_map(|v| v.split(';')).filter_map(|c| c.trim().strip_prefix(COOKIE)?.strip_prefix('=')).collect();
    if sent.is_empty() {
        return None;
    }
    let owns = |hash: &&String| cookie_for(hash).is_some_and(|good| sent.iter().any(|c| constant_time_eq(c.as_bytes(), good.as_bytes())));
    config.api_keys.iter().find(owns).filter(|hash| config.is_live(hash, now_ms()))
}

/// İsteği gönderenin adresi. Vekilin yazdığı başlığa yalnızca bağlantı bu bilgisayardan geliyorsa bakılır; ağdaki biri onu uydurabilir.
fn source_of(peer: Option<IpAddr>, headers: &HeaderMap) -> IpAddr {
    let forwarded = || ["cf-connecting-ip", "x-real-ip", "x-forwarded-for"].iter().find_map(|name| text(headers, *name)?.split(',').next_back()?.trim().parse::<IpAddr>().ok());
    let peer = peer.unwrap_or(IpAddr::from([0, 0, 0, 0])).to_canonical();
    if peer.is_loopback() { forwarded().unwrap_or(peer) } else { peer }
}

/// Tailscale'in cihazlara verdiği adresler (100.64.0.0/10 ve fd7a:115c:a1e0::/48).
pub fn is_tailnet(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(v4) => v4.octets()[0] == 100 && v4.octets()[1] & 0xc0 == 64,
        IpAddr::V6(v6) => v6.segments()[..3] == [0xfd7a, 0x115c, 0xa1e0],
    }
}

/// Anahtar yolda şifreli mi taşındı? HTTPS'i bu bilgisayardaki vekil söyler; Tailscale kendi ağını zaten şifreler.
fn is_encrypted(peer: Option<IpAddr>, host: &str, headers: &HeaderMap) -> bool {
    let Some(peer) = peer.map(|ip| ip.to_canonical()) else { return false };
    if peer.is_loopback() {
        return text(headers, "x-forwarded-proto") == Some("https") || headers.contains_key("tailscale-user-login");
    }
    is_tailnet(peer) && (host.ends_with(".ts.net") || host.parse().is_ok_and(is_tailnet))
}

struct Pass {
    caller: Caller,
    cookie: Option<String>,
    device: Option<Device>,
    encrypted: bool,
    from: IpAddr,
}

struct Refusal {
    status: StatusCode,
    code: &'static str,
    why: String,
    retry_after: Option<u64>,
}

fn refuse(status: StatusCode, code: &'static str, why: &str) -> Refusal {
    Refusal { status, code, why: why.to_string(), retry_after: None }
}

/// `route`: eşleşen yol kalıbı; yoksa istek arayüzün bir dosyası içindir.
fn judge(method: &Method, route: Option<&str>, headers: &HeaderMap, peer: Option<IpAddr>, config: &RemoteAuthConfig) -> Result<Pass, Refusal> {
    let deny = |status: StatusCode, code: &'static str, why: &str| Err(refuse(status, code, why));
    let host = text(headers, header::HOST).unwrap_or("");
    let host_only = extract_host_only(host);
    if host_only.is_empty() || headers.get_all(header::HOST).iter().count() != 1 {
        return deny(StatusCode::FORBIDDEN, "host", "Geçersiz veya boş Host başlığı.");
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
            return deny(StatusCode::FORBIDDEN, "origin", "Origin izin listesi dışında.");
        }
    } else if changes && text(headers, "sec-fetch-site").is_some_and(|site| site.eq_ignore_ascii_case("cross-site")) {
        return deny(StatusCode::FORBIDDEN, "origin", "Cross-site mutating istek engellendi (Sec-Fetch-Site).");
    }
    let pass = Pass { caller, cookie: None, device: None, encrypted: is_encrypted(peer, &host_only, headers), from: source_of(peer, headers) };
    if caller == Caller::Local {
        return Ok(pass);
    }
    if !config.enabled {
        return deny(StatusCode::FORBIDDEN, "off", KeyError::Off.message());
    }
    let need = match route {
        None if !changes => Need::Nothing,
        None => return deny(StatusCode::NOT_FOUND, "closed", "Böyle bir uç yok."),
        // Kapalı ucun kapalı olduğunu anahtarsız sorana söylemeden önce kimlik istenir.
        Some(route) => need_of(method, route).unwrap_or(Need::Level(Level::Read)),
    };
    if need == Need::Nothing {
        return Ok(pass);
    }
    let (api_key, auth) = (text(headers, "x-api-key"), text(headers, header::AUTHORIZATION));
    let (hash, cookie) = match config.authorize(api_key, auth) {
        Ok(hash) => (hash, cookie_for(hash)),
        Err(error) => match cookie_owner(headers, config).filter(|_| !changes) {
            Some(hash) => (hash.as_str(), None),
            None => {
                let code = match error {
                    KeyError::Off => "off",
                    KeyError::Missing => "unpaired",
                    KeyError::Wrong => "wrong_key",
                    KeyError::Expired => "expired",
                };
                return deny(StatusCode::UNAUTHORIZED, code, error.message());
            }
        },
    };
    let level = config.level_of(hash, !pass.encrypted);
    let Some(Need::Level(wanted)) = route.and_then(|route| need_of(method, route)) else {
        return deny(StatusCode::FORBIDDEN, "closed", "Bu işlem uzaktan kapalı; yalnızca bilgisayardan yapılır.");
    };
    if level < wanted {
        let allowed = config.key_info.get(hash).is_some_and(|info| info.level >= wanted);
        return if allowed {
            deny(StatusCode::FORBIDDEN, "insecure", "Bu cihazın anahtarı şifresiz bağlantıdan geçti, o yüzden yalnızca okuyabilir. Tailscale gibi şifreli bir yoldan yeniden eşleştirin.")
        } else {
            deny(StatusCode::FORBIDDEN, "level", "Bu cihazın izni buna yetmiyor. Düzeyi bilgisayardaki Minus'tan yükseltebilirsiniz.")
        };
    }
    let name = config.key_info.get(hash).map(|info| info.name.clone()).unwrap_or_default();
    Ok(Pass { cookie, device: Some(Device { hash: hash.to_string(), name, level }), ..pass })
}

/// Bekleme süresindeki kaynağa kalan saniye. `what`: "anahtar" ya da "kod".
pub fn blocked_for(what: &'static str, from: IpAddr) -> Option<u64> {
    lock(&WRONG).entry(what).or_default().blocked(from, Instant::now()).map(|left| left.as_secs() + 1)
}

pub fn note_wrong(state: &AppState, what: &'static str, from: IpAddr) {
    let count = lock(&WRONG).entry(what).or_default().failed(from, Instant::now());
    // Her deneme değil, sayının katlandığı denemeler yazılır; günlük doldurularak eski kayıtlar silinemesin.
    if count.is_power_of_two() {
        audit(state, "yanlış deneme", None, &format!("{from}: {what}, {count}. deneme"));
        eprintln!("[minus] uzaktan erişim: {from} adresinden yanlış {what}, {count}. deneme.");
    }
}

pub fn too_many(seconds: u64) -> Response {
    let refusal = Refusal { retry_after: Some(seconds), ..refuse(StatusCode::TOO_MANY_REQUESTS, "slow_down", "Çok fazla deneme. Biraz bekleyin.") };
    refused(refusal)
}

fn refused(refusal: Refusal) -> Response {
    let mut response = (refusal.status, Json(json!({ "ok": false, "error": refusal.why, "code": refusal.code }))).into_response();
    if let Some(seconds) = refusal.retry_after {
        response.headers_mut().insert(header::RETRY_AFTER, seconds.into());
    }
    attach_security_headers(response)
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

fn is_protected_path(path: &str) -> bool {
    path != "/api/ping" && (["/api/", "/v1/", "/lean/v1/", "/mcp/"].iter().any(|p| path.starts_with(p)) || matches!(path, "/mcp" | "/metrics"))
}

pub async fn remote_auth_middleware(State(state): State<Arc<AppState>>, req: Request, next: Next) -> Response {
    let verdict = check(&req, &config());
    // Arayüzün dosyaları bu bilgisayarda denetimsizdir; `Origin` taşıyan modül istekleri de buna girer.
    if !is_protected_path(req.uri().path()) && is_local(&req) {
        return attach_security_headers(next.run(req).await);
    }
    admit(&state, req, next, verdict).await
}

fn peer_of(req: &Request) -> Option<IpAddr> {
    // Gerçek sunucu adresi hep verir; yalnızca testler vermeden kurar.
    req.extensions().get::<ConnectInfo<SocketAddr>>().map(|c| c.0.ip()).or(cfg!(test).then_some(IpAddr::from([127, 0, 0, 1])))
}

fn is_local(req: &Request) -> bool {
    let host = extract_host_only(text(req.headers(), header::HOST).unwrap_or(""));
    caller_of(peer_of(req), &host, req.headers()) == Caller::Local
}

fn check(req: &Request, config: &RemoteAuthConfig) -> Result<Pass, Refusal> {
    let route = req.extensions().get::<MatchedPath>().map(MatchedPath::as_str);
    judge(req.method(), route, req.headers(), peer_of(req), config)
}

/// Süren uzak istek; düşünce bağlantı sayısı azalır.
struct Connection(String);

impl Connection {
    fn open(hash: &str) -> Option<Self> {
        let mut seen = lock(&SEEN);
        let entry = seen.entry(hash.to_string()).or_default();
        if entry.connections >= MAX_CONNECTIONS {
            return None;
        }
        entry.connections += 1;
        Some(Self(hash.to_string()))
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        if let Some(entry) = lock(&SEEN).get_mut(&self.0) {
            entry.connections = entry.connections.saturating_sub(1);
        }
    }
}

/// Cihazın erişimi bitince (iptal, süre, kapatma) tamamlanır.
async fn access_ends(hash: Option<String>) {
    let Some(hash) = hash else { return std::future::pending().await };
    let mut changed = CHANGED.subscribe();
    loop {
        let (live, left) = {
            let config = config();
            let now = now_ms();
            let end = config.key_info.get(&hash).map_or(0, |info| info.expires_ms);
            (config.is_live(&hash, now), if end == 0 { i64::MAX } else { end - now })
        };
        if !live {
            return;
        }
        // Uzun uyku parçalanır: bilgisayar uyuyup uyanınca saat ileri gitmiş olabilir.
        let nap = Duration::from_millis(left.clamp(1, 60_000) as u64);
        tokio::select! {
            _ = changed.changed() => {}
            () = tokio::time::sleep(nap) => {}
        }
    }
}

async fn admit(state: &Arc<AppState>, mut req: Request, next: Next, verdict: Result<Pass, Refusal>) -> Response {
    let pass = match verdict {
        Ok(pass) => pass,
        Err(refusal) => {
            if refusal.code == "wrong_key" {
                let from = source_of(peer_of(&req), req.headers());
                if let Some(seconds) = blocked_for("anahtar", from) {
                    return too_many(seconds);
                }
                note_wrong(state, "anahtar", from);
            }
            return refused(refusal);
        }
    };
    req.extensions_mut().insert(pass.caller);
    if pass.caller == Caller::Local {
        return attach_security_headers(next.run(req).await);
    }
    req.extensions_mut().insert(Visitor { from: pass.from, encrypted: pass.encrypted });
    let sending = req.extensions().get::<MatchedPath>().is_some_and(|p| p.as_str() == SEND_ROUTE) && req.method() == Method::POST;
    let limit = if sending { SEND_BODY } else { SMALL_BODY };
    if text(req.headers(), header::CONTENT_LENGTH).and_then(|v| v.parse::<usize>().ok()).is_some_and(|n| n > limit) {
        return refused(refuse(StatusCode::PAYLOAD_TOO_LARGE, "too_large", "İstek çok büyük."));
    }
    // Boyunu söylemeyen istek de sınırda kesilir; yönlendiricinin kendi sınırı yerel yüklemeler için çok daha geniştir.
    let mut left = limit;
    let parts = std::mem::take(req.body_mut()).into_data_stream().map(move |part| {
        let part = part.map_err(std::io::Error::other)?;
        left = left.checked_sub(part.len()).ok_or_else(|| std::io::Error::other("istek çok büyük"))?;
        Ok::<_, std::io::Error>(part)
    });
    *req.body_mut() = Body::from_stream(parts);
    let Some(device) = pass.device.clone() else {
        return attach_security_headers(no_store(next.run(req).await));
    };
    let now = Instant::now();
    if !lock(&REQUESTS).take(device.hash.clone(), now) || (sending && !lock(&MESSAGES).take(device.hash.clone(), now)) {
        return too_many(5);
    }
    let Some(connection) = Connection::open(&device.hash) else { return too_many(5) };
    let did = match req.extensions().get::<MatchedPath>().map(MatchedPath::as_str) {
        Some(SEND_ROUTE) => Some("mesaj yazdı"),
        Some("/api/sessions/{id}/stop") => Some("yanıtı durdurdu"),
        Some("/api/sessions") if req.method() == Method::POST => Some("sohbet açtı"),
        _ => None,
    };
    note_seen(state, &device, pass.from, pass.encrypted, did).await;

    let known = pass.cookie.as_ref().is_none_or(|c| req.headers().get_all(header::COOKIE).iter().any(|v| v.to_str().is_ok_and(|v| v.contains(c.as_str()))));
    let secure = text(req.headers(), "x-forwarded-proto") == Some("https");
    // Kendini silen telefon yanıtını alabilsin.
    let forgets = req.extensions().get::<MatchedPath>().is_some_and(|p| p.as_str() == "/api/remote/me/forget");
    let hash = (!forgets).then(|| device.hash.clone());
    req.extensions_mut().insert(device);
    let mut response = tokio::select! {
        biased;
        () = access_ends(hash.clone()) => return refused(refuse(StatusCode::UNAUTHORIZED, "wrong_key", KeyError::Wrong.message())),
        response = next.run(req) => response,
    };
    if let Some(cookie) = pass.cookie.filter(|_| !known)
        && let Ok(value) = HeaderValue::from_str(&format!("{COOKIE}={cookie}; Path=/; HttpOnly; SameSite=Strict{}", if secure { "; Secure" } else { "" }))
    {
        response.headers_mut().append(header::SET_COOKIE, value);
    }
    // Canlı akış da erişim bittiği an kapanır.
    let response = response.map(|body| {
        let stream = body.into_data_stream().take_until(access_ends(hash).boxed());
        Body::from_stream(stream.map(move |part| {
            let _open = &connection;
            part
        }))
    });
    attach_security_headers(no_store(response))
}

#[cfg(test)]
pub(crate) fn reset_limits() {
    lock(&WRONG).clear();
    *lock(&MESSAGES) = Bucket::new(20, Duration::from_secs(60));
    *lock(&REQUESTS) = Bucket::new(600, Duration::from_secs(60));
}

/// Dışarıdan gelen isteğin adresi ve yolu.
#[derive(Clone, Copy, Debug)]
pub struct Visitor {
    pub from: IpAddr,
    pub encrypted: bool,
}

fn no_store(mut response: Response) -> Response {
    response.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

async fn note_seen(state: &Arc<AppState>, device: &Device, from: IpAddr, encrypted: bool, did: Option<&str>) {
    const SAVE_EVERY_MS: i64 = 60 * 60 * 1000;
    let now = now_ms();
    {
        let mut seen = lock(&SEEN);
        let entry = seen.entry(device.hash.clone()).or_default();
        entry.last_ms = now;
        entry.from = from.to_string();
        if did.is_some() || entry.action.is_empty() {
            entry.action = did.unwrap_or("sohbetlere baktı").to_string();
        }
    }
    let info = config().key_info.get(&device.hash).cloned().unwrap_or_default();
    let newly_exposed = !encrypted && !info.exposed;
    if newly_exposed || now - info.last_seen_ms > SAVE_EVERY_MS {
        let hash = device.hash.clone();
        let saved = change(state, move |config| {
            let Some(kept) = config.api_keys.get(&hash).cloned() else { return Ok(()) };
            let info = config.key_info.entry(kept).or_default();
            info.exposed |= !encrypted;
            info.last_seen_ms = now;
            Ok(())
        })
        .await;
        if let Err((_, e)) = saved {
            eprintln!("[minus] uzaktan erişim: cihaz kaydı yazılamadı: {e}");
        }
        if newly_exposed {
            audit(state, "şifresiz bağlantı", Some(device), &from.to_string());
        }
    }
}

/// Cihaz listesi, bu oturumda görülenlerle birlikte.
pub fn devices(config: &RemoteAuthConfig) -> Vec<Value> {
    let seen = lock(&SEEN);
    let mut list = config.list_keys();
    for row in &mut list {
        let Some(live) = row["id"].as_str().and_then(|id| seen.get(config.hash_of_id(id)?)) else { continue };
        row["last_seen_ms"] = json!(live.last_ms);
        row["last_ip"] = json!(live.from);
        row["last_action"] = json!(live.action);
        row["connections"] = json!(live.connections);
    }
    list
}

pub fn describe(config: &RemoteAuthConfig) -> Value {
    let active_bind_lan = crate::server::actual_bind_lan();
    json!({
        "ok": true,
        "secure_pairing": super::remote_api::SECURE_PAIRING,
        "enabled": config.enabled,
        "bind_lan": config.bind_lan,
        "active_bind_lan": active_bind_lan,
        "restart_required": config.bind_lan != active_bind_lan,
        "disable_tools_remote": config.disable_tools_remote,
        "allow_plain_http": config.allow_plain_http,
        "key_count": config.api_keys.len(),
        "keys": devices(config),
    })
}

pub async fn api_remote_config_get() -> Json<Value> {
    Json(describe(&config()))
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
    config.allow_plain_http = wish("allow_plain_http").unwrap_or(config.allow_plain_http);
    if let Some(key) = body["revoke_key"].as_str()
        && !config.revoke_api_key(key)
    {
        return Err("İptal edilecek anahtar bulunamadı.".into());
    }
    let first_key = config.enabled && !was_open && config.api_keys.is_empty();
    if wish("generate_key") == Some(true) || first_key {
        let level = body["key_level"].as_str().map_or(Some(Level::Read), Level::parse).ok_or("Düzey oku, sohbet ya da onayli olmalı.")?;
        let days = body["key_days"].as_i64().unwrap_or(minus_auth::DEFAULT_KEY_DAYS);
        return Ok(Some(config.issue_key(body["key_name"].as_str().unwrap_or(""), level, days)?));
    }
    Ok(None)
}

pub async fn api_remote_config_post(State(state): State<Arc<AppState>>, Json(body): Json<Value>) -> Response {
    match change(&state, |config| apply(config, &body)).await {
        Ok((new_key, config)) => {
            if !config.enabled {
                let st = state.clone();
                let _ = tokio::task::spawn_blocking(move || minus_auth::stop_cloudflare_tunnel(&st.supervisor)).await;
            }
            let mut report = describe(&config);
            report["new_api_key"] = json!(new_key);
            report["persisted"] = json!(true);
            no_store(Json(report).into_response())
        }
        Err((status, error)) => (status, Json(json!({ "ok": false, "error": error, "persisted": false }))).into_response(),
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
    fn nothing_but_the_short_list_is_open_to_devices() {
        let closed = [
            "/api/shell", "/api/tools/call", "/api/hooks/check-shell", "/api/kaggle/jobs", "/api/upload-drop", "/api/undo/revert-files",
            "/api/scheduled-tasks/run", "/api/config", "/api/skills/test", "/api/file-history", "/api/file-history/undo", "/api/maintenance/backup-all",
            "/api/strata/scan", "/api/models/configure", "/api/dialog/pick", "/api/logs/server.log", "/api/engine/kv-slot/save", "/api/notes",
            "/api/notes/gizli.md", "/api/todos/clear", "/api/tools/cache/clear", "/api/sessions/s1/truncate", "/api/sessions/s1/compact", "/api/sessions/s1/fork",
            "/api/agents/launch-profile", "/api/audio/stt", "/api/youtube/transcript", "/api/chat/extract-attachment", "/api/rag/ingest", "/api/rag/archive-sessions",
            "/api/queue/status", "/mcp", "/api/monitor", "/api/monitor/replay/42", "/api/rag/embed/test", "/api/library/templates",
            "/api/characters", "/metrics", "/v1/chat/completions", "/lean/v1/messages", "/api/remote/config", "/api/remote/pair/start",
            "/api/remote/pair/decide", "/api/remote/pending", "/api/remote/devices/{id}", "/api/remote/approvals/{id}", "/api/remote/sessions/{id}/trust", "/api/remote/cut",
            "/api/remote/log", "/browser-home",
        ];
        for route in closed {
            for method in [Method::GET, Method::HEAD, Method::POST, Method::PUT, Method::PATCH, Method::DELETE] {
                assert_eq!(need_of(&method, route), None, "{method} {route}");
            }
        }
        assert_eq!(REMOTE_ROUTES.len(), 13, "yeni bir uç dışarıya açılıyorsa önce bu sayı bilerek değiştirilir");
        assert_eq!(need_of(&Method::DELETE, "/api/sessions/{id}"), None);
        #[cfg(not(debug_assertions))]
        assert!(!CSP_POLICY.contains("'unsafe-eval'"));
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

    const HERE: [u8; 4] = [127, 0, 0, 1];
    const PHONE: [u8; 4] = [192, 168, 1, 50];
    /// Tailscale üzerinden bağlanan telefon ve bilgisayarın oradaki adresi.
    const SAFE_PHONE: [u8; 4] = [100, 101, 2, 3];
    const SAFE_HOST: (&str, &str) = ("host", "100.90.1.1:8765");

    /// `METHOD yol-kalıbı` isteğinin sonucu: 200 ya da ret kodu.
    fn ask(config: &RemoteAuthConfig, peer: [u8; 4], request: &str, headers: &[(&str, &str)]) -> u16 {
        let (method, path) = request.split_once(' ').unwrap();
        let mut map = HeaderMap::new();
        for (name, value) in headers {
            map.append(HeaderName::from_bytes(name.as_bytes()).unwrap(), HeaderValue::from_str(value).unwrap());
        }
        judge(&method.parse().unwrap(), Some(path), &map, Some(peer.into()), config).map_or_else(|r| r.status.as_u16(), |_| 200)
    }

    fn open(level: Level) -> (RemoteAuthConfig, String) {
        // `disable_tools_remote: false` eskiden herkese araç açardı; artık hiçbir şey açmamalı.
        let mut config = RemoteAuthConfig { enabled: true, bind_lan: true, disable_tools_remote: false, ..Default::default() };
        let key = config.issue_key("Telefon", level, 30).unwrap();
        (config, key)
    }

    #[test]
    fn the_network_cannot_pretend_to_be_this_computer() {
        // Kapalı, yalnızca ağa açık ve açık ayarların hepsinde: Host başlığını saldırgan yazar.
        let lan_only = RemoteAuthConfig { bind_lan: true, ..Default::default() };
        for config in [RemoteAuthConfig::default(), lan_only, open(Level::Approve).0] {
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
        for config in [RemoteAuthConfig::default(), open(Level::Read).0, RemoteAuthConfig { enabled: true, ..Default::default() }] {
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
            assert_eq!(ask(&config, HERE, "GET /api/sessions", &[("host", "127.0.0.1:8765"), ("host", "evil.example")]), 403, "iki Host");
        }
    }

    #[test]
    fn each_level_opens_only_its_own_doors() {
        let dangerous = ["POST /api/shell", "POST /api/tools/call", "GET /api/file", "POST /api/file", "GET /api/remote/config", "POST /api/remote/config", "POST /mcp", "POST /v1/chat/completions", "DELETE /api/sessions/{id}", "POST /api/remote/approvals/{id}"];
        for (level, writes) in [(Level::Read, 403), (Level::Chat, 200), (Level::Approve, 200)] {
            let (config, key) = open(level);
            let with = [SAFE_HOST, ("x-api-key", key.as_str())];
            assert_eq!(ask(&config, SAFE_PHONE, "GET /api/sessions", &with), 200);
            assert_eq!(ask(&config, SAFE_PHONE, "GET /api/sessions", &[SAFE_HOST, ("authorization", &format!("Bearer {key}"))]), 200);
            assert_eq!(ask(&config, SAFE_PHONE, "GET /api/sessions", &[SAFE_HOST, ("x-api-key", "yanlis")]), 401);
            for request in ["POST /api/sessions", "POST /api/sessions/{id}/send", "POST /api/sessions/{id}/stop"] {
                assert_eq!(ask(&config, SAFE_PHONE, request, &with), writes, "{level:?} {request}");
                assert_eq!(ask(&config, SAFE_PHONE, request, &[SAFE_HOST]), 401);
            }
            for request in dangerous {
                assert_eq!(ask(&config, SAFE_PHONE, request, &with), 403, "{level:?} {request}");
                assert_eq!(ask(&config, SAFE_PHONE, request, &[SAFE_HOST]), 401, "{request}");
            }
        }
        let (config, key) = open(Level::Read);
        // Tünel: bağlantı bu bilgisayardan, ad dışarıdan.
        let tunnel = [("host", "ab.trycloudflare.com"), ("cf-connecting-ip", "1.2.3.4")];
        assert_eq!(ask(&config, HERE, "GET /api/sessions", &tunnel), 401);
        assert_eq!(ask(&config, HERE, "GET /api/sessions", &[tunnel[0], tunnel[1], ("x-api-key", &key)]), 200);
        assert_eq!(ask(&config, PHONE, "GET /api/capabilities", &[("host", "192.168.1.10:8765")]), 200);
        assert_eq!(ask(&RemoteAuthConfig::default(), PHONE, "POST /api/remote/pair/claim", &[("host", "192.168.1.10:8765")]), 403, "kapalıyken eşleştirme de yok");
    }

    #[test]
    fn a_key_seen_in_the_clear_can_only_read() {
        let (mut config, key) = open(Level::Approve);
        let send = "POST /api/sessions/{id}/send";
        let (lan, key) = (("host", "192.168.1.10:8765"), ("x-api-key", key.as_str()));
        assert_eq!(ask(&config, PHONE, send, &[lan, key]), 403);
        assert_eq!(ask(&config, PHONE, "GET /api/sessions", &[lan, key]), 200);
        // Ağdaki biri başlıkla şifreliymiş gibi gösteremez.
        for lie in [("x-forwarded-proto", "https"), ("tailscale-user-login", "ben@example.com")] {
            assert_eq!(ask(&config, PHONE, send, &[lan, key, lie]), 403, "{lie:?}");
        }
        assert_eq!(ask(&config, SAFE_PHONE, send, &[lan, key]), 403, "operatörün 100.64 ağı Tailscale değildir");
        assert_eq!(ask(&config, PHONE, send, &[SAFE_HOST, key]), 403);
        let serve = [("host", "pc.tail1.ts.net"), ("x-forwarded-proto", "https"), ("x-forwarded-for", "100.101.2.3"), key];
        assert_eq!(ask(&config, HERE, send, &serve), 200);
        config.key_info.values_mut().next().unwrap().exposed = true;
        assert_eq!(ask(&config, HERE, send, &serve), 403, "sızmış olabilecek anahtar tünelden de yazamaz");
        config.allow_plain_http = true;
        assert_eq!(ask(&config, PHONE, send, &[lan, key]), 200);
    }

    #[test]
    fn other_pages_cannot_use_the_browser_of_either_side() {
        let (config, key) = open(Level::Approve);
        let local = ("host", "127.0.0.1:8765");
        // Ağdaki başka bir cihazın sayfası bu bilgisayarın tarayıcısında açılmış.
        for origin in ["http://192.168.1.77", "https://evil.example", "null", "http://127.0.0.1:1"] {
            assert_eq!(ask(&config, HERE, "POST /api/shell", &[local, ("origin", origin)]), 403, "{origin}");
            assert_eq!(ask(&config, HERE, "POST /api/remote/approvals/{id}", &[local, ("origin", origin)]), 403, "{origin}");
        }
        assert_eq!(ask(&config, HERE, "POST /api/shell", &[local, ("sec-fetch-site", "cross-site")]), 403);
        let send = "POST /api/sessions/{id}/send";
        let remote = [SAFE_HOST, ("x-api-key", key.as_str())];
        assert_eq!(ask(&config, SAFE_PHONE, send, &[remote[0], remote[1], ("origin", "http://100.90.1.1:8765")]), 200);
        assert_eq!(ask(&config, SAFE_PHONE, send, &[remote[0], remote[1], ("origin", "http://100.90.1.77:8765")]), 403);
    }

    #[test]
    fn the_cookie_only_reads_and_dies_with_the_key() {
        let (mut config, key) = open(Level::Approve);
        let cookie = format!("a=b; {COOKIE}={}", cookie_for(config.find_key(&key).unwrap()).unwrap());
        let headers = [SAFE_HOST, ("cookie", cookie.as_str())];
        assert!(!cookie.contains(&key));
        assert_eq!(ask(&config, SAFE_PHONE, "GET /api/sessions", &headers), 200);
        assert_eq!(ask(&config, SAFE_PHONE, "POST /api/sessions/{id}/send", &headers), 401, "çerez değişiklik yapmaya yetmez");
        assert_eq!(ask(&config, SAFE_PHONE, "GET /api/local-image", &headers), 403);
        let hash = config.find_key(&key).unwrap().to_string();
        config.key_info.get_mut(&hash).unwrap().expires_ms = 1;
        assert_eq!(ask(&config, SAFE_PHONE, "GET /api/sessions", &headers), 401, "süresi dolan anahtarın çerezi de biter");
        config.key_info.get_mut(&hash).unwrap().expires_ms = 0;
        assert!(config.revoke_api_key(&key));
        config.generate_api_key().unwrap();
        assert_eq!(ask(&config, SAFE_PHONE, "GET /api/sessions", &headers), 401);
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
}

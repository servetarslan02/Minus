use axum::{
    extract::{Query, State},
    Json,
};
use minus_agent::AppState;
use minus_browser::{
    cdp_capture_jpeg, cdp_dispatch_action, cdp_ensure_page_target, cdp_ensure_page_target_for_url,
    cdp_list_tabs, cdp_open_tab, cdp_set_viewport, html_to_markdown, is_safe_browser_navigation_url,
    launch_cdp_browser, read_response_text_limited, redact_json_value, redact_sensitive_text,
    WebAccessPolicy,
};
use minus_core::{now_ms, port_open};
use serde_json::{json, Value};
use std::{collections::HashMap, sync::Arc, time::Duration};
fn validate_cdp_port(port: u16) -> Result<u16, String> {
    if (9222..=9299).contains(&port) {
        Ok(port)
    } else {
        Err(format!("Geçersiz CDP portu ({port}): yalnızca 9222-9299 aralığına izin verilir."))
    }
}

pub async fn api_cdp_tabs(
    State(state): State<Arc<AppState>>,
    axum::extract::Query(q): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> Json<Value> {
    let port = q
        .get("port")
        .or_else(|| q.get("cdp_port"))
        .and_then(|v| v.parse::<u16>().ok())
        .filter(|&p| p > 0)
        .unwrap_or(9222);
    if let Err(e) = validate_cdp_port(port) {
        return Json(json!({ "ok": false, "port": port, "error": e }));
    }
    match cdp_list_tabs(&state.http, port).await {
        Ok(v) => Json(json!({ "ok": true, "port": port, "tabs": v })),
        Err(e) => Json(json!({ "ok": false, "port": port, "error": e })),
    }
}

pub async fn api_cdp_open(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Json<Value> {
    let url = body.get("url").and_then(|v| v.as_str()).unwrap_or("");
    let port = body
        .get("cdp_port")
        .or_else(|| body.get("port"))
        .and_then(|v| v.as_u64())
        .and_then(|p| u16::try_from(p).ok())
        .filter(|&p| p > 0)
        .unwrap_or(9222);
    if let Err(e) = validate_cdp_port(port) {
        return Json(json!({ "ok": false, "port": port, "error": e }));
    }
    let pol = WebAccessPolicy::for_public_web();
    match cdp_open_tab(&state.http, port, url, &pol).await {
        Ok(v) => Json(json!({ "ok": true, "port": port, "tab": v })),
        Err(e) => Json(json!({ "ok": false, "port": port, "error": e })),
    }
}

const LIVE_CDP_PORT: u16 = 9222;

fn live_browser_actions_store() -> &'static std::sync::Mutex<Vec<Value>> {
    static STORE: std::sync::OnceLock<std::sync::Mutex<Vec<Value>>> = std::sync::OnceLock::new();
    STORE.get_or_init(|| std::sync::Mutex::new(Vec::new()))
}

fn sanitize_recorded_browser_args(tool: &str, args: &Value) -> Value {
    let mut safe = redact_json_value(args);
    let low = tool.to_ascii_lowercase();
    if (low.contains("type") || low.contains("fill"))
        && let Some(obj) = safe.as_object_mut()
        && obj.get("text").and_then(|v| v.as_str()).is_some()
    {
        obj.insert("text".to_string(), json!("[REDACTED_INPUT]"));
    }
    safe
}

pub fn record_live_browser_action(tool: &str, args: &Value) {
    let safe_args = sanitize_recorded_browser_args(tool, args);
    if let Ok(mut list) = live_browser_actions_store().lock() {
        list.push(json!({
            "ts_ms": now_ms(),
            "tool": tool,
            "args": safe_args
        }));
        if list.len() > 30 {
            let drain = list.len() - 30;
            list.drain(..drain);
        }
    }
}

fn list_live_browser_actions() -> Vec<Value> {
    live_browser_actions_store()
        .lock()
        .map(|g| g.iter().rev().cloned().collect())
        .unwrap_or_default()
}

fn last_browser_viewport_store() -> &'static std::sync::Mutex<(u32, u32)> {
    static VP: std::sync::OnceLock<std::sync::Mutex<(u32, u32)>> = std::sync::OnceLock::new();
    VP.get_or_init(|| std::sync::Mutex::new((0, 0)))
}

pub async fn api_browser_live_start(State(state): State<Arc<AppState>>) -> Json<Value> {
    let initially_open = tokio::task::spawn_blocking(|| port_open(LIVE_CDP_PORT))
        .await
        .unwrap_or(false);
    if !initially_open {
        let sup = state.supervisor.clone();
        let profile_dir = state.paths.data_dir.join("veri").join("cdp-profile");
        let launch_res = tokio::task::spawn_blocking(move || {
            launch_cdp_browser(&sup, &profile_dir, LIVE_CDP_PORT)
        })
        .await
        .unwrap_or_else(|e| json!({ "ok": false, "error": format!("Başlatma hatası: {e}") }));
        if launch_res.get("ok").and_then(|v| v.as_bool()) != Some(true) {
            return Json(launch_res);
        }
        for _ in 0..30 {
            let ready = tokio::task::spawn_blocking(|| port_open(LIVE_CDP_PORT))
                .await
                .unwrap_or(false);
            if ready {
                break;
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    }
    let is_open = tokio::task::spawn_blocking(|| port_open(LIVE_CDP_PORT))
        .await
        .unwrap_or(false);
    if !is_open {
        return Json(json!({ "ok": false, "running": false, "error": "CDP tarayıcı portu (9222) açılamadı." }));
    }
    if let Ok(mut vp) = last_browser_viewport_store().lock() {
        *vp = (0, 0);
    }
    let tab = cdp_ensure_page_target(&state.http, LIVE_CDP_PORT).await.ok();
    if let Some(ref t) = tab {
        let cur_url = t.get("url").and_then(|v| v.as_str()).unwrap_or("");
        let ws_url = t.get("webSocketDebuggerUrl").and_then(|v| v.as_str()).unwrap_or("").to_string();
        if !ws_url.is_empty()
            && (cur_url.is_empty() || cur_url == "about:blank" || cur_url.starts_with("edge://newtab") || cur_url.starts_with("chrome://newtab"))
        {
            let _ = tokio::task::spawn_blocking(move || {
                cdp_dispatch_action(&ws_url, "navigate", &json!({ "url": "https://www.google.com" }))
            })
            .await;
        }
    }
    Json(json!({
        "ok": true,
        "running": true,
        "cdp_port": LIVE_CDP_PORT,
        "tab": tab
    }))
}

pub async fn api_browser_live_stop(State(state): State<Arc<AppState>>) -> Json<Value> {
    let sup = state.supervisor.clone();
    let (stopped, running) = tokio::task::spawn_blocking(move || {
        let s = sup.stop_child("cdp-browser");
        let r = port_open(LIVE_CDP_PORT);
        (s, r)
    })
    .await
    .unwrap_or((false, false));
    if let Ok(mut vp) = last_browser_viewport_store().lock() {
        *vp = (0, 0);
    }
    Json(json!({ "ok": true, "running": running, "stopped": stopped }))
}

/// Unsloth tarzı yerel 60 FPS gömülü child WebView2 yerleşim kontrolü.
pub async fn api_browser_native_layout(Json(body): Json<Value>) -> Json<Value> {
    let visible = body.get("visible").and_then(|v| v.as_bool()).unwrap_or(false);
    let x = body
        .get("x")
        .and_then(|v| v.as_i64())
        .unwrap_or(0)
        .clamp(-10_000, 10_000) as i32;
    let y = body
        .get("y")
        .and_then(|v| v.as_i64())
        .unwrap_or(0)
        .clamp(-10_000, 10_000) as i32;
    let width = body
        .get("width")
        .and_then(|v| v.as_u64())
        .unwrap_or(0)
        .clamp(0, 16_384) as u32;
    let height = body
        .get("height")
        .and_then(|v| v.as_u64())
        .unwrap_or(0)
        .clamp(0, 16_384) as u32;
    let sent = crate::window::send_window_cmd(crate::window::WindowCmd::SetBrowserLayout {
        visible,
        x,
        y,
        width,
        height,
    });
    let cdp_ready = tokio::task::spawn_blocking(|| port_open(LIVE_CDP_PORT))
        .await
        .unwrap_or(false);
    Json(json!({
        "ok": true,
        "sent": sent,
        "visible": visible,
        "url": crate::window::native_browser_url(),
        "cdp_ready": cdp_ready
    }))
}

fn is_home_page(url: &str) -> bool {
    let home = crate::window::default_home_url();
    url == home || url.strip_prefix(&home).is_some_and(|rest| rest.starts_with(['?', '#']))
}

pub async fn api_browser_native_action(Json(body): Json<Value>) -> Json<Value> {
    let action = body.get("action").and_then(|v| v.as_str()).unwrap_or("").trim();
    let ok = match action {
        "navigate" => {
            let raw = body.get("url").and_then(|v| v.as_str()).unwrap_or("").trim();
            if raw.is_empty() {
                return Json(json!({ "ok": false, "error": "URL gerekli" }));
            }
            let lower_raw = raw.to_ascii_lowercase();
            if lower_raw.starts_with("javascript:")
                || lower_raw.starts_with("data:")
                || lower_raw.starts_with("file:")
                || lower_raw.starts_with("vbscript:")
            {
                return Json(json!({ "ok": false, "error": "Bu URL şeması güvenlik nedeniyle engellendi." }));
            }
            let engine = body.get("engine").and_then(|v| v.as_str()).unwrap_or("ddg");
            let target = if lower_raw.starts_with("http://") || lower_raw.starts_with("https://") {
                raw.to_string()
            } else if let Some(q) = raw.strip_prefix("!g ") {
                format!("https://www.google.com/search?q={}", percent_encoding::utf8_percent_encode(q.trim(), percent_encoding::NON_ALPHANUMERIC))
            } else if let Some(q) = raw.strip_prefix("!ddg ") {
                format!("https://duckduckgo.com/?q={}", percent_encoding::utf8_percent_encode(q.trim(), percent_encoding::NON_ALPHANUMERIC))
            } else if let Some(q) = raw.strip_prefix("!gh ") {
                format!("https://github.com/search?q={}", percent_encoding::utf8_percent_encode(q.trim(), percent_encoding::NON_ALPHANUMERIC))
            } else if let Some(q) = raw.strip_prefix("!yt ") {
                format!("https://www.youtube.com/results?search_query={}", percent_encoding::utf8_percent_encode(q.trim(), percent_encoding::NON_ALPHANUMERIC))
            } else if raw.contains('.') && !raw.contains(' ') {
                format!("https://{raw}")
            } else {
                let enc = percent_encoding::utf8_percent_encode(raw, percent_encoding::NON_ALPHANUMERIC);
                match engine {
                    "google" => format!("https://www.google.com/search?q={enc}"),
                    "github" => format!("https://github.com/search?q={enc}"),
                    "youtube" => format!("https://www.youtube.com/results?search_query={enc}"),
                    _ => format!("https://duckduckgo.com/?q={enc}"),
                }
            };
            if let Err(e) = resolve_and_validate_parallel_fetch_url_with_mode(&target, false).await {
                return Json(json!({ "ok": false, "error": e }));
            }
            record_live_browser_action("native:navigate", &json!({ "url": target }));
            crate::window::send_window_cmd(crate::window::WindowCmd::BrowserNavigate(target))
        }
        "home" => crate::window::send_window_cmd(crate::window::WindowCmd::BrowserHome),
        "back" => crate::window::send_window_cmd(crate::window::WindowCmd::BrowserBack),
        "forward" => crate::window::send_window_cmd(crate::window::WindowCmd::BrowserForward),
        "reload" => crate::window::send_window_cmd(crate::window::WindowCmd::BrowserReload),
        "find" => {
            let (active_id, tabs) = crate::window::native_browser_tabs_json();
            let active_url = tabs
                .iter()
                .find(|t| t["id"].as_u64() == Some(active_id as u64))
                .and_then(|t| t["url"].as_str())
                .unwrap_or("")
                .to_string();
            let expected_origin = reqwest::Url::parse(&active_url)
                .ok()
                .filter(|u| matches!(u.scheme(), "http" | "https"))
                .map(|u| u.origin().ascii_serialization());
            let q = body.get("query").and_then(|v| v.as_str()).unwrap_or("").trim();
            let q_js = serde_json::to_string(q).unwrap_or_else(|_| "\"\"".into());
            let js = format!("if({q_js}) window.find({q_js}, false, false, true);");
            crate::window::send_window_cmd(crate::window::WindowCmd::BrowserEval {
                tab_id: (active_id != 0).then_some(active_id),
                expected_origin,
                script: js,
            })
        }
        "zoom" => {
            let (active_id, tabs) = crate::window::native_browser_tabs_json();
            let active_url = tabs
                .iter()
                .find(|t| t["id"].as_u64() == Some(active_id as u64))
                .and_then(|t| t["url"].as_str())
                .unwrap_or("")
                .to_string();
            let expected_origin = reqwest::Url::parse(&active_url)
                .ok()
                .filter(|u| matches!(u.scheme(), "http" | "https"))
                .map(|u| u.origin().ascii_serialization());
            let pct = body.get("percent").and_then(|v| v.as_u64()).unwrap_or(100).clamp(50, 200);
            let js = format!("document.documentElement.style.zoom = '{pct}%';");
            crate::window::send_window_cmd(crate::window::WindowCmd::BrowserEval {
                tab_id: (active_id != 0).then_some(active_id),
                expected_origin,
                script: js,
            })
        }
        "reader_mode" => {
            let (active_id, tabs) = crate::window::native_browser_tabs_json();
            let active_url = tabs
                .iter()
                .find(|t| t["id"].as_u64() == Some(active_id as u64))
                .and_then(|t| t["url"].as_str())
                .unwrap_or("")
                .to_string();
            let expected_origin = reqwest::Url::parse(&active_url)
                .ok()
                .filter(|u| matches!(u.scheme(), "http" | "https"))
                .map(|u| u.origin().ascii_serialization());
            let js = r#"(() => {
              const id = '__minus-reader-overlay';
              const ex = document.getElementById(id);
              if (ex) { ex.remove(); return; }
              const txt = (document.querySelector('article, main')?.innerText || document.body?.innerText || '').trim();
              const ov = document.createElement('div');
              ov.id = id;
              ov.style.cssText = 'position:fixed;inset:0;z-index:2147483647;background:#12131a;color:#ececf1;overflow-y:auto;padding:40px 24px;font:17px/1.75 Georgia,serif;';
              const inner = document.createElement('div');
              inner.style.cssText = 'max-width:680px;margin:0 auto;white-space:pre-wrap;';
              const bar = document.createElement('div');
              bar.style.cssText = 'display:flex;justify-content:space-between;align-items:center;margin-bottom:24px;padding-bottom:12px;border-bottom:1px solid rgba(255,255,255,0.12);font-family:system-ui,sans-serif;';
              const h = document.createElement('strong');
              h.textContent = document.title || 'Okuma Modu';
              const btn = document.createElement('button');
              btn.textContent = 'Kapat';
              btn.style.cssText = 'padding:5px 12px;border-radius:8px;border:1px solid rgba(255,255,255,0.2);background:rgba(255,255,255,0.08);color:#fff;cursor:pointer;';
              btn.onclick = () => ov.remove();
              bar.appendChild(h); bar.appendChild(btn);
              const bodyEl = document.createElement('div');
              bodyEl.textContent = txt.slice(0, 35000);
              inner.appendChild(bar); inner.appendChild(bodyEl);
              ov.appendChild(inner);
              document.body.appendChild(ov);
            })();"#;
            crate::window::send_window_cmd(crate::window::WindowCmd::BrowserEval {
                tab_id: (active_id != 0).then_some(active_id),
                expected_origin,
                script: js.to_string(),
            })
        }
        "new_tab" => {
            // Adres verilmezse pencere kendi başlangıç sayfasını açar; o sayfa yerel olduğu için adres denetiminden geçmez.
            let url = body.get("url").and_then(|v| v.as_str()).map(str::trim).filter(|u| !is_home_page(u)).unwrap_or("").to_string();
            if !url.is_empty()
                && let Err(e) = resolve_and_validate_parallel_fetch_url_with_mode(&url, false).await
            {
                return Json(json!({ "ok": false, "error": e }));
            }
            crate::window::send_window_cmd(crate::window::WindowCmd::BrowserNewTab(url))
        }
        "switch_tab" => {
            let id = body.get("id").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
            crate::window::send_window_cmd(crate::window::WindowCmd::BrowserSwitchTab(id))
        }
        "close_tab" => {
            let id = body.get("id").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
            crate::window::send_window_cmd(crate::window::WindowCmd::BrowserCloseTab(id))
        }
        other => return Json(json!({ "ok": false, "error": format!("Bilinmeyen eylem: {other}") })),
    };
    let (active_id, tabs) = crate::window::native_browser_tabs_json();
    Json(json!({
        "ok": true,
        "sent": ok,
        "url": crate::window::native_browser_url(),
        "active_id": active_id,
        "tabs": tabs
    }))
}

pub async fn api_browser_native_state() -> Json<Value> {
    let (active_id, tabs) = crate::window::native_browser_tabs_json();
    let cdp_ready = tokio::task::spawn_blocking(|| port_open(LIVE_CDP_PORT))
        .await
        .unwrap_or(false);
    let now = now_ms();
    let last_agent_action = list_live_browser_actions()
        .into_iter()
        .next()
        .filter(|a| {
            let ts = a.get("ts_ms").and_then(|v| v.as_i64()).unwrap_or(0);
            now.saturating_sub(ts) < 8000
        });
    Json(json!({
        "ok": true,
        "visible": crate::window::native_browser_visible(),
        "url": crate::window::native_browser_url(),
        "active_id": active_id,
        "tabs": tabs,
        "cdp_ready": cdp_ready,
        "last_agent_action": last_agent_action
    }))
}

pub async fn api_browser_native_extract(State(state): State<Arc<AppState>>) -> Json<Value> {
    let active_url = crate::window::native_browser_url();
    let target = match cdp_ensure_page_target_for_url(&state.http, LIVE_CDP_PORT, Some(&active_url)).await {
        Ok(t) => t,
        Err(e) => return Json(json!({ "ok": false, "error": e })),
    };
    let ws_url = target
        .get("webSocketDebuggerUrl")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    if ws_url.is_empty() {
        return Json(json!({ "ok": false, "error": "Aktif tarayıcı sekmesi bulunamadı." }));
    }
    match tokio::task::spawn_blocking(move || {
        minus_browser::cdp_run_agent_tool(&ws_url, "browser_snapshot", &json!({}))
    })
    .await
    {
        Ok(Ok(snap)) => Json(json!({
            "ok": true,
            "url": snap.get("url").and_then(|v| v.as_str()).unwrap_or(""),
            "title": snap.get("title").and_then(|v| v.as_str()).unwrap_or(""),
            "text": snap.get("text").and_then(|v| v.as_str()).unwrap_or(""),
            "selection": snap.get("selection").and_then(|v| v.as_str()).unwrap_or(""),
            "console_errors": snap.get("console_errors").cloned().unwrap_or_else(|| json!([])),
            "net_errors": snap.get("net_errors").cloned().unwrap_or_else(|| json!([]))
        })),
        Ok(Err(e)) => Json(json!({ "ok": false, "error": e })),
        Err(e) => Json(json!({ "ok": false, "error": e.to_string() })),
    }
}

async fn resolve_and_validate_parallel_fetch_url(
    raw: &str,
) -> Result<Option<(String, Vec<std::net::SocketAddr>)>, String> {
    resolve_and_validate_parallel_fetch_url_with_mode(raw, cfg!(test)).await
}

async fn resolve_and_validate_parallel_fetch_url_with_mode(
    raw: &str,
    allow_ephemeral_test_loopback: bool,
) -> Result<Option<(String, Vec<std::net::SocketAddr>)>, String> {
    is_safe_browser_navigation_url(raw)?;
    let parsed = reqwest::Url::parse(raw.trim()).map_err(|_| "Geçersiz URL biçimi.".to_string())?;
    let host = parsed
        .host_str()
        .ok_or_else(|| "Geçersiz URL: alan adı boş.".to_string())?;
    let clean = host
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if let Ok(ip) = clean.parse::<std::net::IpAddr>() {
        let port = parsed.port_or_known_default().unwrap_or(80);
        let is_loopback = match ip {
            std::net::IpAddr::V4(v4) => v4.is_loopback(),
            std::net::IpAddr::V6(v6) => {
                v6.is_loopback()
                    || v6.to_ipv4_mapped().map(|v4| v4.is_loopback()).unwrap_or(false)
            }
        };
        let is_minus_port = matches!(port, 8765 | 18081 | 18082 | 18084 | 18500)
            || (9222..=9299).contains(&port)
            || crate::server::actual_web_port() == Some(port);
        if minus_browser::is_private_or_metadata_ip(ip)
            && (!allow_ephemeral_test_loopback || !is_loopback || is_minus_port)
        {
            return Err(format!("SSRF koruması: loopback/özel LAN/metadata IP engellendi: {ip}"));
        }
        return Ok(None);
    }
    if clean == "localhost"
        || clean.ends_with(".localhost")
        || clean == "metadata.google.internal"
        || clean.ends_with(".internal")
    {
        return Err(format!("SSRF koruması: yerel/özel alan adı engellendi: {clean}"));
    }
    let port = parsed.port_or_known_default().unwrap_or(80);
    let resolved: Vec<std::net::SocketAddr> = tokio::net::lookup_host((clean.as_str(), port))
        .await
        .map_err(|_| format!("SSRF koruması: alan adı DNS üzerinden çözümlenemedi: {clean}"))?
        .collect();
    if resolved.is_empty() {
        return Err(format!("SSRF koruması: alan adı için IP adresi bulunamadı: {clean}"));
    }
    for sa in &resolved {
        if minus_browser::is_private_or_metadata_ip(sa.ip()) {
            return Err(format!(
                "SSRF koruması: alan adı özel/yerel IP adresine ({}) çözülüyor: {clean}",
                sa.ip()
            ));
        }
    }
    Ok(Some((clean, resolved)))
}

pub const MAX_PARALLEL_FETCH_URLS: usize = 5;

fn shared_no_redirect_http_client() -> Result<&'static reqwest::Client, String> {
    static CLIENT: std::sync::OnceLock<Result<reqwest::Client, String>> = std::sync::OnceLock::new();
    CLIENT
        .get_or_init(|| {
            reqwest::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .timeout(Duration::from_secs(12))
                .build()
                .map_err(|e| format!("HTTP istemcisi hatası: {e}"))
        })
        .as_ref()
        .map_err(|e| e.clone())
}

/// Görsel tarayıcı sekmesini bozmadan en fazla 5 URL'yi DNS-pinning + hop-by-hop yönlendirme doğrulamasıyla paralel çekip temiz Markdown özeti döner.
pub async fn parallel_fetch_pages(urls: &[String]) -> Vec<Value> {
    let mut join = tokio::task::JoinSet::new();
    for raw in urls.iter().take(MAX_PARALLEL_FETCH_URLS) {
        let u = raw.trim().to_string();
        join.spawn(async move {
            let mut current = u.clone();
            let mut final_resp = None;
            let mut cached_pinned: Option<(String, Vec<std::net::SocketAddr>, reqwest::Client)> = None;
            for _ in 0..=3 {
                let pinned = match resolve_and_validate_parallel_fetch_url(&current).await {
                    Ok(p) => p,
                    Err(err) => return json!({ "url": u, "ok": false, "error": err }),
                };
                let client_ref: &reqwest::Client = if let Some((host, addrs)) = pinned {
                    let reused = cached_pinned.take().filter(|(ch, ca, _)| ch == &host && ca == &addrs);
                    let entry = if let Some(entry) = reused {
                        entry
                    } else {
                        let mut builder = reqwest::Client::builder()
                            .redirect(reqwest::redirect::Policy::none())
                            .timeout(Duration::from_secs(12));
                        if !addrs.is_empty() {
                            builder = builder.resolve_to_addrs(&host, &addrs);
                        }
                        let built = match builder.build() {
                            Ok(c) => c,
                            Err(e) => {
                                return json!({ "url": u, "ok": false, "error": format!("HTTP istemcisi hatası: {e}") });
                            }
                        };
                        (host, addrs, built)
                    };
                    &cached_pinned.insert(entry).2
                } else {
                    match shared_no_redirect_http_client() {
                        Ok(c) => c,
                        Err(e) => return json!({ "url": u, "ok": false, "error": e }),
                    }
                };
                match client_ref.get(&current).timeout(Duration::from_secs(12)).send().await {
                    Ok(resp) => {
                        if resp.status().is_redirection() {
                            let Some(loc) = resp
                                .headers()
                                .get(reqwest::header::LOCATION)
                                .and_then(|v| v.to_str().ok())
                            else {
                                return json!({ "url": u, "ok": false, "error": "Yönlendirme hedefi (Location) boş." });
                            };
                            match resp.url().join(loc) {
                                Ok(next) => {
                                    current = next.to_string();
                                    continue;
                                }
                                Err(e) => {
                                    return json!({ "url": u, "ok": false, "error": format!("Geçersiz yönlendirme URL'si: {e}") });
                                }
                            }
                        }
                        final_resp = Some(resp);
                        break;
                    }
                    Err(e) => return json!({ "url": u, "ok": false, "error": format!("{e}") }),
                }
            }
            let Some(resp) = final_resp else {
                return json!({ "url": u, "ok": false, "error": "Çok fazla yönlendirme (maksimum 3)." });
            };
            let status = resp.status().as_u16();
            match read_response_text_limited(resp, 2 * 1024 * 1024).await {
                Ok(body) => {
                    let md: String = redact_sensitive_text(&html_to_markdown(&body))
                        .chars()
                        .take(3500)
                        .collect();
                    json!({ "url": u, "ok": status < 400, "status": status, "markdown": md })
                }
                Err(e) => json!({ "url": u, "ok": false, "status": status, "error": format!("Yanıt gövdesi okunamadı: {e}") }),
            }
        });
    }
    let mut out = Vec::new();
    while let Some(res) = join.join_next().await {
        if let Ok(v) = res {
            out.push(v);
        }
    }
    out
}

pub async fn api_browser_parallel_fetch(
    State(_state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Json<Value> {
    let urls: Vec<String> = body
        .get("urls")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str().map(|s| s.trim().to_string()))
                .filter(|u| !u.is_empty())
                .take(20)
                .collect()
        })
        .unwrap_or_default();
    if urls.is_empty() {
        return Json(json!({ "ok": false, "error": "urls array is required" }));
    }
    let truncated = urls.len() > MAX_PARALLEL_FETCH_URLS;
    let skipped_urls: Vec<&str> = urls
        .iter()
        .skip(MAX_PARALLEL_FETCH_URLS)
        .map(String::as_str)
        .collect();
    let pages = parallel_fetch_pages(&urls).await;
    Json(json!({
        "ok": true,
        "count": pages.len(),
        "max_urls": MAX_PARALLEL_FETCH_URLS,
        "truncated": truncated,
        "skipped_count": skipped_urls.len(),
        "skipped_urls": skipped_urls,
        "pages": pages
    }))
}

pub async fn api_browser_native_rag_save(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Json<Value> {
    let mut url = body.get("url").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    let mut title = body.get("title").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    let mut text = body.get("text").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    let skip_extract = body.get("no_extract").and_then(|v| v.as_bool()).unwrap_or(false);
    let active_url = crate::window::native_browser_url();
    if text.is_empty() && !skip_extract
        && let Ok(target) = cdp_ensure_page_target_for_url(&state.http, LIVE_CDP_PORT, Some(&active_url)).await {
            let ws_url = target.get("webSocketDebuggerUrl").and_then(|v| v.as_str()).unwrap_or("").to_string();
            if !ws_url.is_empty()
                && let Ok(Ok(snap)) = tokio::task::spawn_blocking(move || {
                    minus_browser::cdp_run_agent_tool(&ws_url, "browser_snapshot", &json!({}))
                }).await {
                    if url.is_empty() { url = snap.get("url").and_then(|v| v.as_str()).unwrap_or("").to_string(); }
                    if title.is_empty() { title = snap.get("title").and_then(|v| v.as_str()).unwrap_or("").to_string(); }
                    text = snap.get("text").and_then(|v| v.as_str()).unwrap_or("").to_string();
                }
        }
    if text.trim().is_empty() {
        return Json(json!({ "ok": false, "error": "Kaydedilecek sayfa metni boş." }));
    }
    const MAX_NATIVE_RAG_BYTES: usize = 2 * 1024 * 1024;
    const MAX_NATIVE_RAG_CHUNKS: usize = 500;
    if text.len() > MAX_NATIVE_RAG_BYTES {
        return Json(json!({ "ok": false, "error": "Sayfa metni 2 MB RAG kayıt sınırını aşıyor." }));
    }
    let doc_path = if url.is_empty() { format!("web/{title}") } else { url.clone() };
    let raw_full = if title.is_empty() { text } else { format!("# {title}\nKaynak: {url}\n\n{text}") };
    let full_text = redact_sensitive_text(&raw_full);
    let mut chunks = minus_rag::chunk_text_smart(&full_text, 750, 100);
    if chunks.len() > MAX_NATIVE_RAG_CHUNKS {
        chunks.truncate(MAX_NATIVE_RAG_CHUNKS);
    }
    let embedded = minus_rag::embed_texts(&state.paths.data_dir, minus_rag::EmbedRole::Document, &chunks).await;
    let mode = embedded.as_ref().map_or("fts5_hash", |e| e.source.label());
    let vecs = embedded.map(|e| e.vectors);
    let data_dir = state.paths.data_dir.clone();
    let res = tokio::task::spawn_blocking(move || {
        let store = minus_rag::RagStore::new(&data_dir);
        store.ingest_text(&doc_path, "web", &full_text, now_ms(), vecs.as_deref())
    })
    .await
    .map_err(|e| e.to_string())
    .and_then(|r| r);
    match res {
        Ok(n) => Json(json!({ "ok": true, "chunks_added": n, "embedding_mode": mode, "url": url })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

pub async fn api_browser_live_state(State(state): State<Arc<AppState>>) -> Json<Value> {
    let running = tokio::task::spawn_blocking(|| port_open(LIVE_CDP_PORT))
        .await
        .unwrap_or(false);
    if !running {
        return Json(json!({
            "ok": true,
            "running": false,
            "cdp_port": LIVE_CDP_PORT,
            "url": "",
            "title": "",
            "tabs": [],
            "actions": list_live_browser_actions()
        }));
    }
    let tabs = cdp_list_tabs(&state.http, LIVE_CDP_PORT)
        .await
        .ok()
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default();
    let page_tabs: Vec<Value> = tabs
        .into_iter()
        .filter(|t| t.get("type").and_then(|v| v.as_str()) == Some("page"))
        .collect();
    let active = page_tabs.first();
    let url = active
        .and_then(|t| t.get("url"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let title = active
        .and_then(|t| t.get("title"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    Json(json!({
        "ok": true,
        "running": true,
        "cdp_port": LIVE_CDP_PORT,
        "url": url,
        "title": title,
        "tabs": page_tabs,
        "actions": list_live_browser_actions()
    }))
}

pub async fn api_browser_live_frame(
    State(state): State<Arc<AppState>>,
    Query(q): Query<HashMap<String, String>>,
) -> Json<Value> {
    let running = tokio::task::spawn_blocking(|| port_open(LIVE_CDP_PORT))
        .await
        .unwrap_or(false);
    if !running {
        return Json(json!({ "ok": false, "running": false }));
    }
    let req_w = q
        .get("w")
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(640)
        .clamp(360, 1920);
    let req_h = q
        .get("h")
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(820)
        .clamp(400, 1440);
    let active_url = crate::window::native_browser_url();
    let target = match cdp_ensure_page_target_for_url(&state.http, LIVE_CDP_PORT, Some(&active_url)).await {
        Ok(t) => t,
        Err(e) => return Json(json!({ "ok": false, "running": true, "error": e })),
    };
    let ws_url = target
        .get("webSocketDebuggerUrl")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let url = target.get("url").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let title = target.get("title").and_then(|v| v.as_str()).unwrap_or("").to_string();
    if ws_url.is_empty() {
        return Json(json!({ "ok": false, "running": true, "error": "webSocketDebuggerUrl bulunamadı." }));
    }
    let needs_resize = last_browser_viewport_store()
        .lock()
        .map(|mut vp| {
            if *vp != (req_w, req_h) {
                *vp = (req_w, req_h);
                true
            } else {
                false
            }
        })
        .unwrap_or(false);
    let frame_res = tokio::task::spawn_blocking(move || {
        if needs_resize && cdp_set_viewport(&ws_url, req_w, req_h, 2.0).is_err()
            && let Ok(mut vp) = last_browser_viewport_store().lock()
        {
            *vp = (0, 0);
        }
        cdp_capture_jpeg(&ws_url, 92)
    })
    .await;
    match frame_res {
        Ok(Ok(b64)) => Json(json!({
            "ok": true,
            "running": true,
            "url": url,
            "title": title,
            "width": req_w,
            "height": req_h,
            "mime": "image/jpeg",
            "frame_b64": b64
        })),
        Ok(Err(e)) => Json(json!({ "ok": false, "running": true, "url": url, "title": title, "error": e })),
        Err(e) => Json(json!({ "ok": false, "running": true, "error": e.to_string() })),
    }
}

pub async fn api_browser_live_action(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Json<Value> {
    let action = body
        .get("action")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if action.is_empty() {
        return Json(json!({ "ok": false, "error": "action gerekli." }));
    }
    let initially_open = tokio::task::spawn_blocking(|| port_open(LIVE_CDP_PORT))
        .await
        .unwrap_or(false);
    if !initially_open {
        let profile_dir = state.paths.data_dir.join("veri").join("cdp-profile");
        let sup = state.supervisor.clone();
        let _ = tokio::task::spawn_blocking(move || {
            launch_cdp_browser(&sup, &profile_dir, LIVE_CDP_PORT)
        })
        .await;
        for _ in 0..25 {
            let ready = tokio::task::spawn_blocking(|| port_open(LIVE_CDP_PORT))
                .await
                .unwrap_or(false);
            if ready {
                break;
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    }
    let active_url = crate::window::native_browser_url();
    let target = match cdp_ensure_page_target_for_url(&state.http, LIVE_CDP_PORT, Some(&active_url)).await {
        Ok(t) => t,
        Err(e) => return Json(json!({ "ok": false, "error": e })),
    };
    let ws_url = target
        .get("webSocketDebuggerUrl")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    if ws_url.is_empty() {
        return Json(json!({ "ok": false, "error": "webSocketDebuggerUrl bulunamadı." }));
    }
    if matches!(action.as_str(), "navigate" | "new_tab")
        && let Some(u) = body.get("url").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty())
        && let Err(e) = resolve_and_validate_parallel_fetch_url_with_mode(u, false).await
    {
        return Json(json!({ "ok": false, "error": e }));
    }
    let act_clone = action.clone();
    let body_clone = body.clone();
    let res = tokio::task::spawn_blocking(move || cdp_dispatch_action(&ws_url, &act_clone, &body_clone)).await;
    record_live_browser_action(&format!("user:{action}"), &body);
    match res {
        Ok(Ok(val)) => Json(json!({ "ok": true, "action": action, "result": val })),
        Ok(Err(e)) => Json(json!({ "ok": false, "action": action, "error": e })),
        Err(e) => Json(json!({ "ok": false, "action": action, "error": e.to_string() })),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn an_empty_new_tab_opens_the_home_page() {
        let home = crate::window::default_home_url();
        for body in [json!({ "action": "new_tab" }), json!({ "action": "new_tab", "url": "" }), json!({ "action": "new_tab", "url": home })] {
            let Json(r) = api_browser_native_action(Json(body.clone())).await;
            assert_eq!(r["ok"], true, "{body} -> {r}");
        }
        let Json(r) = api_browser_native_action(Json(json!({ "action": "new_tab", "url": format!("{home}x") }))).await;
        assert_eq!(r["ok"], false, "{r}");
    }

    #[tokio::test]
    async fn parallel_fetch_validator_and_action_redaction_block_ssrf_and_leaks() {
        let lan = concat!("ht", "tp://10.0.0.5/admin");
        let loopback_web = concat!("ht", "tp://127.0.0.1:18081/api/health");
        let loopback_dyn = concat!("ht", "tp://127.0.0.1:54321/internal");
        let loopback_v6 = concat!("ht", "tp://[::1]:8080/secret");
        let meta_ip = concat!("ht", "tp://169.254.169.254/latest/meta-data");
        let meta = concat!("ht", "tp://metadata.google.internal/computeMetadata/v1/");
        let local_name = concat!("ht", "tp://sub.localhost/secret");
        let unresolvable = concat!("ht", "tps://nonexistent.invalid/page");

        // Üretim modu (allow_ephemeral_test_loopback = false) tüm loopback + LAN + metadata IP'lerini engellemeli
        assert!(resolve_and_validate_parallel_fetch_url_with_mode(lan, false).await.is_err());
        assert!(resolve_and_validate_parallel_fetch_url_with_mode(loopback_web, false).await.is_err());
        assert!(resolve_and_validate_parallel_fetch_url_with_mode(loopback_dyn, false).await.is_err());
        assert!(resolve_and_validate_parallel_fetch_url_with_mode(loopback_v6, false).await.is_err());
        assert!(resolve_and_validate_parallel_fetch_url_with_mode(meta_ip, false).await.is_err());
        assert!(resolve_and_validate_parallel_fetch_url_with_mode(meta, false).await.is_err());
        assert!(resolve_and_validate_parallel_fetch_url_with_mode(local_name, false).await.is_err());
        assert!(resolve_and_validate_parallel_fetch_url_with_mode(unresolvable, false).await.is_err());
        // Test modunda bile Minus'un kendi portları engellenmeli
        assert!(resolve_and_validate_parallel_fetch_url(loopback_web).await.is_err());

        let typed = sanitize_recorded_browser_args(
            "browser_type",
            &json!({ "ref": "3", "text": "SuperSecretPass!2026" }),
        );
        assert_eq!(typed["text"], json!("[REDACTED_INPUT]"));

        let nav_url = concat!("ht", "tps://docs.rs/api?api_key=mySecretKey123&page=1");
        let nav = sanitize_recorded_browser_args("native:navigate", &json!({ "url": nav_url }));
        let nav_s = nav["url"].as_str().unwrap_or("");
        assert!(!nav_s.contains("mySecretKey123"), "nav_s={nav_s}");
        assert!(nav_s.contains("page=1"), "nav_s={nav_s}");
    }
}



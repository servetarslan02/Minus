use axum::{
    extract::{Query, State},
    Json,
};
use minus_agent::AppState;
use minus_browser::{
    cdp_capture_jpeg, cdp_dispatch_action, cdp_ensure_page_target, cdp_list_tabs, cdp_open_tab,
    cdp_set_viewport, html_to_markdown, is_safe_browser_navigation_url, launch_cdp_browser,
    read_response_text_limited, redact_sensitive_text, WebAccessPolicy,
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

pub fn record_live_browser_action(tool: &str, args: &Value) {
    if let Ok(mut list) = live_browser_actions_store().lock() {
        list.push(json!({
            "ts_ms": now_ms(),
            "tool": tool,
            "args": args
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
    let stopped = state.supervisor.stop_child("cdp-browser");
    if let Ok(mut vp) = last_browser_viewport_store().lock() {
        *vp = (0, 0);
    }
    let running = tokio::task::spawn_blocking(|| port_open(LIVE_CDP_PORT))
        .await
        .unwrap_or(false);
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
            if let Err(e) = is_safe_browser_navigation_url(&target) {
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
            let q = body.get("query").and_then(|v| v.as_str()).unwrap_or("").trim();
            let q_js = serde_json::to_string(q).unwrap_or_else(|_| "\"\"".into());
            let js = format!("if({q_js}) window.find({q_js}, false, false, true);");
            crate::window::send_window_cmd(crate::window::WindowCmd::BrowserEval(js))
        }
        "zoom" => {
            let pct = body.get("percent").and_then(|v| v.as_u64()).unwrap_or(100).clamp(50, 200);
            let js = format!("document.documentElement.style.zoom = '{pct}%';");
            crate::window::send_window_cmd(crate::window::WindowCmd::BrowserEval(js))
        }
        "reader_mode" => {
            let js = r#"(() => {
              const id = '__jarvis-reader-overlay';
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
            crate::window::send_window_cmd(crate::window::WindowCmd::BrowserEval(js.to_string()))
        }
        "new_tab" => {
            let url = body
                .get("url")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(crate::window::DEFAULT_HOME_URL)
                .to_string();
            if let Err(e) = is_safe_browser_navigation_url(&url) {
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
    let target = match cdp_ensure_page_target(&state.http, LIVE_CDP_PORT).await {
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

/// Görsel tarayıcı sekmesini bozmadan en fazla 5 URL'yi paralel çekip temiz Markdown özeti döner.
pub async fn parallel_fetch_pages(http: &reqwest::Client, urls: &[String]) -> Vec<Value> {
    let mut join = tokio::task::JoinSet::new();
    for raw in urls.iter().take(5) {
        let u = raw.trim().to_string();
        if let Err(err) = is_safe_browser_navigation_url(&u) {
            join.spawn(async move { json!({ "url": u, "ok": false, "error": err }) });
            continue;
        }
        let client = http.clone();
        join.spawn(async move {
            match client.get(&u).timeout(Duration::from_secs(12)).send().await {
                Ok(resp) => {
                    let final_url = resp.url().as_str().to_string();
                    if let Err(err) = is_safe_browser_navigation_url(&final_url) {
                        return json!({ "url": u, "ok": false, "error": err });
                    }
                    let status = resp.status().as_u16();
                    let body = read_response_text_limited(resp, 2 * 1024 * 1024)
                        .await
                        .unwrap_or_default();
                    let md: String = redact_sensitive_text(&html_to_markdown(&body))
                        .chars()
                        .take(3500)
                        .collect();
                    json!({ "url": u, "ok": status < 400, "status": status, "markdown": md })
                }
                Err(e) => json!({ "url": u, "ok": false, "error": format!("{e}") }),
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
    State(state): State<Arc<AppState>>,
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
    let pages = parallel_fetch_pages(&state.http, &urls).await;
    Json(json!({ "ok": true, "count": pages.len(), "pages": pages }))
}

pub async fn api_browser_native_rag_save(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Json<Value> {
    let mut url = body.get("url").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    let mut title = body.get("title").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    let mut text = body.get("text").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    let skip_extract = body.get("no_extract").and_then(|v| v.as_bool()).unwrap_or(false);
    if text.is_empty() && !skip_extract
        && let Ok(target) = cdp_ensure_page_target(&state.http, LIVE_CDP_PORT).await {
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
    let doc_path = if url.is_empty() { format!("web/{title}") } else { url.clone() };
    let raw_full = if title.is_empty() { text } else { format!("# {title}\nKaynak: {url}\n\n{text}") };
    let full_text = redact_sensitive_text(&raw_full);
    let chunks = minus_rag::chunk_text_smart(&full_text, 750, 100);
    let (vecs, mode) = minus_rag::fetch_embeddings_smart(&state.http, &state.paths.data_dir, &chunks).await;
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
    let target = match cdp_ensure_page_target(&state.http, LIVE_CDP_PORT).await {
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
    let target = match cdp_ensure_page_target(&state.http, LIVE_CDP_PORT).await {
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


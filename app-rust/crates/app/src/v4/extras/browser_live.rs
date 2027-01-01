use axum::{
    extract::State,
    Json,
};
use minus_agent::AppState;
use minus_browser::{cdp_ensure_page_target_for_url, is_safe_browser_navigation_url_async, redact_json_value, redact_sensitive_text};
use minus_core::{now_ms, port_open};
use serde_json::{json, Value};
use std::sync::Arc;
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

/// `localhost:3000` ya da `127.0.0.1:5173/sayfa` gibi, şemasız yazılmış yerel adres mi?
fn is_this_computer(typed: &str) -> bool {
    let host = typed.split(['/', '?', '#']).next().unwrap_or("");
    let (name, port) = host.split_once(':').unwrap_or((host, "80"));
    (name == "localhost" || name == "127.0.0.1") && port.parse::<u16>().is_ok()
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
            } else if is_this_computer(&lower_raw) {
                // Geliştirme sunucuları https konuşmaz.
                format!("http://{raw}")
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
            if let Err(e) = is_safe_browser_navigation_url_async(&target).await {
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
            let pct = body.get("percent").and_then(Value::as_u64).unwrap_or(100).clamp(50, 200) as u32;
            crate::window::send_window_cmd(crate::window::WindowCmd::BrowserZoom(pct))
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
              const light = matchMedia('(prefers-color-scheme: light)').matches;
              const [bg, fg, line] = light ? ['#f8f8f5', '#16161a', 'rgba(24,24,27,.14)'] : ['#0a0b0d', '#eceef2', 'rgba(255,255,255,.14)'];
              const ov = document.createElement('div');
              ov.id = id;
              ov.style.cssText = `position:fixed;inset:0;z-index:2147483647;background:${bg};color:${fg};overflow-y:auto;padding:40px 24px;font:17px/1.75 Georgia,serif;`;
              const inner = document.createElement('div');
              inner.style.cssText = 'max-width:680px;margin:0 auto;white-space:pre-wrap;';
              const bar = document.createElement('div');
              bar.style.cssText = `display:flex;justify-content:space-between;align-items:center;gap:16px;margin-bottom:24px;padding-bottom:12px;border-bottom:1px solid ${line};font-family:system-ui,sans-serif;`;
              const h = document.createElement('strong');
              h.textContent = document.title || 'Okuma görünümü';
              const btn = document.createElement('button');
              btn.textContent = 'Kapat';
              btn.style.cssText = `padding:5px 12px;border-radius:8px;border:1px solid ${line};background:transparent;color:${fg};font:13px system-ui,sans-serif;cursor:pointer;`;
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
            let url = body.get("url").and_then(|v| v.as_str()).map(str::trim).filter(|u| !crate::window::is_home_url(u)).unwrap_or("").to_string();
            if !url.is_empty()
                && let Err(e) = is_safe_browser_navigation_url_async(&url).await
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
    if text.len() > MAX_NATIVE_RAG_BYTES {
        return Json(json!({ "ok": false, "error": "Sayfa metni 2 MB RAG kayıt sınırını aşıyor." }));
    }
    let doc_path = if url.is_empty() { format!("web/{title}") } else { url.clone() };
    let raw_full = if title.is_empty() { text } else { format!("# {title}\nKaynak: {url}\n\n{text}") };
    let full_text = redact_sensitive_text(&raw_full);
    match minus_rag::RagStore::new(&state.paths.data_dir).ingest(&doc_path, "web", &full_text, now_ms()).await {
        Ok(done) => Json(json!({ "ok": true, "chunks_added": done.chunks, "embedding_mode": done.mode, "url": url })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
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
    async fn the_address_bar_opens_local_servers_but_not_minus_or_the_home_network() {
        let go = async |url: &str| api_browser_native_action(Json(json!({ "action": "navigate", "url": url }))).await.0["ok"] == true;
        for url in ["localhost:3000", "127.0.0.1:5173/sayfa?a=1", "http://localhost:3000/"] {
            assert!(go(url).await, "{url}");
        }
        for url in ["http://127.0.0.1:18081/api/health", "localhost:9222/json", "127.0.0.1:8765/api/status", "http://10.0.0.5/admin", "http://169.254.169.254/latest/meta-data", "http://metadata.google.internal/", "https://nonexistent.invalid/page", "file:///C:/Windows/win.ini"] {
            assert!(!go(url).await, "{url}");
        }
        assert!(!is_this_computer("localhost nedir") && !is_this_computer("localhost.evil.com:80"));
    }

    #[test]
    fn recorded_actions_hide_typed_text_and_keys() {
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



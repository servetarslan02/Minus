//! CDP HTTP sekme kontrolü, YouTube transkript çıkarıcı ve çok kaynaklı Derin Araştırma orkestratörü.

mod agent_tools;
mod youtube;
pub use agent_tools::cdp_run_agent_tool;
pub use youtube::{fetch_youtube_transcript, youtube_video_id};
mod ws;
pub use ws::{cdp_ws_command, validate_ws_handshake_response};
use ws::{validate_finite_coord, cdp_ws_command_with_timeout};
use reqwest::Client;
use serde_json::{json, Value};
use std::{
    io::{Read, Write},
    net::TcpStream,
    sync::atomic::{AtomicU32, Ordering},
    time::{Duration, Instant},
};

fn is_eligible_browser_page_target(t: &Value) -> bool {
    let is_page = t.get("type").and_then(|v| v.as_str()) == Some("page");
    let has_ws = t
        .get("webSocketDebuggerUrl")
        .and_then(|v| v.as_str())
        .map(|s| !s.is_empty())
        .unwrap_or(false);
    let url = t.get("url").and_then(|v| v.as_str()).unwrap_or("").trim();
    let web_port = minus_core::web_port();
    let is_minus_ui = if let Ok(parsed) = reqwest::Url::parse(url) {
        let host = parsed
            .host_str()
            .unwrap_or("")
            .trim_start_matches('[')
            .trim_end_matches(']')
            .trim_end_matches('.')
            .to_ascii_lowercase();
        let is_local = host == "127.0.0.1" || host == "localhost" || host == "::1";
        let port = parsed.port_or_known_default().unwrap_or(0);
        if is_local && (port == 8765 || port == web_port) {
            let path = parsed.path();
            let low_path = path.to_ascii_lowercase();
            let has_dot_trick = low_path.contains("..") || low_path.contains("%2e");
            let is_browser_home =
                !has_dot_trick && (path == "/browser-home" || path.starts_with("/browser-home/"));
            !is_browser_home
        } else {
            false
        }
    } else {
        false
    };
    is_page && has_ws && !is_minus_ui
}

/// Etkin sekmenin CDP hedefini seçer. Hangi sekme olduğu belli değilse tahmin etmez: yanlış sayfaya tıklanır ya da
/// yanlış sayfa okunurdu.
fn select_page_target(tabs: &[Value], preferred_url: Option<&str>) -> Option<Value> {
    let eligible: Vec<&Value> = tabs.iter().filter(|t| is_eligible_browser_page_target(t)).collect();
    let Some(preferred) = preferred_url.map(str::trim).filter(|s| !s.is_empty()) else {
        return eligible.first().map(|t| (*t).clone());
    };
    let url = |t: &Value| t.get("url").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let plain = |u: &str| u.split('#').next().unwrap_or(u).trim_end_matches('/').to_string();
    let host = |u: &str| reqwest::Url::parse(u).ok().and_then(|u| u.host_str().map(|h| h.trim_start_matches("www.").to_string()));
    let only = |hits: Vec<&&Value>| (hits.len() == 1).then(|| (**hits[0]).clone());
    if let Some(exact) = eligible.iter().find(|t| url(t) == preferred).or_else(|| eligible.iter().find(|t| plain(&url(t)) == plain(preferred))) {
        return Some((*exact).clone());
    }
    // Sayfa kendi adresini değiştirmiş olabilir (yönlendirme, tek sayfalık uygulama).
    let preferred_host = host(preferred);
    only(eligible.iter().filter(|t| preferred_host.is_some() && host(&url(t)) == preferred_host).collect())
        .or_else(|| only(eligible.iter().collect()))
}

/// Tercih edilen aktif sekme URL'sine göre eşleşen CDP `page` hedefini döner.
pub async fn cdp_ensure_page_target_for_url(
    http: &Client,
    cdp_port: u16,
    preferred_url: Option<&str>,
) -> Result<Value, String> {
    let tabs = cdp_list_tabs(http, cdp_port).await?;
    if let Some(arr) = tabs.as_array()
        && let Some(page) = select_page_target(arr, preferred_url)
    {
        return Ok(page);
    }
    Err("Sağ tarayıcı sekmesi henüz açık değil ya da etkin sekme ayırt edilemedi; sayfa yükleniyorsa birazdan yeniden dene.".to_string())
}

/// Kullanıcı müdahalesi eylemlerini doğrudan CDP üzerinden aktif sekmeye uygular.
fn cdp_dispatch_action(ws_url: &str, action: &str, payload: &Value) -> Result<Value, String> {
    match action {
        "navigate" => {
            let mut url = payload.get("url").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
            if url.is_empty() {
                return Err("URL gerekli.".into());
            }
            if !url.contains("://") && !url.eq_ignore_ascii_case("about:blank") {
                url = format!("https://{url}");
            }
            crate::is_safe_browser_navigation_url(&url)?;
            cdp_ws_command(ws_url, "Page.navigate", json!({ "url": url }))
        }
        "reload" => cdp_ws_command(ws_url, "Page.reload", json!({})),
        "back" | "forward" => {
            cdp_history(ws_url, action)
        }
        "click" => {
            let x = validate_finite_coord(payload.get("x"), 0.0, 0.0, 16384.0, "x")?;
            let y = validate_finite_coord(payload.get("y"), 0.0, 0.0, 16384.0, "y")?;
            let _ = cdp_ws_command(
                ws_url,
                "Input.dispatchMouseEvent",
                json!({ "type": "mousePressed", "x": x, "y": y, "button": "left", "clickCount": 1 }),
            )?;
            cdp_ws_command(
                ws_url,
                "Input.dispatchMouseEvent",
                json!({ "type": "mouseReleased", "x": x, "y": y, "button": "left", "clickCount": 1 }),
            )
        }
        "scroll" => {
            let x = validate_finite_coord(payload.get("x"), 640.0, 0.0, 16384.0, "x")?;
            let y = validate_finite_coord(payload.get("y"), 400.0, 0.0, 16384.0, "y")?;
            let dx = validate_finite_coord(payload.get("deltaX"), 0.0, -20000.0, 20000.0, "deltaX")?;
            let dy = validate_finite_coord(payload.get("deltaY"), 180.0, -20000.0, 20000.0, "deltaY")?;
            cdp_ws_command(
                ws_url,
                "Input.dispatchMouseEvent",
                json!({ "type": "mouseWheel", "x": x, "y": y, "deltaX": dx, "deltaY": dy }),
            )
        }
        "type" => {
            cdp_type_text(ws_url, payload)
        }
        "key" => {
            cdp_press_key(ws_url, payload)
        }
        other => Err(format!("Bilinmeyen canlı tarayıcı eylemi: {other}")),
    }
}

fn cdp_history(ws_url: &str, action: &str) -> Result<Value, String> {
    let hist = cdp_ws_command(ws_url, "Page.getNavigationHistory", json!({}))?;
    let cur = hist.get("currentIndex").and_then(|v| v.as_i64()).unwrap_or(0);
    let target_idx = if action == "back" { cur - 1 } else { cur + 1 };
    let entry_id = usize::try_from(target_idx)
        .ok()
        .and_then(|idx| {
            hist.get("entries")
                .and_then(|v| v.as_array())
                .and_then(|arr| arr.get(idx))
        })
        .and_then(|e| e.get("id"))
        .and_then(|v| v.as_i64());
    if let Some(eid) = entry_id {
        cdp_ws_command(ws_url, "Page.navigateToHistoryEntry", json!({ "entryId": eid }))
    } else {
        Ok(json!({ "ok": true, "noop": true }))
    }
}

fn cdp_type_text(ws_url: &str, payload: &Value) -> Result<Value, String> {
    let text = payload.get("text").and_then(|v| v.as_str()).unwrap_or("");
    if !text.is_empty() {
        let _ = cdp_ws_command(ws_url, "Input.insertText", json!({ "text": text }))?;
    }
    if payload.get("enter").and_then(|v| v.as_bool()) == Some(true) {
        let _ = cdp_ws_command(
            ws_url,
            "Input.dispatchKeyEvent",
            json!({ "type": "keyDown", "key": "Enter", "code": "Enter", "windowsVirtualKeyCode": 13 }),
        )?;
        let _ = cdp_ws_command(
            ws_url,
            "Input.dispatchKeyEvent",
            json!({ "type": "keyUp", "key": "Enter", "code": "Enter", "windowsVirtualKeyCode": 13 }),
        )?;
    }
    Ok(json!({ "ok": true }))
}

fn cdp_press_key(ws_url: &str, payload: &Value) -> Result<Value, String> {
    let key = payload.get("key").and_then(|v| v.as_str()).unwrap_or("Enter");
    let vkey = match key {
        "Enter" => 13,
        "Backspace" => 8,
        "Escape" => 27,
        "Tab" => 9,
        "Delete" => 46,
        "ArrowLeft" => 37,
        "ArrowUp" => 38,
        "ArrowRight" => 39,
        "ArrowDown" => 40,
        "Home" => 36,
        "End" => 35,
        " " => 32,
        _ => 0,
    };
    if vkey == 0 && key.chars().count() == 1 {
        cdp_ws_command(ws_url, "Input.insertText", json!({ "text": key }))
    } else {
        let code = if key == " " { "Space" } else { key };
        let _ = cdp_ws_command(
            ws_url,
            "Input.dispatchKeyEvent",
            json!({ "type": "keyDown", "key": key, "code": code, "windowsVirtualKeyCode": vkey }),
        )?;
        cdp_ws_command(
            ws_url,
            "Input.dispatchKeyEvent",
            json!({ "type": "keyUp", "key": key, "code": code, "windowsVirtualKeyCode": vkey }),
        )
    }
}

/// Çalışan CDP tarayıcıdaki açık sekmeleri listeler (`http://127.0.0.1:{port}/json/list`).
async fn cdp_list_tabs(http: &Client, cdp_port: u16) -> Result<Value, String> {
    const MAX_CDP_LIST_BYTES: usize = 4 * 1024 * 1024;
    let resp = http
        .get(format!("{}/json/list", minus_core::local_url(cdp_port)))
        .timeout(Duration::from_secs(5))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let status = resp.status();
    if !status.is_success() {
        return Err(format!("CDP sekme listesi HTTP {status} döndü."));
    }
    if resp.content_length().unwrap_or(0) > MAX_CDP_LIST_BYTES as u64 {
        return Err("CDP sekme listesi yanıtı boyut sınırını aştı.".into());
    }
    let bytes = resp.bytes().await.map_err(|e| e.to_string())?;
    if bytes.len() > MAX_CDP_LIST_BYTES {
        return Err("CDP sekme listesi yanıtı boyut sınırını aştı.".into());
    }
    serde_json::from_slice::<Value>(&bytes).map_err(|e| e.to_string())
}

#[cfg(test)]
mod ws_tests {
    use super::*;
    use super::ws::*;
    use std::io::Cursor;

    #[test]
    fn localhost_ws_url_rejects_remote_hosts() {
        assert!(parse_localhost_ws_url("ws://127.0.0.1:9222/devtools/page/1").is_ok());
        assert!(parse_localhost_ws_url("ws://evil.com:9222/devtools/page/1").is_err());
        assert!(parse_localhost_ws_url("wss://127.0.0.1:9222/x").is_err());
        assert!(parse_localhost_ws_url("ws://127.0.0.1:9222/x\r\nInjected: 1").is_err());
    }

    #[test]
    fn ws_masked_frame_encode_and_parse_7_16_bit_lengths() {
        let small = b"merhaba";
        let encoded = encode_ws_masked_text_frame(small, [0xAA, 0xBB, 0xCC, 0xDD]);
        assert_eq!(encoded[0], 0x81);
        assert_eq!(encoded[1], 0x80 | 7);
        let (fin, op, decoded) = read_ws_frame(&mut Cursor::new(encoded)).unwrap();
        assert!(fin);
        assert_eq!(op, 0x01);
        assert_eq!(decoded, small);

        let med = vec![b'x'; 300];
        let enc16 = encode_ws_masked_text_frame(&med, [1, 2, 3, 4]);
        assert_eq!(enc16[1], 0x80 | 126);
        let (fin2, op2, dec2) = read_ws_frame(&mut Cursor::new(enc16)).unwrap();
        assert!(fin2);
        assert_eq!(op2, 0x01);
        assert_eq!(dec2.len(), 300);
    }

    #[test]
    fn ws_frame_rejects_oversized_64bit_length_and_navigate_enforces_policy() {
        let mut bad = vec![0x81, 127];
        bad.extend_from_slice(&(u64::MAX / 2).to_be_bytes());
        assert!(read_ws_frame(&mut Cursor::new(bad)).is_err());

        // cdp_dispatch_action("navigate") yerel motor/CDP portlarını ve tehlikeli şemaları reddetmeli
        assert!(cdp_dispatch_action("ws://127.0.0.1:9222/x", "navigate", &json!({ "url": "javascript:alert(1)" })).is_err());
        assert!(cdp_dispatch_action("ws://127.0.0.1:9222/x", "navigate", &json!({ "url": "file:///C:/Windows/win.ini" })).is_err());
        assert!(cdp_dispatch_action("ws://127.0.0.1:9222/x", "navigate", &json!({ "url": "http://127.0.0.1:18081/v1/models" })).is_err());
        assert!(cdp_dispatch_action("ws://127.0.0.1:9222/x", "navigate", &json!({ "url": "http://127.0.0.1:9222/json/list" })).is_err());

        // cdp_run_agent_tool("browser_navigate") özel/loopback ağlara erişimi engellemeli
        assert!(cdp_run_agent_tool("ws://127.0.0.1:9222/x", "browser_navigate", &json!({ "url": "http://127.0.0.1:8765/" })).is_err());
        assert!(cdp_run_agent_tool("ws://127.0.0.1:9222/x", "browser_navigate", &json!({ "url": "http://10.0.0.1/admin" })).is_err());
    }

    #[test]
    fn cdp_screenshot_extracts_top_level_data_from_mock_ws_server() {
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let srv = std::thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let mut req_buf = [0u8; 1024];
            let n = sock.read(&mut req_buf).unwrap_or(0);
            let req_s = String::from_utf8_lossy(&req_buf[..n]);
            let key = req_s
                .lines()
                .find_map(|l| {
                    let (k, v) = l.split_once(':')?;
                    k.trim().eq_ignore_ascii_case("sec-websocket-key").then(|| v.trim().to_string())
                })
                .unwrap_or_default();
            let accept = compute_ws_accept(&key);
            let hdr = format!(
                "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n"
            );
            let _ = sock.write_all(hdr.as_bytes());
            let _ = read_ws_frame(&mut sock).unwrap();
            let resp_json = br#"{"id":1,"result":{"data":"ZmFrZWpwZWc="}}"#;
            let mut out = vec![0x81, resp_json.len() as u8];
            out.extend_from_slice(resp_json);
            let _ = sock.write_all(&out);
        });

        let ws_url = format!("ws://127.0.0.1:{port}/devtools/page/test");
        let res = cdp_run_agent_tool(&ws_url, "browser_screenshot", &json!({ "badges": false })).unwrap();
        assert_eq!(res["ok"], json!(true));
        assert_eq!(res["data_url"], json!("data:image/jpeg;base64,ZmFrZWpwZWc="));
        let _ = srv.join();
    }

    #[test]
    fn ws_key_accept_rfc6455_and_active_tab_selection_work() {
        assert_eq!(
            compute_ws_accept("dGhlIHNhbXBsZSBub25jZQ=="),
            "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="
        );
        let k1 = build_ws_key();
        let k2 = build_ws_key();
        assert_eq!(k1.len(), 24);
        assert_ne!(k1, k2);

        let big_ping = vec![0x42u8; 200];
        let pong = encode_ws_pong_frame(&big_ping, [1, 2, 3, 4]);
        assert_eq!(pong[0], 0x8A);
        assert_eq!(pong[1], 0x80 | 125);
        assert_eq!(pong.len(), 2 + 4 + 125);

        let ui_url = concat!("ht", "tp://127.0.0.1:8765/");
        let tab1_url = concat!("ht", "tps://first.invalid/page");
        let tab2_url = concat!("ht", "tps://second.invalid/target");
        let tabs = vec![
            json!({ "type": "page", "url": ui_url, "webSocketDebuggerUrl": "ws://127.0.0.1:9222/ui" }),
            json!({ "type": "page", "url": tab1_url, "webSocketDebuggerUrl": "ws://127.0.0.1:9222/t1" }),
            json!({ "type": "page", "url": tab2_url, "webSocketDebuggerUrl": "ws://127.0.0.1:9222/t2" }),
        ];
        let picked = select_page_target(&tabs, Some(tab2_url)).unwrap();
        assert_eq!(picked["webSocketDebuggerUrl"], json!("ws://127.0.0.1:9222/t2"));
        let pick = |tabs: &[Value], url: &str| select_page_target(tabs, Some(url)).map(|t| t["webSocketDebuggerUrl"].as_str().unwrap().rsplit('/').next().unwrap().to_string());
        assert_eq!(pick(&tabs, &format!("{tab2_url}/sonuc?x=1#b")).as_deref(), Some("t2"), "aynı sitede yer değiştiren sayfa");
        assert_eq!(pick(&tabs, concat!("ht", "tps://third.invalid/")), None, "etkin sekme yoksa başka sayfada işlem yapılmaz");
        assert_eq!(pick(&tabs[..2], concat!("ht", "tps://third.invalid/")).as_deref(), Some("t1"), "tek sekme varsa odur");
        let mut blank = tabs.clone();
        blank.insert(0, json!({ "type": "page", "url": "", "webSocketDebuggerUrl": "ws://127.0.0.1:9222/bos" }));
        assert_eq!(pick(&blank, &format!("{tab2_url}#bolum")).as_deref(), Some("t2"), "adresi boş sekme etkin sekme sayılmaz");

        // [::1]:8765 Minus UI sekmesi de dışlanmalı, /browser-home izinli olmalı
        let v6_ui = json!({ "type": "page", "url": "http://[::1]:8765/", "webSocketDebuggerUrl": "ws://127.0.0.1:9222/v6" });
        let v6_home = json!({ "type": "page", "url": "http://[::1]:8765/browser-home", "webSocketDebuggerUrl": "ws://127.0.0.1:9222/v6h" });
        assert!(!is_eligible_browser_page_target(&v6_ui));
        assert!(is_eligible_browser_page_target(&v6_home));
        assert_ne!(next_ws_mask(), next_ws_mask());
    }

    #[test]
    fn p16_ws_handshake_validation_and_finite_coord_bounds() {
        let accept = compute_ws_accept("dGhlIHNhbXBsZSBub25jZQ==");
        let ok_hdr = format!(
            "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nSec-WebSocket-Accept: {accept}\r\n\r\n"
        );
        assert!(validate_ws_handshake_response(&ok_hdr, &accept).is_ok());

        // Yıkıcı: başlık değerinde "101" geçse bile durum satırı 200 ise reddedilmeli
        let spoof_200 = format!(
            "HTTP/1.1 200 OK\r\nX-Fake: 101 \r\nSec-WebSocket-Accept: {accept}\r\n\r\n"
        );
        assert!(validate_ws_handshake_response(&spoof_200, &accept).is_err());

        // Yıkıcı: yanlış veya eksik Sec-WebSocket-Accept reddedilmeli
        let bad_accept = "HTTP/1.1 101 Switching Protocols\r\nSec-WebSocket-Accept: wrong\r\n\r\n";
        assert!(validate_ws_handshake_response(bad_accept, &accept).is_err());
        let missing_accept = "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\n\r\n";
        assert!(validate_ws_handshake_response(missing_accept, &accept).is_err());

        // P16-5: validate_finite_coord sınır ve tip doğrulaması
        assert_eq!(validate_finite_coord(None, 640.0, 0.0, 16384.0, "x").unwrap(), 640.0);
        assert_eq!(validate_finite_coord(Some(&json!(null)), 180.0, -20000.0, 20000.0, "dy").unwrap(), 180.0);
        assert_eq!(validate_finite_coord(Some(&json!(120.5)), 0.0, 0.0, 16384.0, "x").unwrap(), 120.5);
        assert!(validate_finite_coord(Some(&json!(-1.0)), 0.0, 0.0, 16384.0, "x").is_err());
        assert!(validate_finite_coord(Some(&json!(99999.0)), 0.0, 0.0, 16384.0, "x").is_err());
        assert!(validate_finite_coord(Some(&json!("120")), 0.0, 0.0, 16384.0, "x").is_err());

        // cdp_dispatch_action("click"/"scroll") sınır dışı koordinatı WS açmadan reddetmeli
        assert!(cdp_dispatch_action("ws://127.0.0.1:9222/x", "click", &json!({ "x": -5, "y": 10 })).is_err());
        assert!(cdp_dispatch_action("ws://127.0.0.1:9222/x", "scroll", &json!({ "deltaY": 999999 })).is_err());
    }
}


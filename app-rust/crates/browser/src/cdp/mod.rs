//! CDP HTTP sekme kontrolü, YouTube transkript çıkarıcı ve çok kaynaklı Derin Araştırma orkestratörü.

mod agent_tools;
mod research;
pub use agent_tools::cdp_run_agent_tool;
pub use research::{execute_deep_research, fetch_youtube_transcript, xml_captions_to_text};
use crate::WebAccessPolicy;
use reqwest::Client;
use serde_json::{json, Value};
use std::{
    io::{Read, Write},
    net::TcpStream,
    sync::atomic::{AtomicU32, Ordering},
    time::{Duration, Instant},
};

fn parse_localhost_ws_url(ws_url: &str) -> Result<(u16, String), String> {
    let rest = ws_url
        .strip_prefix("ws://")
        .ok_or_else(|| format!("Desteklenmeyen CDP WebSocket şeması: {ws_url}"))?;
    let (host_port, path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };
    let (host, port_str) = host_port
        .rsplit_once(':')
        .ok_or_else(|| format!("CDP WebSocket portu bulunamadı: {ws_url}"))?;
    if host != "127.0.0.1" && host != "localhost" {
        return Err(format!("Yalnızca localhost CDP bağlantılarına izin verilir: {host}"));
    }
    if path.contains('\r') || path.contains('\n') {
        return Err("Geçersiz CDP WebSocket yolu (CRLF yasak).".into());
    }
    let port: u16 = port_str
        .parse()
        .map_err(|_| format!("Geçersiz CDP portu: {port_str}"))?;
    Ok((port, path.to_string()))
}

fn encode_ws_masked_text_frame(payload: &[u8], mask: [u8; 4]) -> Vec<u8> {
    let mut frame = Vec::with_capacity(payload.len() + 14);
    frame.push(0x81); // FIN + Text opcode
    let len = payload.len();
    if len < 126 {
        frame.push(0x80 | (len as u8));
    } else if len <= u16::MAX as usize {
        frame.push(0x80 | 126);
        frame.extend_from_slice(&(len as u16).to_be_bytes());
    } else {
        frame.push(0x80 | 127);
        frame.extend_from_slice(&(len as u64).to_be_bytes());
    }
    frame.extend_from_slice(&mask);
    for (i, b) in payload.iter().enumerate() {
        frame.push(b ^ mask[i & 3]);
    }
    frame
}

fn read_ws_frame<R: Read>(stream: &mut R) -> Result<(bool, u8, Vec<u8>), String> {
    let mut hdr = [0u8; 2];
    stream.read_exact(&mut hdr).map_err(|e| format!("WS başlık okuma: {e}"))?;
    let fin = (hdr[0] & 0x80) != 0;
    let opcode = hdr[0] & 0x0F;
    let masked = (hdr[1] & 0x80) != 0;
    let len_code = hdr[1] & 0x7F;
    let len: usize = match len_code {
        0..=125 => len_code as usize,
        126 => {
            let mut ext = [0u8; 2];
            stream.read_exact(&mut ext).map_err(|e| format!("WS len16: {e}"))?;
            u16::from_be_bytes(ext) as usize
        }
        _ => {
            let mut ext = [0u8; 8];
            stream.read_exact(&mut ext).map_err(|e| format!("WS len64: {e}"))?;
            let len64 = u64::from_be_bytes(ext);
            if len64 > 20 * 1024 * 1024 {
                return Err(format!("WS çerçevesi çok büyük: {len64} bayt"));
            }
            len64 as usize
        }
    };
    if len > 20 * 1024 * 1024 {
        return Err(format!("WS çerçevesi çok büyük: {len} bayt"));
    }
    let mask = if masked {
        let mut m = [0u8; 4];
        stream.read_exact(&mut m).map_err(|e| format!("WS mask: {e}"))?;
        Some(m)
    } else {
        None
    };
    let mut data = vec![0u8; len];
    if len > 0 {
        stream.read_exact(&mut data).map_err(|e| format!("WS gövde: {e}"))?;
    }
    if let Some(m) = mask {
        for (i, b) in data.iter_mut().enumerate() {
            *b ^= m[i & 3];
        }
    }
    Ok((fin, opcode, data))
}

/// Saf-Rust RFC 6455 localhost CDP WebSocket istemcisi (ek crate gerektirmez).
pub fn cdp_ws_command(ws_url: &str, method: &str, params: Value) -> Result<Value, String> {
    let (port, path) = parse_localhost_ws_url(ws_url)?;
    let addr = format!("127.0.0.1:{port}");
    let mut stream = TcpStream::connect_timeout(
        &addr.parse().map_err(|e: std::net::AddrParseError| e.to_string())?,
        Duration::from_secs(4),
    )
    .map_err(|e| format!("CDP bağlantı hatası ({addr}): {e}"))?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(8)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(8)));

    let handshake = format!(
        "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n"
    );
    stream
        .write_all(handshake.as_bytes())
        .map_err(|e| format!("CDP handshake yazma: {e}"))?;

    let mut hdr_buf: Vec<u8> = Vec::with_capacity(512);
    let mut single = [0u8; 1];
    loop {
        stream.read_exact(&mut single).map_err(|e| format!("CDP handshake okuma: {e}"))?;
        hdr_buf.push(single[0]);
        if hdr_buf.len() >= 4 && &hdr_buf[hdr_buf.len() - 4..] == b"\r\n\r\n" {
            break;
        }
        if hdr_buf.len() > 8192 {
            return Err("CDP handshake yanıtı çok uzun.".into());
        }
    }
    let hdr_str = String::from_utf8_lossy(&hdr_buf);
    if !hdr_str.contains(" 101 ") {
        return Err(format!("CDP WebSocket yükseltme başarısız: {}", hdr_str.lines().next().unwrap_or("")));
    }

    let req = json!({ "id": 1, "method": method, "params": params });
    let req_bytes = serde_json::to_vec(&req).map_err(|e| e.to_string())?;
    static MASK_SEQ: AtomicU32 = AtomicU32::new(0x1337_429A);
    let mask_val = MASK_SEQ
        .fetch_add(0x9E37_79B9, Ordering::Relaxed)
        ^ (minus_core::now_ms() as u32);
    let frame = encode_ws_masked_text_frame(&req_bytes, mask_val.to_be_bytes());
    stream
        .write_all(&frame)
        .map_err(|e| format!("CDP komut yazma: {e}"))?;

    let deadline = Instant::now() + Duration::from_secs(12);
    let mut msg_buf: Vec<u8> = Vec::new();
    for _ in 0..1000 {
        if Instant::now() > deadline {
            return Err(format!("CDP komutu zaman aşımı: {method}"));
        }
        let (fin, opcode, data) = read_ws_frame(&mut stream)?;
        match opcode {
            0x08 => return Err("CDP WebSocket bağlantısı kapandı.".into()),
            0x09 => {
                // Ping -> Pong (maskeli)
                let mut pong = Vec::with_capacity(data.len() + 6);
                pong.push(0x8A);
                if data.len() < 126 {
                    pong.push(0x80 | data.len() as u8);
                } else {
                    pong.push(0x80 | 126);
                    pong.extend_from_slice(&(data.len() as u16).to_be_bytes());
                }
                let mask = [0x01, 0x02, 0x03, 0x04];
                pong.extend_from_slice(&mask);
                for (i, b) in data.iter().enumerate() {
                    pong.push(b ^ mask[i & 3]);
                }
                let _ = stream.write_all(&pong);
            }
            0x01 => {
                msg_buf.clear();
                msg_buf.extend_from_slice(&data);
                if fin {
                    if let Ok(v) = serde_json::from_slice::<Value>(&msg_buf)
                        && v.get("id").and_then(|x| x.as_i64()) == Some(1) {
                            if let Some(err) = v.get("error") {
                                return Err(err.to_string());
                            }
                            return Ok(v.get("result").cloned().unwrap_or(json!({})));
                        }
                    msg_buf.clear();
                }
            }
            0x00 => {
                if msg_buf.len().saturating_add(data.len()) > 20 * 1024 * 1024 {
                    return Err("CDP parçalı mesaj boyutu 20 MiB sınırını aştı.".into());
                }
                msg_buf.extend_from_slice(&data);
                if fin {
                    if let Ok(v) = serde_json::from_slice::<Value>(&msg_buf)
                        && v.get("id").and_then(|x| x.as_i64()) == Some(1) {
                            if let Some(err) = v.get("error") {
                                return Err(err.to_string());
                            }
                            return Ok(v.get("result").cloned().unwrap_or(json!({})));
                        }
                    msg_buf.clear();
                }
            }
            _ => {}
        }
    }
    Err(format!("CDP komutu zaman aşımı: {method}"))
}

/// Çalışan CDP tarayıcıda aktif `page` sekmesini döner (Jarvis UI :8765 sekmesini ASLA seçmez!).
pub async fn cdp_ensure_page_target(http: &Client, cdp_port: u16) -> Result<Value, String> {
    let tabs = cdp_list_tabs(http, cdp_port).await?;
    if let Some(arr) = tabs.as_array()
        && let Some(page) = arr.iter().find(|t| {
            let is_page = t.get("type").and_then(|v| v.as_str()) == Some("page");
            let has_ws = t
                .get("webSocketDebuggerUrl")
                .and_then(|v| v.as_str())
                .map(|s| !s.is_empty())
                .unwrap_or(false);
            let url = t.get("url").and_then(|v| v.as_str()).unwrap_or("");
            let is_browser_home = url.starts_with("http://127.0.0.1:8765/browser-home")
                || url.starts_with("http://localhost:8765/browser-home");
            let is_jarvis_ui = !is_browser_home
                && (url.starts_with("http://127.0.0.1:8765")
                    || url.starts_with("http://localhost:8765"));
            is_page && has_ws && !is_jarvis_ui
        }) {
            return Ok(page.clone());
        }
    Err("Sağ tarayıcı sekmesi henüz açık değil.".to_string())
}

pub fn cdp_set_viewport(ws_url: &str, width: u32, height: u32, dpr: f64) -> Result<(), String> {
    let _ = cdp_ws_command(
        ws_url,
        "Emulation.setDeviceMetricsOverride",
        json!({
            "width": width.clamp(360, 1920),
            "height": height.clamp(400, 1440),
            "deviceScaleFactor": dpr.clamp(1.0, 2.0),
            "mobile": false
        }),
    )?;
    Ok(())
}

/// Aktif CDP sekmesinden keskin JPEG ekran görüntüsü (base64) yakalar.
pub fn cdp_capture_jpeg(ws_url: &str, quality: u8) -> Result<String, String> {
    let res = cdp_ws_command(
        ws_url,
        "Page.captureScreenshot",
        json!({ "format": "jpeg", "quality": quality.clamp(30, 95) }),
    )?;
    res.get("data")
        .and_then(|v| v.as_str())
        .map(ToString::to_string)
        .ok_or_else(|| "CDP ekran görüntüsü boş döndü.".to_string())
}

/// Kullanıcı müdahalesi eylemlerini doğrudan CDP üzerinden aktif sekmeye uygular.
pub fn cdp_dispatch_action(ws_url: &str, action: &str, payload: &Value) -> Result<Value, String> {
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
        "click" => {
            let x = payload.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0);
            let y = payload.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0);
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
            let x = payload.get("x").and_then(|v| v.as_f64()).unwrap_or(640.0);
            let y = payload.get("y").and_then(|v| v.as_f64()).unwrap_or(400.0);
            let dx = payload.get("deltaX").and_then(|v| v.as_f64()).unwrap_or(0.0);
            let dy = payload.get("deltaY").and_then(|v| v.as_f64()).unwrap_or(180.0);
            cdp_ws_command(
                ws_url,
                "Input.dispatchMouseEvent",
                json!({ "type": "mouseWheel", "x": x, "y": y, "deltaX": dx, "deltaY": dy }),
            )
        }
        "type" => {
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
        "key" => {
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
        other => Err(format!("Bilinmeyen canlı tarayıcı eylemi: {other}")),
    }
}

/// Çalışan CDP tarayıcıdaki açık sekmeleri listeler (`http://127.0.0.1:{port}/json/list`).
pub async fn cdp_list_tabs(http: &Client, cdp_port: u16) -> Result<Value, String> {
    let resp = http
        .get(format!("http://127.0.0.1:{cdp_port}/json/list"))
        .timeout(Duration::from_secs(5))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    resp.json::<Value>().await.map_err(|e| e.to_string())
}

/// CDP tarayıcıda yeni bir URL sekmesi açar (`PUT /json/new?{url}`).
pub async fn cdp_open_tab(http: &Client, cdp_port: u16, url: &str, policy: &WebAccessPolicy) -> Result<Value, String> {
    policy.check_url(url)?;
    let resp = http
        .put(format!("http://127.0.0.1:{cdp_port}/json/new?{url}"))
        .timeout(Duration::from_secs(8))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    resp.json::<Value>().await.map_err(|e| e.to_string())
}

#[cfg(test)]
mod ws_tests {
    use super::*;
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
            let _ = sock.read(&mut req_buf);
            let _ = sock.write_all(
                b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=\r\n\r\n",
            );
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
}


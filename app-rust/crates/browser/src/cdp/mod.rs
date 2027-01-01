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

fn next_ws_mask() -> [u8; 4] {
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher};
    static MASK_SEQ: AtomicU32 = AtomicU32::new(0x1337_429A);
    let seq = MASK_SEQ.fetch_add(0x9E37_79B9, Ordering::Relaxed);
    let mut h = RandomState::new().build_hasher();
    h.write_u32(seq);
    let r = h.finish();
    ((r as u32) ^ ((r >> 32) as u32)).to_be_bytes()
}

fn base64_encode_bytes(bytes: &[u8]) -> String {
    const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(B64[((n >> 18) & 63) as usize] as char);
        out.push(B64[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 { B64[((n >> 6) & 63) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { B64[(n & 63) as usize] as char } else { '=' });
    }
    out
}

fn sha1_digest(input: &[u8]) -> [u8; 20] {
    let mut h0: u32 = 0x6745_2301;
    let mut h1: u32 = 0xEFCD_AB89;
    let mut h2: u32 = 0x98BA_DCFE;
    let mut h3: u32 = 0x1032_5476;
    let mut h4: u32 = 0xC3D2_E1F0;

    let mut msg = input.to_vec();
    let bit_len = (input.len() as u64) * 8;
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    for block in msg.as_chunks::<64>().0 {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([block[i * 4], block[i * 4 + 1], block[i * 4 + 2], block[i * 4 + 3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let (mut a, mut b, mut c, mut d, mut e) = (h0, h1, h2, h3, h4);
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A82_7999),
                20..=39 => (b ^ c ^ d, 0x6ED9_EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDC),
                _ => (b ^ c ^ d, 0xCA62_C1D6),
            };
            let temp = a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(k).wrapping_add(wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }
        h0 = h0.wrapping_add(a);
        h1 = h1.wrapping_add(b);
        h2 = h2.wrapping_add(c);
        h3 = h3.wrapping_add(d);
        h4 = h4.wrapping_add(e);
    }
    let mut out = [0u8; 20];
    for (i, h) in [h0, h1, h2, h3, h4].iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&h.to_be_bytes());
    }
    out
}

fn compute_ws_accept(ws_key: &str) -> String {
    let combined = format!("{}258EAFA5-E914-47DA-95CA-C5AB0DC85B11", ws_key.trim());
    base64_encode_bytes(&sha1_digest(combined.as_bytes()))
}

fn build_ws_key() -> String {
    let mut raw = [0u8; 16];
    for chunk in raw.as_chunks_mut::<4>().0 {
        chunk.copy_from_slice(&next_ws_mask());
    }
    base64_encode_bytes(&raw)
}

fn encode_ws_pong_frame(payload: &[u8], mask: [u8; 4]) -> Vec<u8> {
    // RFC 6455 §5.5: kontrol çerçevesi yükü en fazla 125 bayt olabilir
    let capped = &payload[..payload.len().min(125)];
    let mut pong = Vec::with_capacity(capped.len() + 6);
    pong.push(0x8A);
    pong.push(0x80 | capped.len() as u8);
    pong.extend_from_slice(&mask);
    for (i, b) in capped.iter().enumerate() {
        pong.push(b ^ mask[i & 3]);
    }
    pong
}

/// Saf-Rust RFC 6455 localhost CDP WebSocket istemcisi (ek crate gerektirmez).
pub fn cdp_ws_command(ws_url: &str, method: &str, params: Value) -> Result<Value, String> {
    cdp_ws_command_with_timeout(ws_url, method, params, Duration::from_secs(12))
}

pub fn validate_ws_handshake_response(hdr: &str, expected_accept: &str) -> Result<(), String> {
    let first_line = hdr.lines().next().unwrap_or("");
    if !first_line.contains(" 101 ") {
        return Err(format!("CDP WebSocket 101 yanıtı alınamadı: {first_line}"));
    }
    let accept_ok = hdr.lines().any(|line| {
        if let Some((k, v)) = line.split_once(':') {
            k.trim().eq_ignore_ascii_case("sec-websocket-accept")
                && v.trim() == expected_accept
        } else {
            false
        }
    });
    if !accept_ok {
        return Err("CDP WebSocket Sec-WebSocket-Accept doğrulaması başarısız.".to_string());
    }
    Ok(())
}

fn validate_finite_coord(
    val: Option<&Value>,
    default: f64,
    min: f64,
    max: f64,
    field: &str,
) -> Result<f64, String> {
    let n = match val {
        None | Some(Value::Null) => default,
        Some(v) => v
            .as_f64()
            .ok_or_else(|| format!("Geçersiz koordinat ({field}): sayı beklenir"))?,
    };
    if !n.is_finite() || n < min || n > max {
        return Err(format!("Sınır dışı koordinat ({field}): {n}"));
    }
    Ok(n)
}

fn cdp_ws_command_with_timeout(
    ws_url: &str,
    method: &str,
    params: Value,
    timeout: Duration,
) -> Result<Value, String> {
    let (port, path) = parse_localhost_ws_url(ws_url)?;
    let addr = format!("127.0.0.1:{port}");
    let mut stream = TcpStream::connect_timeout(
        &addr.parse().map_err(|e: std::net::AddrParseError| e.to_string())?,
        Duration::from_secs(4),
    )
    .map_err(|e| format!("CDP bağlantı hatası ({addr}): {e}"))?;
    let io_timeout = timeout.max(Duration::from_millis(50));
    let _ = stream.set_read_timeout(Some(io_timeout));
    let _ = stream.set_write_timeout(Some(io_timeout));

    let ws_key = build_ws_key();
    let handshake = format!(
        "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {ws_key}\r\nSec-WebSocket-Version: 13\r\n\r\n"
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
    let expected_accept = compute_ws_accept(&ws_key);
    validate_ws_handshake_response(&hdr_str, &expected_accept)?;

    let req = json!({ "id": 1, "method": method, "params": params });
    let req_bytes = serde_json::to_vec(&req).map_err(|e| e.to_string())?;
    let frame = encode_ws_masked_text_frame(&req_bytes, next_ws_mask());
    stream
        .write_all(&frame)
        .map_err(|e| format!("CDP komut yazma: {e}"))?;

    let deadline = Instant::now() + timeout;
    let mut msg_buf: Vec<u8> = Vec::new();
    loop {
        let now = Instant::now();
        if now >= deadline {
            return Err(format!("CDP komutu zaman aşımı: {method}"));
        }
        let remaining = deadline.saturating_duration_since(now);
        let _ = stream.set_read_timeout(Some(remaining.max(Duration::from_millis(50))));
        let (fin, opcode, data) = read_ws_frame(&mut stream)?;
        match opcode {
            0x08 => return Err("CDP WebSocket bağlantısı kapandı.".into()),
            0x09 => {
                let pong = encode_ws_pong_frame(&data, next_ws_mask());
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
}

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

/// Çalışan CDP tarayıcıda aktif `page` sekmesini döner (Minus UI :8765 sekmesini ASLA seçmez!).
pub async fn cdp_ensure_page_target(http: &Client, cdp_port: u16) -> Result<Value, String> {
    cdp_ensure_page_target_for_url(http, cdp_port, None).await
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
    const MAX_CDP_LIST_BYTES: usize = 4 * 1024 * 1024;
    let resp = http
        .get(format!("http://127.0.0.1:{cdp_port}/json/list"))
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

fn percent_encode_query_component(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 16);
    for b in raw.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// CDP tarayıcıda yeni bir URL sekmesi açar (`PUT /json/new?{encoded_url}`).
pub async fn cdp_open_tab(http: &Client, cdp_port: u16, url: &str, policy: &WebAccessPolicy) -> Result<Value, String> {
    crate::is_safe_browser_navigation_url(url)?;
    policy.check_url_and_resolve(url).await?;
    let encoded = percent_encode_query_component(url.trim());
    let resp = http
        .put(format!("http://127.0.0.1:{cdp_port}/json/new?{encoded}"))
        .timeout(Duration::from_secs(8))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!("CDP yeni sekme açılamadı: HTTP {}", resp.status()));
    }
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


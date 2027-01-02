//! CDP için WebSocket bağlantısı.

use super::*;

pub(super) fn parse_localhost_ws_url(ws_url: &str) -> Result<(u16, String), String> {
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

pub(super) fn encode_ws_masked_text_frame(payload: &[u8], mask: [u8; 4]) -> Vec<u8> {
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

pub(super) fn read_ws_frame<R: Read>(stream: &mut R) -> Result<(bool, u8, Vec<u8>), String> {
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

pub(super) fn next_ws_mask() -> [u8; 4] {
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher};
    static MASK_SEQ: AtomicU32 = AtomicU32::new(0x1337_429A);
    let seq = MASK_SEQ.fetch_add(0x9E37_79B9, Ordering::Relaxed);
    let mut h = RandomState::new().build_hasher();
    h.write_u32(seq);
    let r = h.finish();
    ((r as u32) ^ ((r >> 32) as u32)).to_be_bytes()
}

pub(super) fn base64_encode_bytes(bytes: &[u8]) -> String {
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

pub(super) fn sha1_digest(input: &[u8]) -> [u8; 20] {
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

pub(super) fn compute_ws_accept(ws_key: &str) -> String {
    let combined = format!("{}258EAFA5-E914-47DA-95CA-C5AB0DC85B11", ws_key.trim());
    base64_encode_bytes(&sha1_digest(combined.as_bytes()))
}

pub(super) fn build_ws_key() -> String {
    let mut raw = [0u8; 16];
    for chunk in raw.as_chunks_mut::<4>().0 {
        chunk.copy_from_slice(&next_ws_mask());
    }
    base64_encode_bytes(&raw)
}

pub(super) fn encode_ws_pong_frame(payload: &[u8], mask: [u8; 4]) -> Vec<u8> {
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

pub(super) fn validate_finite_coord(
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

pub(super) fn cdp_ws_command_with_timeout(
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

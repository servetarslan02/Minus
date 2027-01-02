//! llama.cpp günlüğünden durum okur.

use super::*;

pub(in super::super) fn parse_tail_llama_out_log(logs_dir: &Path) -> Value {
    use std::io::{Read, Seek, SeekFrom};
    let path = logs_dir.join("llama-server.out.log");
    let Ok(mut f) = fs::File::open(&path) else {
        return json!({});
    };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    let read_from = len.saturating_sub(32_768);
    if f.seek(SeekFrom::Start(read_from)).is_err() {
        return json!({});
    }
    let mut buf = Vec::new();
    if f.read_to_end(&mut buf).is_err() {
        return json!({});
    }
    let slice = if read_from > 0 {
        if let Some(nl) = buf.iter().position(|&b| b == b'\n') {
            &buf[nl + 1..]
        } else {
            &buf[..]
        }
    } else {
        &buf[..]
    };
    let txt = String::from_utf8_lossy(slice);
    let mut read_tps: f64 = 0.0;
    let mut write_tps: f64 = 0.0;
    let mut write_tps_3s: f64 = 0.0;
    let mut n_gen: u64 = 0;

    for line in txt.lines().rev() {
        if write_tps == 0.0 && line.contains("tg =") && line.contains("n_gen =") {
            if let Some(p) = line.find("n_gen =") {
                let s = line[p + 7..].trim();
                if let Some(tok) = s.split(',').next() {
                    n_gen = tok.trim().parse::<u64>().unwrap_or(0);
                }
            }
            if let Some(p) = line.find("tg =") {
                let s = line[p + 4..].trim();
                if let Some(tok) = s.split_whitespace().next() {
                    write_tps = tok.parse::<f64>().unwrap_or(0.0);
                }
            }
            if let Some(p) = line.find("tg_3s =") {
                let s = line[p + 7..].trim();
                if let Some(tok) = s.split_whitespace().next() {
                    write_tps_3s = tok.parse::<f64>().unwrap_or(0.0);
                }
            }
        }
        if write_tps == 0.0 && line.contains("eval time =") && !line.contains("prompt eval time =")
            && let Some(p) = line.rfind(',') {
                let s = line[p + 1..].trim();
                if let Some(tok) = s.split_whitespace().next() {
                    write_tps = tok.parse::<f64>().unwrap_or(0.0);
                }
            }
        if read_tps == 0.0 && line.contains("prompt eval time =")
            && let Some(p) = line.rfind(',') {
                let s = line[p + 1..].trim();
                if let Some(tok) = s.split_whitespace().next() {
                    read_tps = tok.parse::<f64>().unwrap_or(0.0);
                }
            }
        if read_tps > 0.0 && write_tps > 0.0 {
            break;
        }
    }

    json!({
        "read_tps": read_tps,
        "write_tps": write_tps,
        "write_tps_3s": write_tps_3s,
        "n_gen": n_gen
    })
}

pub(in super::super) fn find_llama_worker_port(logs_dir: &Path) -> Option<u16> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = fs::File::open(logs_dir.join("llama-server.log")).ok()?;
    let len = f.metadata().ok()?.len();
    let tail_cap: u64 = 65_536;
    if len > tail_cap {
        let _ = f.seek(SeekFrom::End(-(tail_cap as i64)));
    }
    let mut buf = Vec::with_capacity(len.min(tail_cap) as usize);
    f.read_to_end(&mut buf).ok()?;
    let raw = String::from_utf8_lossy(&buf);
    for line in raw.lines().rev() {
        if line.contains("spawning server instance")
            && let Some(pos) = line.rfind(" on port ") {
                let port_str = line[pos + " on port ".len()..]
                    .split_whitespace()
                    .next()
                    .unwrap_or("");
                if let Ok(port) = port_str.parse::<u16>()
                    && port > 0 {
                        return Some(port);
                    }
            }
    }
    None
}

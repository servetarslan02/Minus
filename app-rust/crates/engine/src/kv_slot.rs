//! Disk KV-slot kaydet/geri yükle yardımcıları ve `stream_options` enjeksiyonu.

use reqwest::Client;
use serde_json::{json, Value};
use std::time::Duration;

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

pub fn kv_slot_filename(session_id: &str) -> String {
    let raw = session_id.trim();
    let clean: String = raw
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .take(64)
        .collect();
    let trimmed = clean.trim_matches('_');
    if trimmed.is_empty() {
        "slot_default.bin".to_string()
    } else {
        let hash = fnv1a_64(raw.as_bytes());
        format!("slot_{clean}_{hash:08x}.bin")
    }
}

pub async fn save_llama_kv_slot(
    http: &Client,
    llama_base: &str,
    slot_id: u32,
    session_id: &str,
    api_key: Option<&str>,
) -> Result<Value, String> {
    let fname = kv_slot_filename(session_id);
    let base = llama_base.trim_end_matches('/');
    let mut req = http
        .post(format!("{base}/slots/{slot_id}?action=save"))
        .json(&json!({ "filename": fname }))
        .timeout(Duration::from_secs(15));
    if let Some(key) = api_key.map(str::trim).filter(|k| !k.is_empty()) {
        req = req.bearer_auth(key);
    }
    let resp = req.send().await.map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        let detail: String = body.trim().chars().take(240).collect();
        return Err(if detail.is_empty() {
            format!("KV save HTTP {status}")
        } else {
            format!("KV save HTTP {status}: {detail}")
        });
    }
    resp.json::<Value>().await.map_err(|e| e.to_string())
}

pub async fn restore_llama_kv_slot(
    http: &Client,
    llama_base: &str,
    slot_id: u32,
    session_id: &str,
    api_key: Option<&str>,
) -> Result<Value, String> {
    let fname = kv_slot_filename(session_id);
    let base = llama_base.trim_end_matches('/');
    let mut req = http
        .post(format!("{base}/slots/{slot_id}?action=restore"))
        .json(&json!({ "filename": fname }))
        .timeout(Duration::from_secs(15));
    if let Some(key) = api_key.map(str::trim).filter(|k| !k.is_empty()) {
        req = req.bearer_auth(key);
    }
    let resp = req.send().await.map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        let detail: String = body.trim().chars().take(240).collect();
        return Err(if detail.is_empty() {
            format!("KV restore HTTP {status}")
        } else {
            format!("KV restore HTTP {status}: {detail}")
        });
    }
    resp.json::<Value>().await.map_err(|e| e.to_string())
}

pub fn attach_stream_usage_option(payload: &mut Value) {
    if payload.get("stream").and_then(|v| v.as_bool()) == Some(true)
        && let Some(obj) = payload.as_object_mut() {
            obj.entry("stream_options")
                .or_insert_with(|| json!({ "include_usage": true }));
        }
}

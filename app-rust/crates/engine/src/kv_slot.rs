//! Disk KV-slot kaydet/geri yükle yardımcıları ve `stream_options` enjeksiyonu.

use reqwest::Client;
use serde_json::{json, Value};
use std::time::Duration;

pub fn kv_slot_filename(session_id: &str) -> String {
    let clean: String = session_id
        .trim()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .take(64)
        .collect();
    let trimmed = clean.trim_matches('_');
    if trimmed.is_empty() {
        "slot_default.bin".to_string()
    } else {
        format!("slot_{clean}.bin")
    }
}

pub async fn save_llama_kv_slot(
    http: &Client,
    llama_base: &str,
    slot_id: u32,
    session_id: &str,
) -> Result<Value, String> {
    let fname = kv_slot_filename(session_id);
    let base = llama_base.trim_end_matches('/');
    let resp = http
        .post(format!("{base}/slots/{slot_id}?action=save"))
        .json(&json!({ "filename": fname }))
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!("KV save HTTP {}", resp.status()));
    }
    resp.json::<Value>().await.map_err(|e| e.to_string())
}

pub async fn restore_llama_kv_slot(
    http: &Client,
    llama_base: &str,
    slot_id: u32,
    session_id: &str,
) -> Result<Value, String> {
    let fname = kv_slot_filename(session_id);
    let base = llama_base.trim_end_matches('/');
    let resp = http
        .post(format!("{base}/slots/{slot_id}?action=restore"))
        .json(&json!({ "filename": fname }))
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!("KV restore HTTP {}", resp.status()));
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

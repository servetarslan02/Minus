//! Canlı API trafik müfettişi (`ApiMonitor`) ve Replay deposu.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::VecDeque,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
};

static TRACE_SEQ: AtomicU64 = AtomicU64::new(1);

fn redact_secrets_in_str(s: &str) -> String {
    let mut out = s.to_string();
    for prefix in [
        "sk-ant-", "sk-proj-", "sk-", "ghp_", "gho_", "AIza", "xoxb-", "xoxp-", "AKIA", "gsk_",
        "hf_", "glpat-",
    ] {
        let mut search = 0usize;
        while let Some(rel) = out[search..].find(prefix) {
            let start = search + rel;
            let end = out[start + prefix.len()..]
                .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')))
                .map(|r| start + prefix.len() + r)
                .unwrap_or(out.len());
            if end - start >= prefix.len() + 12 {
                out.replace_range(start..end, "[REDACTED_KEY]");
                search = start + "[REDACTED_KEY]".len();
            } else {
                search = end;
            }
        }
    }
    // Çıplak JWT (`eyJ...<dot>...`) tokenlarını maskele
    let mut jwt_search = 0usize;
    while let Some(rel) = out[jwt_search..].find("eyJ") {
        let start = jwt_search + rel;
        let end = out[start..]
            .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')))
            .map(|r| start + r)
            .unwrap_or(out.len());
        let candidate = &out[start..end];
        if candidate.len() >= 20 && candidate.contains('.') {
            out.replace_range(start..end, "[REDACTED_JWT]");
            jwt_search = start + "[REDACTED_JWT]".len();
        } else {
            jwt_search = end.max(start + 3).min(out.len());
        }
    }
    // `Bearer <token>` kalıbını büyük/küçük harf duyarsız maskele
    let mut b_search = 0usize;
    loop {
        let lower = out.to_ascii_lowercase();
        let Some(rel) = lower[b_search..].find("bearer ") else {
            break;
        };
        let tok_start = b_search + rel + "bearer ".len();
        let tok_end = out[tok_start..]
            .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '+' | '/' | '=')))
            .map(|r| tok_start + r)
            .unwrap_or(out.len());
        if tok_end - tok_start >= 12 {
            out.replace_range(tok_start..tok_end, "[REDACTED_TOKEN]");
            b_search = tok_start + "[REDACTED_TOKEN]".len();
        } else {
            b_search = tok_end.max(tok_start + 1).min(out.len());
        }
    }
    out
}

fn redact_json_secrets(val: &mut Value) {
    match val {
        Value::String(s) => {
            let low = s.to_ascii_lowercase();
            if s.contains("sk-")
                || s.contains("ghp_")
                || s.contains("gho_")
                || s.contains("AIza")
                || s.contains("xoxb-")
                || s.contains("xoxp-")
                || s.contains("AKIA")
                || s.contains("gsk_")
                || s.contains("hf_")
                || s.contains("glpat-")
                || s.contains("eyJ")
                || low.contains("bearer ")
            {
                *s = redact_secrets_in_str(s);
            }
        }
        Value::Array(arr) => {
            for item in arr {
                redact_json_secrets(item);
            }
        }
        Value::Object(map) => {
            for (k, v) in map.iter_mut() {
                let kl = k.to_ascii_lowercase();
                let is_secret_key = kl.contains("api_key")
                    || kl.contains("api-key")
                    || kl.contains("authorization")
                    || kl.contains("secret")
                    || kl.contains("password")
                    || kl.contains("passwd")
                    || kl.contains("private_key")
                    || kl == "token"
                    || kl.ends_with("_token");
                if is_secret_key && v.is_string() {
                    *v = Value::String("[REDACTED]".to_string());
                } else {
                    redact_json_secrets(v);
                }
            }
        }
        _ => {}
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ApiTraceEntry {
    pub id: String,
    pub ts_ms: i64,
    pub protocol: String,
    pub endpoint: String,
    pub client: String,
    pub model: String,
    pub status: u16,
    pub prompt_tokens: u64,
    pub cached_tokens: u64,
    pub completion_tokens: u64,
    pub cache_hit_pct: f64,
    pub ttft_ms: f64,
    pub duration_ms: u64,
    pub healed_tools: u32,
    pub error: Option<String>,
    pub replay_payload: Option<Value>,
}

pub struct ApiMonitor {
    entries: Mutex<VecDeque<ApiTraceEntry>>,
    max_entries: usize,
}

impl ApiMonitor {
    pub fn new(max_entries: usize) -> Arc<Self> {
        Arc::new(Self {
            entries: Mutex::new(VecDeque::with_capacity(max_entries)),
            max_entries: max_entries.max(16),
        })
    }

    pub fn next_id(prefix: &str) -> String {
        let seq = TRACE_SEQ.fetch_add(1, Ordering::Relaxed);
        format!("{prefix}_{}_{seq}", minus_core::now_ms())
    }

    pub fn record(&self, mut entry: ApiTraceEntry) {
        // RAM sızıntısını ve sır sızıntısını önlemek için error + replay_payload maskele ve 64 KB ile sınırla
        const MAX_REPLAY_BYTES: usize = 64 * 1024;
        if let Some(ref mut err) = entry.error {
            *err = redact_secrets_in_str(err);
        }
        if let Some(ref mut payload) = entry.replay_payload {
            redact_json_secrets(payload);
            let serialized = payload.to_string();
            if serialized.len() > MAX_REPLAY_BYTES {
                let mut end = MAX_REPLAY_BYTES;
                while end > 0 && !serialized.is_char_boundary(end) {
                    end -= 1;
                }
                entry.replay_payload = Some(serde_json::json!({
                    "_truncated": true,
                    "original_bytes": serialized.len(),
                    "preview": &serialized[..end]
                }));
            }
        }
        let mut q = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        if q.len() >= self.max_entries {
            q.pop_front();
        }
        q.push_back(entry);
    }

    /// Özet listeyi döner; büyük `replay_payload` alanları `/api/monitor/replay/{id}` için saklanır.
    pub fn list(&self, limit: usize) -> Vec<ApiTraceEntry> {
        let q = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        q.iter()
            .rev()
            .take(limit)
            .map(|e| {
                let mut summary = e.clone();
                summary.replay_payload = None;
                summary
            })
            .collect()
    }

    pub fn get_replay(&self, id: &str) -> Option<Value> {
        let q = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        q.iter()
            .rev()
            .find(|e| e.id == id)
            .and_then(|e| e.replay_payload.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn api_monitor_truncates_oversized_replay_payloads() {
        let mon = ApiMonitor::new(16);
        let huge = serde_json::json!({ "blob": "A".repeat(120_000) });
        mon.record(ApiTraceEntry {
            id: "big_1".into(),
            ts_ms: 1,
            protocol: "openai".into(),
            endpoint: "/v1/chat/completions".into(),
            client: "test".into(),
            model: "m".into(),
            status: 200,
            prompt_tokens: 1,
            cached_tokens: 0,
            completion_tokens: 1,
            cache_hit_pct: 0.0,
            ttft_ms: 1.0,
            duration_ms: 1,
            healed_tools: 0,
            error: None,
            replay_payload: Some(huge),
        });
        let stored = mon.get_replay("big_1").expect("replay stored");
        assert_eq!(stored["_truncated"], serde_json::json!(true));
        assert!(stored.to_string().len() < 70_000);
    }

    #[test]
    fn api_monitor_redacts_secrets_and_generates_unique_ids() {
        let mon = ApiMonitor::new(16);
        let id1 = ApiMonitor::next_id("req");
        let id2 = ApiMonitor::next_id("req");
        assert_ne!(id1, id2);
        mon.record(ApiTraceEntry {
            id: id1.clone(),
            ts_ms: 1,
            protocol: "openai".into(),
            endpoint: "/v1/chat/completions".into(),
            client: "test".into(),
            model: "m".into(),
            status: 200,
            prompt_tokens: 1,
            cached_tokens: 0,
            completion_tokens: 1,
            cache_hit_pct: 0.0,
            ttft_ms: 1.0,
            duration_ms: 1,
            healed_tools: 0,
            error: None,
            replay_payload: Some(serde_json::json!({
                "api_key": "secret123",
                "password": "my-password",
                "max_tokens": 4096,
                "messages": [{ "role": "user", "content": format!("my key is {} and Bearer {}", concat!("sk-", "proj-abcdefghijklmnop123456"), concat!("eyJhbGciOi", "JIUzI1NiJ9.abc")) }]
            })),
        });
        let stored = mon.get_replay(&id1).unwrap();
        assert_eq!(stored["api_key"], serde_json::json!("[REDACTED]"));
        assert_eq!(stored["password"], serde_json::json!("[REDACTED]"));
        assert_eq!(stored["max_tokens"], serde_json::json!(4096));
        assert!(!stored.to_string().contains(concat!("sk-", "proj-abcdefgh")));
        assert!(!stored.to_string().contains(concat!("eyJhbGciOi", "JIUzI1NiJ9")));

        // list() özet döner (replay_payload None), get_replay() ise saklı payload'ı döner
        let listed = mon.list(10);
        assert_eq!(listed.len(), 1);
        assert!(listed[0].replay_payload.is_none());

        // error alanı içindeki AWS/Groq/JWT sırları da redakte edilmeli
        let id3 = ApiMonitor::next_id("err");
        mon.record(ApiTraceEntry {
            id: id3.clone(),
            ts_ms: 2,
            protocol: "openai".into(),
            endpoint: "/v1/chat/completions".into(),
            client: "test".into(),
            model: "m".into(),
            status: 401,
            prompt_tokens: 0,
            cached_tokens: 0,
            completion_tokens: 0,
            cache_hit_pct: 0.0,
            ttft_ms: 0.0,
            duration_ms: 1,
            healed_tools: 0,
            error: Some(format!(
                "Invalid key {} and {} and {}",
                concat!("AKIA", "IOSFODNN7EXAMPLE12"),
                concat!("gsk_", "1234567890abcdef1234"),
                concat!("eyJhbGciOiJIUzI1NiJ9", ".payload.sig")
            )),
            replay_payload: Some(serde_json::json!({ "x-api-key": "topsecret" })),
        });
        let latest = mon.list(1);
        let err_txt = latest[0].error.as_deref().unwrap();
        assert!(!err_txt.contains("IOSFODNN7"));
        assert!(!err_txt.contains("1234567890abcdef"));
        assert!(!err_txt.contains("eyJhbGciOiJIUzI1NiJ9"));
        assert_eq!(mon.get_replay(&id3).unwrap()["x-api-key"], serde_json::json!("[REDACTED]"));
    }
}

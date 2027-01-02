//! Canlı API trafik müfettişi (`ApiMonitor`) ve Replay deposu.

use minus_core::Locked as _;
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

fn find_ascii_ci(haystack: &str, needle: &str, from: usize) -> Option<usize> {
    let hb = haystack.as_bytes();
    let nb = needle.as_bytes();
    if nb.is_empty() || from + nb.len() > hb.len() {
        return None;
    }
    for i in from..=(hb.len() - nb.len()) {
        if hb[i..i + nb.len()].eq_ignore_ascii_case(nb) {
            return Some(i);
        }
    }
    None
}

fn redact_secrets_in_str(s: &str) -> String {
    let mut out = s.to_string();

    redact_pem_blocks(&mut out);

    redact_url_credentials(&mut out);

    redact_prefixed_keys(&mut out);

    redact_jwts(&mut out);

    redact_auth_schemes(&mut out);
    out
}

/// PEM özel anahtar blokları (kapalı ya da kesik).
fn redact_pem_blocks(out: &mut String) {
    // PEM özel anahtar blokları (kapalı veya kesik/unclosed)
    let mut pem_search = 0usize;
    while let Some(rel) = out[pem_search..].find("-----BEGIN ") {
        let start = pem_search + rel;
        let header_end = out[start..].find("-----").map(|r| start + r + 5);
        if let Some(after_hdr) = header_end.and_then(|_| out[start + 11..].find("-----").map(|r| start + 11 + r + 5)) {
            let block_end = if let Some(end_rel) = out[after_hdr..].find("-----END ") {
                let end_start = after_hdr + end_rel;
                out[end_start + 9..]
                    .find("-----")
                    .map(|r| end_start + 9 + r + 5)
                    .unwrap_or(out.len())
            } else {
                out.len()
            };
            out.replace_range(start..block_end, "[REDACTED_PEM]");
            pem_search = start + "[REDACTED_PEM]".len();
        } else {
            break;
        }
    }
}

/// Adresteki `user:pass@` bölümü.
fn redact_url_credentials(out: &mut String) {
    // URL user:pass@host kimlik bilgileri
    let mut url_search = 0usize;
    while let Some(rel) = out[url_search..].find("://") {
        let auth_start = url_search + rel + 3;
        let authority_end = out[auth_start..]
            .find(['/', '?', '#', ' ', '\t', '\r', '\n', '"', '\''])
            .map(|r| auth_start + r)
            .unwrap_or(out.len());
        if let Some(at_rel) = out[auth_start..authority_end].rfind('@') {
            let at_pos = auth_start + at_rel;
            if out[auth_start..at_pos].contains(':') {
                out.replace_range(auth_start..at_pos, "[REDACTED_CREDS]");
                url_search = auth_start + "[REDACTED_CREDS]".len() + 1;
                continue;
            }
        }
        url_search = auth_start;
    }
}

/// Bilinen ön ekli API anahtarları.
fn redact_prefixed_keys(out: &mut String) {
    for prefix in [
        "sk-ant-",
        "sk-proj-",
        "sk_live_",
        "sk-",
        "github_pat_",
        "ghp_",
        "gho_",
        "AIza",
        "xoxb-",
        "xoxp-",
        "xai-",
        "pplx-",
        "ya29.",
        "mns_",
        "jvs_",
        "npm_",
        "AKIA",
        "ASIA",
        "gsk_",
        "hf_",
        "glpat-",
    ] {
        let mut search = 0usize;
        while let Some(rel) = out[search..].find(prefix) {
            let start = search + rel;
            let end = out[start + prefix.len()..]
                .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')))
                .map(|r| start + prefix.len() + r)
                .unwrap_or(out.len());
            let is_aws = matches!(prefix, "AKIA" | "ASIA");
            let valid = if is_aws {
                // AWS Access Key ID: en az 20 büyük harf + rakam (ör. ASIA.../AKIA...), "Asia"/"Asian" değil
                let tok = &out[start..end];
                tok.len() >= 20 && tok.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
            } else {
                end - start >= prefix.len() + 12
            };
            if valid {
                out.replace_range(start..end, "[REDACTED_KEY]");
                search = start + "[REDACTED_KEY]".len();
            } else {
                search = end.max(start + prefix.len()).min(out.len());
            }
        }
    }
}

/// Çıplak JWT (`eyJ...`) belirteçleri.
fn redact_jwts(out: &mut String) {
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
}

/// `Bearer|Basic|Token <belirteç>` kalıpları, büyük-küçük harfe bakmadan.
fn redact_auth_schemes(out: &mut String) {
    // `Bearer <token>`, `Basic <token>`, `Token <token>` kalıplarını tek geçişli ASCII case-insensitive maskele
    for scheme in ["bearer ", "basic ", "token "] {
        let mut b_search = 0usize;
        while let Some(pos) = find_ascii_ci(out, scheme, b_search) {
            let tok_start = pos + scheme.len();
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
    }
}

const MAX_JSON_REDACT_DEPTH: usize = 64;

fn redact_json_secrets(val: &mut Value) {
    redact_json_secrets_depth(val, 0);
}

fn redact_json_secrets_depth(val: &mut Value, depth: usize) {
    if depth > MAX_JSON_REDACT_DEPTH {
        if matches!(val, Value::Array(_) | Value::Object(_) | Value::String(_)) {
            *val = Value::String("[REDACTED_DEPTH_LIMIT]".to_string());
        }
        return;
    }
    match val {
        Value::String(s) => {
            *s = redact_secrets_in_str(s);
        }
        Value::Array(arr) => {
            for item in arr {
                redact_json_secrets_depth(item, depth + 1);
            }
        }
        Value::Object(map) => {
            for (k, v) in map.iter_mut() {
                let kl = k.to_ascii_lowercase();
                let is_secret_key = kl.contains("api_key")
                    || kl.contains("api-key")
                    || kl.contains("authorization")
                    || kl.contains("proxy-authorization")
                    || kl.contains("x-auth-token")
                    || kl.contains("secret")
                    || kl.contains("password")
                    || kl.contains("passwd")
                    || kl.contains("private_key")
                    || kl.contains("access_key")
                    || kl == "cookie"
                    || kl == "set-cookie"
                    || kl.contains("session")
                    || kl == "token"
                    || kl.ends_with("_token");
                if is_secret_key && !v.is_null() {
                    *v = Value::String("[REDACTED]".to_string());
                } else {
                    redact_json_secrets_depth(v, depth + 1);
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
        let clamped = max_entries.clamp(16, 4096);
        Arc::new(Self {
            entries: Mutex::new(VecDeque::with_capacity(clamped)),
            max_entries: clamped,
        })
    }

    pub fn next_id(prefix: &str) -> String {
        let seq = TRACE_SEQ.fetch_add(1, Ordering::Relaxed);
        format!("{prefix}_{}_{seq}", minus_core::now_ms())
    }

    pub fn record(&self, mut entry: ApiTraceEntry) {
        // RAM sızıntısını ve sır sızıntısını önlemek için error + replay_payload maskele ve sınırla
        const MAX_REPLAY_BYTES: usize = 64 * 1024;
        const MAX_ERROR_BYTES: usize = 8 * 1024;
        if let Some(ref mut err) = entry.error {
            let mut redacted = redact_secrets_in_str(err);
            if redacted.len() > MAX_ERROR_BYTES {
                let mut end = MAX_ERROR_BYTES;
                while end > 0 && !redacted.is_char_boundary(end) {
                    end -= 1;
                }
                redacted.truncate(end);
                redacted.push_str("...[truncated]");
            }
            *err = redacted;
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
        let mut q = self.entries.locked();
        if q.len() >= self.max_entries {
            q.pop_front();
        }
        q.push_back(entry);
    }

    /// Özet listeyi döner; büyük `replay_payload` alanları `/api/monitor/replay/{id}` için saklanır.
    pub fn list(&self, limit: usize) -> Vec<ApiTraceEntry> {
        let q = self.entries.locked();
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
        let q = self.entries.locked();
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

    #[test]
    fn api_monitor_clamps_capacity_bounds_error_and_redacts_extended_secrets() {
        // Destructive: usize::MAX kapasite OOM panic üretmemeli
        let mon = ApiMonitor::new(usize::MAX);
        assert_eq!(mon.max_entries, 4096);
        let mon_small = ApiMonitor::new(1);
        assert_eq!(mon_small.max_entries, 16);

        let err_msg = format!(
            "jvs={} gh={} xai={} pplx={} ya29={} aws={} npm={} stripe={} basic=Basic {} tok=Token {} url=https://alice:s3cr3t@db.internal/x pem=-----BEGIN PRIVATE KEY-----\nABC\n-----END PRIVATE KEY----- safe=AsianRegion {}",
            concat!("jvs_", "1234567890abcdef"),
            concat!("github_pat_", "1234567890abcdef"),
            concat!("xai-", "1234567890abcdef"),
            concat!("pplx-", "1234567890abcdef"),
            concat!("ya29.", "1234567890abcdef"),
            concat!("ASIA", "IOSFODNN7EXAMPLE"),
            concat!("npm_", "1234567890abcdef"),
            concat!("sk_live_", "1234567890abcdef"),
            "QWxhZGRpbjpvcGVuIHNlc2FtZQ==",
            "tok_1234567890abcdef",
            "Z".repeat(20_000)
        );
        // Derin iç içe JSON (> 64 katman) stack overflow üretmemeli
        let mut deep = serde_json::json!("leaf");
        for _ in 0..90 {
            deep = serde_json::json!({ "n": deep });
        }
        mon.record(ApiTraceEntry {
            id: "ext_1".into(),
            ts_ms: 3,
            protocol: "openai".into(),
            endpoint: "/v1/chat/completions".into(),
            client: "test".into(),
            model: "m".into(),
            status: 500,
            prompt_tokens: 0,
            cached_tokens: 0,
            completion_tokens: 0,
            cache_hit_pct: 0.0,
            ttft_ms: 0.0,
            duration_ms: 1,
            healed_tools: 0,
            error: Some(err_msg),
            replay_payload: Some(serde_json::json!({
                "x-auth-token": "secret-auth",
                "cookie": "sid=xyz",
                "session": "sess-123",
                "proxy-authorization": "Basic abc",
                "deep": deep
            })),
        });
        let listed = mon.list(1);
        let e = listed[0].error.as_deref().unwrap();
        assert!(e.len() <= 8 * 1024 + 32, "error must be bounded: {}", e.len());
        assert!(!e.contains("1234567890abcdef"));
        assert!(!e.contains("IOSFODNN7EXAMPLE"));
        assert!(!e.contains("s3cr3t"));
        assert!(!e.contains("BEGIN PRIVATE KEY"));
        assert!(e.contains("AsianRegion"), "AsianRegion false positive olmamalı");

        let rp = mon.get_replay("ext_1").unwrap();
        assert_eq!(rp["x-auth-token"], serde_json::json!("[REDACTED]"));
        assert_eq!(rp["cookie"], serde_json::json!("[REDACTED]"));
        assert_eq!(rp["session"], serde_json::json!("[REDACTED]"));
        assert_eq!(rp["proxy-authorization"], serde_json::json!("[REDACTED]"));
    }
}

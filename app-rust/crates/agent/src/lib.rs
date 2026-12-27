pub mod runtime;
pub use runtime::{
    pipe_job_response, start_agent_api, start_llama_server, stop_agent_api, stop_llama_server,
};
pub mod io_guard;
pub use io_guard::{
    ensure_io_guard_for_state, ensure_io_guard_started, get_io_guard_status,
    update_io_guard_config, IoGuardConfig, IoGuardTelemetry,
};
pub mod strata_mgr;
pub use strata_mgr::{
    adopt_strata_model_profile, apply_strata_update, check_strata_updates, delete_strata_profile,
    delete_strata_profile_in_dirs, find_strata_config_for_model, find_strata_runtime,
    get_active_strata_api_key, is_strata_managed_by_minus, list_strata_native_configs,
    normalize_strata_update_report, parse_strata_native_config_summary, read_strata_log_tail,
    rollback_strata_engine, scan_strata_model_path, start_strata_server, stop_strata_server,
    update_strata_native_config,
};
pub mod cloud;
pub mod context;
pub mod healing;

pub use context::{
    clear_old_tool_results, dynamic_offload_limits, estimate_messages_tokens, hard_clamp_context,
    is_context_overflow_error, is_read_only_tool, load_instruction_files,
    micro_compact_tool_results, offload_large_tool_output, GenerationRunStore, PrefixStablePrompt,
    QueuedPrompt,
};
pub use healing::{
    extract_healed_tool_calls, find_code_spans, heal_tool_arguments, repair_relaxed_json,
    HealedToolCall, RepetitionGuard, ThinkingStreamSplitter,
};

use axum::http::header;
use bytes::Bytes;
use minus_core::{AppPaths, ProcessSupervisor};
use reqwest::Client;
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    process::Child,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::sync::Notify;

pub struct StreamJobInner {
    pub events: Vec<Bytes>,
    pub done: bool,
    pub cancelled: bool,
    pub start_ts: i64,
    pub user_text: String,
}

pub struct StreamJob {
    pub inner: Mutex<StreamJobInner>,
    pub notify: Notify,
}

#[derive(Clone, Debug)]
pub struct LiveMetrics {
    pub active: u64,
    pub phase: String,
    pub prompt_tokens: u64,
    pub prompt_ms: f64,
    pub output_tokens: u64,
    pub decode_ms: f64,
    pub prompt_tps: f64,
    pub decode_tps: f64,
}

impl Default for LiveMetrics {
    fn default() -> Self {
        Self {
            active: 0,
            phase: "idle".to_string(),
            prompt_tokens: 0,
            prompt_ms: 0.0,
            output_tokens: 0,
            decode_ms: 0.0,
            prompt_tps: 0.0,
            decode_tps: 0.0,
        }
    }
}

pub struct AppState {
    pub paths: AppPaths,
    pub http: Client,
    pub metrics_lock: Mutex<()>,
    pub supervisor: Arc<ProcessSupervisor>,
    pub agent_proc: Mutex<Option<Child>>,
    pub llama_proc: Mutex<Option<Child>>,
    pub active_streams: Mutex<HashMap<String, Arc<StreamJob>>>,
    pub live_metrics: Mutex<LiveMetrics>,
}

/// BPE-duyarlı token tahmini (ASCII ~4 krk/tok, kod/noktalama ~2.4 krk/tok, Türkçe/UTF-8 ~1.9 krk/tok).
pub fn estimate_tokens(text: &str) -> usize {
    if text.is_empty() {
        return 0;
    }
    let mut units: usize = 0;
    for ch in text.chars() {
        if !ch.is_ascii() {
            units += 52;
        } else if ch.is_ascii_alphanumeric() || ch == ' ' {
            units += 25;
        } else {
            units += 42;
        }
    }
    (units + 99) / 100
}

pub fn needs_compaction(used_tokens: u64, ctx_size: u64) -> bool {
    ctx_size > 0 && used_tokens.saturating_mul(100) >= ctx_size.saturating_mul(95)
}

/// Tüm `<think>...</think>` (ve kapanmamış `<think>...` / açılışsız `...</think>`) bloklarını nihai yanıttan ayırır.
pub fn split_thinking(text: &str) -> (String, String) {
    let mut thoughts: Vec<String> = Vec::new();
    let mut answer = String::new();
    let mut rest = text;
    let mut saw_think = false;

    // Prompt şablonu `<think>` ile başladığında model yanıtı doğrudan `düşünce</think>cevap` gelebilir.
    if let Some(stray_close) = rest.find("</think>") {
        let first_open = rest.find("<think>");
        if first_open.map(|o| stray_close < o).unwrap_or(true) {
            saw_think = true;
            let t = rest[..stray_close].trim();
            if !t.is_empty() {
                thoughts.push(t.to_string());
            }
            rest = &rest[stray_close + "</think>".len()..];
        }
    }

    while let Some(start) = rest.find("<think>") {
        saw_think = true;
        answer.push_str(&rest[..start]);
        let after_open = &rest[start + 7..];
        if let Some(end_rel) = after_open.find("</think>") {
            let t = after_open[..end_rel].trim();
            if !t.is_empty() {
                thoughts.push(t.to_string());
            }
            rest = &after_open[end_rel + 8..];
        } else {
            let t = after_open.trim();
            if !t.is_empty() {
                thoughts.push(t.to_string());
            }
            rest = "";
            break;
        }
    }
    answer.push_str(rest);
    let final_answer = if saw_think {
        answer.trim().to_string()
    } else {
        text.to_string()
    };
    (thoughts.join("\n\n"), final_answer)
}

/// Yerel modelin ürettiği hafif bozuk JSON (markdown çiti, sonda virgül) parçalarını onarır (Aşama 6.2).
pub fn repair_json_snippet(raw: &str) -> Option<Value> {
    repair_relaxed_json(raw)
}

/// `<tool_call>...</tool_call>` bloklarını ayrıştırıp JSON çağrı listesi olarak döner (Aşama 6.2).
pub fn parse_tool_calls(text: &str) -> Vec<Value> {
    let mut calls = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("<tool_call>") {
        let after_start = &rest[start + "<tool_call>".len()..];
        let Some(end_rel) = after_start.find("</tool_call>") else {
            break;
        };
        let snippet = after_start[..end_rel].trim();
        if let Some(val) = repair_json_snippet(snippet) {
            calls.push(val);
        }
        rest = &after_start[end_rel + "</tool_call>".len()..];
    }
    calls
}

fn extract_message_text(m: &Value) -> String {
    match m.get("content") {
        Some(Value::String(s)) => s.trim().to_string(),
        Some(Value::Array(arr)) => arr
            .iter()
            .filter_map(|p| p.get("text").and_then(|v| v.as_str()).map(str::trim))
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" "),
        _ => String::new(),
    }
}

/// Bağlam eşiği dolduğunda bulut çağrısına ihtiyaç duymadan özet üretir (Aşama 6.3).
pub fn build_compaction_summary(messages: &[Value], max_chars: usize) -> String {
    let mut lines: Vec<String> = vec!["[OTOMATIK OZET]".to_string()];
    for m in messages {
        let role = m.get("role").and_then(|v| v.as_str()).unwrap_or("msg");
        let content = extract_message_text(m);
        if content.is_empty() {
            continue;
        }
        let one_line: String = content.split_whitespace().collect::<Vec<_>>().join(" ");
        let short: String = one_line.chars().take(120).collect();
        lines.push(format!("- {role}: {short}"));
    }
    let joined = lines.join("\n");
    let mut chars = joined.chars();
    let out: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{} …", out.trim_end())
    } else {
        out
    }
}

/// `hooks/bulut_ozet.py`: sistem ve kullanıcı özet istemleri (Türkçe).
pub const COMPACTION_SYSTEM_PROMPT: &str = "You are an AI assistant that helps summarize conversations for future reference.\n\n\
Your task is to generate a summary of the conversation that captures the key points, decisions made, and important context.\n\
Ozeti yalnizca Turkce yaz (kod, dosya yolu ve komutlar aynen kalir).";

pub const COMPACTION_USER_PROMPT: &str = "Provide a summary for continuing our conversation above.\n\
Özetin en üstünde ANA HEDEFİ ve güncel görevi bir-iki satırla yeniden söyle. \
Sonra 'Sonraki adımlar' ve 'Açık sorular' başlıklarını ayrı ayrı ekle. \
Dosya yollarını, komutları, alınan kararları, kullanıcının isteklerini ve yarım kalan işleri aynen koru.";

/// Baş + SON korumalı kırpma (`bulut_ozet.py` -> `kirp`).
pub fn trim_head_tail(s: &str, max_chars: usize) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= max_chars || max_chars < 16 {
        return s.to_string();
    }
    let head = max_chars * 2 / 3;
    let tail = max_chars - head;
    let h: String = chars[..head].iter().collect();
    let t: String = chars[chars.len() - tail..].iter().collect();
    format!("{h}\n...[kırpıldı]...\n{t}")
}

static STRATA_KEY_CACHE: std::sync::OnceLock<Mutex<Option<(std::time::Instant, Option<String>)>>> =
    std::sync::OnceLock::new();

pub fn invalidate_strata_api_key_cache() {
    if let Some(lock) = STRATA_KEY_CACHE.get() {
        if let Ok(mut g) = lock.lock() {
            *g = None;
        }
    }
}

fn load_strata_api_key() -> Option<String> {
    if let Ok(key) = std::env::var("STRATA_API_KEY").or_else(|_| std::env::var("OPENAI_API_KEY")) {
        let k = key.trim();
        if !k.is_empty() {
            return Some(k.to_string());
        }
    }
    strata_mgr::get_active_strata_api_key()
}

pub fn get_strata_api_key() -> Option<String> {
    let lock = STRATA_KEY_CACHE.get_or_init(|| Mutex::new(None));
    let mut g = lock.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((ts, ref cached)) = *g {
        if ts.elapsed() < Duration::from_secs(5) {
            return cached.clone();
        }
    }
    let fresh = load_strata_api_key();
    *g = Some((std::time::Instant::now(), fresh.clone()));
    fresh
}

fn is_strata_url(base_url: &str) -> bool {
    base_url.contains(":18500")
        || base_url.contains(":47831")
        || base_url.to_ascii_lowercase().contains("strata")
}

/// LLM'e (`/v1/chat/completions`, stream: false) bağlanarak Türkçe özet üretir;
/// ulaşılamaz veya hata dönerse yerel `build_compaction_summary` yedek olarak çalışır (`bulut_ozet.py`).
pub async fn generate_summary_via_llm(
    http: &Client,
    llama_base: &str,
    model: Option<&str>,
    messages: &[Value],
    max_chars: usize,
) -> (String, &'static str) {
    let mut transcript = String::new();
    for m in messages {
        let role = m.get("role").and_then(|v| v.as_str()).unwrap_or("msg");
        let content = extract_message_text(m);
        if content.is_empty() {
            continue;
        }
        transcript.push_str(&format!("[{role}]: {}\n", trim_head_tail(&content, 1500)));
    }
    let mut payload = json!({
        "stream": false,
        "temperature": 0.2,
        "max_tokens": 512,
        "messages": [
            { "role": "system", "content": COMPACTION_SYSTEM_PROMPT },
            { "role": "user", "content": format!("{}\n\n{COMPACTION_USER_PROMPT}", trim_head_tail(&transcript, 6000)) }
        ]
    });
    if let Some(m) = model.map(str::trim).filter(|s| !s.is_empty()) {
        payload["model"] = json!(m);
    }
    let base = llama_base.trim_end_matches('/');
    let mut req = http
        .post(format!("{base}/v1/chat/completions"))
        .json(&payload)
        .timeout(Duration::from_secs(45));
    if is_strata_url(base) {
        if let Some(key) = get_strata_api_key() {
            req = req.bearer_auth(key);
        }
    }
    if let Ok(resp) = req.send().await {
        if resp.status().is_success() {
            if let Ok(val) = resp.json::<Value>().await {
                if let Some(text) = val
                    .pointer("/choices/0/message/content")
                    .and_then(|v| v.as_str())
                    .map(|s| s.trim())
                    .filter(|s| !s.is_empty())
                {
                    let out: String = text.chars().take(max_chars).collect();
                    return (out, "llm");
                }
            }
        }
    }
    (build_compaction_summary(messages, max_chars), "local_fallback")
}

/// Doğrudan `llama-server` / Strata `/v1/chat/completions` SSE isteği başlatır (Aşama 6.1).
pub async fn send_llama_chat_stream(
    http: &Client,
    llama_base: &str,
    payload: &Value,
) -> Result<reqwest::Response, String> {
    let base = llama_base.trim_end_matches('/');
    let mut req = http
        .post(format!("{base}/v1/chat/completions"))
        .header(header::ACCEPT, "text/event-stream")
        .json(payload)
        .timeout(Duration::from_secs(1800));
    if is_strata_url(base) {
        if let Some(key) = get_strata_api_key() {
            req = req.bearer_auth(key);
        }
    }
    req.send().await.map_err(|e| e.to_string())
}


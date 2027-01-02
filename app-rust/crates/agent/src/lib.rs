pub mod runtime;
use minus_core::Locked as _;
pub use runtime::{
    pipe_job_response, start_llama_server, stop_llama_server,
};
pub mod io_guard;
pub use io_guard::{
    ensure_io_guard_for_state, get_io_guard_status,
    update_io_guard_config, IoGuardConfig, IoGuardTelemetry,
};
pub mod strata_update;
pub mod strata_mgr;
mod strata_settings;
pub use strata_settings::validate_strata_patch;
pub use strata_mgr::{
    adopt_strata_model_profile, delete_strata_profile,
    delete_strata_profile_in_dirs, find_strata_config_for_folder, find_strata_config_for_model,
    find_strata_runtime, get_active_strata_api_key, get_active_strata_info,
    is_strata_managed_by_minus, list_strata_native_configs,
    parse_strata_native_config_summary, read_strata_log_tail,
    scan_strata_model_path, start_strata_server, stop_strata_server, update_strata_native_config,
};
pub mod cloud;
pub mod context;
pub mod healing;
pub mod tool_output;

#[cfg(test)]
pub use context::offload_large_tool_output;
pub use context::{
    estimate_messages_tokens, hard_clamp_context,
    is_context_overflow_error, is_read_only_tool, read_instruction_file,
    prepend_notice_to_or_insert_user,
    own_user_text, strip_wrapped_context, system_prompt, wrap_user_message, GenerationRunStore, QueuedPrompt,
};
#[cfg(test)]
pub use healing::repair_relaxed_json;
pub use healing::{
    extract_healed_tool_calls, split_text_tool_calls, ToolTagHold, find_code_spans, heal_tool_arguments, 
    HealedToolCall, ProgressGuard, ProgressVerdict, RepetitionGuard, ThinkingStreamSplitter, ToolObservation,
};

use axum::http::header;
use bytes::Bytes;
use minus_core::{AppPaths, ProcessSupervisor};
use reqwest::Client;
use serde_json::Value;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::sync::Notify;

pub struct StreamJobInner {
    pub events: Vec<Bytes>,
    pub done: bool,
    pub cancelled: bool,
    /// Yanıtı bu bilgisayardaki motor yazıyor; motor güncellenirken bulut sohbetleri durdurulmaz.
    pub local: bool,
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
    pub active_streams: Mutex<HashMap<String, Arc<StreamJob>>>,
    pub live_metrics: Mutex<LiveMetrics>,
}

/// Belirteç tahmini. Ağırlıklar Qwen4 sözlüğüyle kod, JSON, günlük ve Türkçe/İngilizce metinlerde ölçülerek
/// ayarlandı (ortalama sapma %6); bu sözlükte her rakam ayrı belirteçtir. Kopyası: `ui/src/utils/engine/contextMath.js`.
pub fn estimate_tokens(text: &str) -> usize {
    let units: usize = text
        .chars()
        .map(|ch| match ch {
            'a'..='z' | 'A'..='Z' => 25,
            '0'..='9' => 130,
            '\n' => 110,
            _ if !ch.is_ascii() => 95,
            _ if ch.is_ascii_whitespace() => 3,
            _ => 55,
        })
        .sum();
    units.div_ceil(100)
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

fn format_tool_calls_brief(m: &Value) -> String {
    let Some(tcs) = m.get("tool_calls").and_then(|v| v.as_array()) else {
        return String::new();
    };
    let mut parts: Vec<String> = Vec::new();
    for tc in tcs {
        let name = tc
            .pointer("/function/name")
            .or_else(|| tc.get("name"))
            .and_then(|v| v.as_str())
            .unwrap_or("tool");
        let raw_args = tc
            .pointer("/function/arguments")
            .or_else(|| tc.get("arguments"))
            .and_then(|v| match v {
                Value::String(s) => Some(s.to_string()),
                Value::Object(_) => Some(v.to_string()),
                _ => None,
            })
            .unwrap_or_default();
        let brief_arg = if let Ok(arg_val) = serde_json::from_str::<Value>(&raw_args) {
            let mut kv: Vec<String> = Vec::new();
            for key in [
                "path",
                "file_path",
                "target_path",
                "command",
                "action",
                "tool",
                "query",
                "pattern",
                "url",
                "id",
                "status",
                "name",
            ] {
                if let Some(val) = arg_val.get(key) {
                    let s = match val {
                        Value::String(s) => s.trim().to_string(),
                        Value::Array(a) => format!("[{} öğe]", a.len()),
                        other => other.to_string(),
                    };
                    if !s.is_empty() {
                        let clipped: String = s.chars().take(120).collect();
                        kv.push(format!("{key}={clipped}"));
                    }
                }
            }
            if kv.is_empty() {
                raw_args.chars().take(120).collect()
            } else {
                kv.join(", ")
            }
        } else {
            raw_args.chars().take(120).collect()
        };
        if brief_arg.is_empty() {
            parts.push(format!("{name}()"));
        } else {
            parts.push(format!("{name}({brief_arg})"));
        }
    }
    parts.join("; ")
}

/// Sıkıştırılan mesajların yerine geçen metnin ilk satırı.
pub const SUMMARY_HEADER: &str = "[CONVERSATION SUMMARY]";

/// Sıkıştırma özeti mi? Eski sürümlerin sohbetlere yazdığı başlıklar da tanınır.
pub fn is_compaction_summary_text(text: &str) -> bool {
    let t = text.trim_start();
    t.starts_with(SUMMARY_HEADER)
        || t.starts_with("[Bağlam Sıkıştırma Özeti]")
        || t.starts_with("[Otomatik Bağlam Sıkıştırma Özeti]")
        || t.starts_with("[OTOMATIK COMPACTION OZETI]")
        || t.starts_with("[OTOMATIK OZET]")
        || t.starts_with("[ACİL BAĞLAM BARİYERİ")
}

fn collapse_ws_clip(s: &str, max_chars: usize) -> String {
    let one_line: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let chars: Vec<char> = one_line.chars().collect();
    if chars.len() <= max_chars {
        one_line
    } else {
        let head: String = chars[..max_chars.saturating_sub(1)].iter().collect();
        format!("{}…", head.trim_end())
    }
}

/// Bağlam eşiği dolduğunda veya LLM özetleyici erişilemediğinde yapılandırılmış Türkçe devam özeti üretir.
/// Konuşmanın başındaki ilk kullanıcı hedeflerini, varsa önceki sıkıştırma özetini, çalıştırılan araç/dosya
/// işlemlerini, başarısız denemeleri, diske aktarılan dosya yollarını ve en son kalınan noktayı korur.
pub fn build_compaction_summary(messages: &[Value], max_chars: usize) -> String {
    let mut digest = Digest::default();
    for m in messages {
        digest.add(m);
    }
    let Digest { prior_summaries, user_msgs, tool_actions, error_notes, offloaded_refs, assistant_notes } = digest;

    let mut sections: Vec<String> = vec!["[OTOMATIK OZET]".to_string()];
    sections.extend(prior_section(&prior_summaries, max_chars));
    sections.extend(goals_section(&user_msgs, max_chars));
    sections.extend(actions_section(tool_actions, max_chars));
    sections.extend(errors_section(error_notes));
    sections.extend(offloaded_section(offloaded_refs));
    sections.extend(notes_section(&assistant_notes, max_chars));

    let joined = sections.join("\n\n");
    let mut chars = joined.chars();
    let out: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{} …", out.trim_end())
    } else {
        out
    }
}

/// Özetlenecek konuşmadan toplananlar.
#[derive(Default)]
struct Digest {
    prior_summaries: Vec<String>,
    user_msgs: Vec<String>,
    tool_actions: Vec<String>,
    error_notes: Vec<String>,
    offloaded_refs: Vec<String>,
    assistant_notes: Vec<String>,
}

impl Digest {
    fn add(&mut self, m: &Value) {
            let role = m.get("role").and_then(|v| v.as_str()).unwrap_or("msg");
            let raw_content = content_text(m);
            let tc_brief = format_tool_calls_brief(m);

            if !raw_content.is_empty() && is_compaction_summary_text(&raw_content) {
                self.prior_summaries.push(raw_content);
                return;
            }

            self.note_offloaded(&raw_content);

            match role {
                "user" => {
                    let own_text = strip_wrapped_context(&raw_content).trim();
                    if !own_text.is_empty() {
                        self.user_msgs.push(own_text.to_string());
                    }
                }
                "assistant" => {
                    if !tc_brief.is_empty() {
                        self.tool_actions.push(tc_brief);
                    }
                    if !raw_content.is_empty() {
                        self.assistant_notes.push(raw_content);
                    }
                }
                "tool" => self.tool_result(m, raw_content),
                _ => {}
            }
    }

    /// Diske aktarılmış tam çıktıların yolları, her biri bir kez.
    fn note_offloaded(&mut self, content: &str) {
        for line in content.lines() {
            if line.contains("[TAM ÇIKTI DOSYAYA KAYDEDİLDİ:") {
                let clipped = collapse_ws_clip(line, 160);
                if !self.offloaded_refs.contains(&clipped) {
                    self.offloaded_refs.push(clipped);
                }
            }
        }
    }

    fn tool_result(&mut self, m: &Value, raw_content: String) {
            let tname = m
                .get("name")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .unwrap_or("tool");
            if !raw_content.is_empty() && !raw_content.starts_with("[Temizlendi:") {
                let lower = raw_content.to_ascii_lowercase();
                if lower.contains("error")
                    || lower.contains("failed")
                    || lower.contains("panicked")
                    || lower.contains("ebusy")
                    || lower.contains("exception")
                    || lower.contains("hata:")
                {
                    self.error_notes.push(format!("{tname}: {}", collapse_ws_clip(&raw_content, 130)));
                }
                self.tool_actions.push(format!("{tname} => {}", collapse_ws_clip(&raw_content, 110)));
            }
    }
}

fn content_text(m: &Value) -> String {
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

/// Bir önceki sıkıştırmanın özeti.
fn prior_section(prior_summaries: &[String], max_chars: usize) -> Option<String> {
    let last_prior = prior_summaries.last()?;
        let prior_budget = (max_chars / 3).clamp(180, 1800);
        Some(format!(
            "### Önceki Özet\n{}",
            trim_head_tail(last_prior, prior_budget)
        ))
}

/// İlk iki istek ve son istek.
fn goals_section(user_msgs: &[String], max_chars: usize) -> Option<String> {
    if user_msgs.is_empty() {
        return None;
    }
        let mut goal_lines: Vec<String> = Vec::new();
        let per_user = (max_chars / 6).clamp(90, 360);
        for (idx, u) in user_msgs.iter().take(2).enumerate() {
            goal_lines.push(format!("- İlk istek {}: {}", idx + 1, collapse_ws_clip(u, per_user)));
        }
        if user_msgs.len() > 2
            && let Some(last_u) = user_msgs.last()
        {
            goal_lines.push(format!("- Son istek: {}", collapse_ws_clip(last_u, per_user)));
        }
        Some(format!("### Ana Hedef ve Kullanıcı İstekleri\n{}", goal_lines.join("\n")))
}

/// Yapılan işlemler: tekrarsız; çoksa baştan ve sondan.
fn actions_section(tool_actions: Vec<String>, max_chars: usize) -> Option<String> {
    if tool_actions.is_empty() {
        return None;
    }
        let mut seen = std::collections::HashSet::new();
        let mut deduped: Vec<String> = Vec::new();
        for a in tool_actions {
            let clipped = collapse_ws_clip(&a, 140);
            if seen.insert(clipped.clone()) {
                deduped.push(clipped);
            }
        }
        let max_actions = if max_chars >= 2000 { 14 } else { 7 };
        let selected: Vec<String> = if deduped.len() <= max_actions {
            deduped
        } else {
            let head_n = max_actions / 2;
            let tail_n = max_actions - head_n;
            let mut v = deduped[..head_n].to_vec();
            v.push(format!("... (+{} ara işlem) ...", deduped.len() - max_actions));
            v.extend_from_slice(&deduped[deduped.len() - tail_n..]);
            v
        };
        let lines: Vec<String> = selected.into_iter().map(|s| format!("- {s}")).collect();
        Some(format!("### Yapılan İşlemler ve Araçlar\n{}", lines.join("\n")))
}

/// Son beş farklı hata.
fn errors_section(error_notes: Vec<String>) -> Option<String> {
    if error_notes.is_empty() {
        return None;
    }
        let mut seen_e = std::collections::HashSet::new();
        let mut err_lines: Vec<String> = Vec::new();
        for e in error_notes.into_iter().rev() {
            if seen_e.insert(e.clone()) {
                err_lines.push(format!("- {e}"));
                if err_lines.len() >= 5 {
                    break;
                }
            }
        }
        err_lines.reverse();
        Some(format!("### Hatalar ve Başarısız Denemeler\n{}", err_lines.join("\n")))
}

/// Diske kaydedilen ilk beş tam çıktı.
fn offloaded_section(offloaded_refs: Vec<String>) -> Option<String> {
    if offloaded_refs.is_empty() {
        return None;
    }
        let ref_lines: Vec<String> = offloaded_refs
            .into_iter()
            .take(5)
            .map(|r| format!("- {r}"))
            .collect();
        Some(format!("### Diske Kaydedilen Tam Çıktılar\n{}", ref_lines.join("\n")))
}

/// Modelin son üç notu.
fn notes_section(assistant_notes: &[String], max_chars: usize) -> Option<String> {
    if assistant_notes.is_empty() {
        return None;
    }
        let per_note = (max_chars / 5).clamp(90, 420);
        let tail_notes: Vec<String> = assistant_notes
            .iter()
            .rev()
            .take(3)
            .rev()
            .map(|n| format!("- {}", collapse_ws_clip(n, per_note)))
            .collect();
        Some(format!("### Son Durum ve Kaldığı Yer\n{}", tail_notes.join("\n")))
}

/// Baş + SON korumalı kırpma (`bulut_ozet.py` -> `kirp`).
pub fn trim_head_tail(s: &str, max_chars: usize) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= max_chars {
        return s.to_string();
    }
    if max_chars < 16 {
        return chars.into_iter().take(max_chars).collect();
    }
    let head = max_chars * 2 / 3;
    let tail = max_chars - head;
    let h: String = chars[..head].iter().collect();
    let t: String = chars[chars.len() - tail..].iter().collect();
    format!("{h}\n...[kırpıldı]...\n{t}")
}

type CachedStrataKey = Option<(std::time::Instant, Option<String>)>;

static STRATA_KEY_CACHE: std::sync::OnceLock<Mutex<CachedStrataKey>> = std::sync::OnceLock::new();

pub fn invalidate_strata_api_key_cache() {
    if let Some(lock) = STRATA_KEY_CACHE.get()
        && let Ok(mut g) = lock.lock()
    {
        *g = None;
    }
}

fn non_empty_env(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn load_strata_api_key() -> Option<String> {
    non_empty_env("STRATA_API_KEY")
        .or_else(strata_mgr::get_active_strata_api_key)
}

pub fn get_strata_api_key() -> Option<String> {
    let lock = STRATA_KEY_CACHE.get_or_init(|| Mutex::new(None));
    {
        let g = lock.locked();
        if let Some((ts, ref cached)) = *g
            && ts.elapsed() < Duration::from_secs(5)
        {
            return cached.clone();
        }
    }
    let fresh = load_strata_api_key();
    let mut g = lock.locked();
    *g = Some((std::time::Instant::now(), fresh.clone()));
    fresh
}

/// "Basic configuration" bir kimlik bilgisi değildir: gerçek değerde rakam, base64 işareti ya da sözcük ortasında büyük harf olur.
fn looks_random(token: &str) -> bool {
    token.bytes().any(|b| b.is_ascii_digit() || matches!(b, b'=' | b'+')) || token.bytes().skip(1).any(|b| b.is_ascii_uppercase())
}

/// Bulut LLM özetleyiciye gönderilecek transkriptteki API anahtarı, Bearer token ve şifre kalıplarını maskeler.
pub fn redact_compaction_secrets(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    let bytes = input.as_bytes();
    while i < bytes.len() {
        let rest = &input[i..];
        if rest.starts_with("-----BEGIN ")
            && let Some(hdr_end) = rest.find("KEY-----")
            && let Some(ftr_pos) = rest[hdr_end..].find("-----END ")
        {
            let after_end = hdr_end + ftr_pos + 9;
            if let Some(ftr_end) = rest[after_end..].find("-----") {
                out.push_str("[REDACTED_PRIVATE_KEY]");
                i += after_end + ftr_end + 5;
                continue;
            }
        }
        let matched_prefix = [
            "sk-ant-",
            "sk-proj-",
            "sk-",
            "AIza",
            "ghp_",
            "gho_",
            "github_pat_",
            "glpat-",
            "hf_",
            "xoxb-",
            "xoxp-",
            "AKIA",
            "ASIA",
            "ya29.",
        ]
        .iter()
        .find(|p| rest.starts_with(**p))
        // `task-scheduler.rs` içindeki "sk-" bir anahtarın başı değildir.
        .filter(|_| i == 0 || !bytes[i - 1].is_ascii_alphanumeric());
        if let Some(pref) = matched_prefix {
            let token_len = rest
                .bytes()
                .take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
                .count();
            if token_len >= pref.len() + 12 {
                out.push_str("[REDACTED_SECRET]");
                i += token_len;
                continue;
            }
        }
        if rest.len() > 14 && rest.as_bytes()[..7].eq_ignore_ascii_case(b"bearer ") {
            let after = &rest[7..];
            let token_len = after
                .bytes()
                .take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'+' | b'/' | b'='))
                .count();
            if token_len >= 16 && looks_random(&after[..token_len]) {
                out.push_str("Bearer [REDACTED_TOKEN]");
                i += 7 + token_len;
                continue;
            }
        }
        if rest.len() > 12 && rest.as_bytes()[..6].eq_ignore_ascii_case(b"basic ") {
            let after = &rest[6..];
            let token_len = after
                .bytes()
                .take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'='))
                .count();
            if token_len >= 12 && looks_random(&after[..token_len]) {
                out.push_str("Basic [REDACTED_TOKEN]");
                i += 6 + token_len;
                continue;
            }
        }
        let ch = rest.chars().next().unwrap_or('\0');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

pub fn is_strata_url(base_url: &str) -> bool {
    let Ok(parsed) = reqwest::Url::parse(base_url.trim()) else {
        return false;
    };
    if !matches!(parsed.scheme(), "http" | "https") {
        return false;
    }
    let Some(host) = parsed.host_str() else {
        return false;
    };
    let host_clean = host
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_ascii_lowercase();
    let is_loopback = host_clean == "localhost"
        || host_clean.ends_with(".localhost")
        || host_clean
            .parse::<std::net::IpAddr>()
            .map(|ip| ip.is_loopback())
            .unwrap_or(false);
    if !is_loopback {
        return false;
    }
    let Some(port) = parsed.port_or_known_default() else {
        return false;
    };
    let active_port = strata_mgr::get_active_strata_port();
    port == 18500 || port == 47831 || port == minus_core::strata_port() || active_port == Some(port)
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
    if is_strata_url(base)
        && let Some(key) = get_strata_api_key()
    {
        req = req.bearer_auth(key);
    }
    req.send().await.map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_strata_url_only_accepts_loopback_with_strata_port() {
        assert!(is_strata_url("http://127.0.0.1:18500/v1"));
        assert!(is_strata_url("http://localhost:47831"));
        assert!(is_strata_url("http://[::1]:18500"));
        assert!(!is_strata_url("https://evil.com/strata/:18500"));
        assert!(!is_strata_url("https://strata.attacker.com:18500/v1"));
        assert!(!is_strata_url("http://127.0.0.1:8080/strata"));
        assert!(!is_strata_url("not a url strata:18500"));
    }

    #[test]
    fn non_empty_env_and_poisoned_strata_cache_recover_cleanly() {
        let lock = STRATA_KEY_CACHE.get_or_init(|| Mutex::new(None));
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _g = lock.lock().unwrap();
            panic!("poison test");
        }));
        let _ = get_strata_api_key();
        assert!(non_empty_env("PATH").is_some());
        assert!(non_empty_env("MINUS_NONEXISTENT_ENV_VAR_XYZ").is_none());
    }
}

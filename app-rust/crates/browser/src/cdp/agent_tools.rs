mod page_open;
mod page_input;
mod page_inspect;
use page_open::*;
use page_input::*;
use page_inspect::*;
use super::{cdp_dispatch_action, cdp_ws_command, cdp_ws_command_with_timeout};
use serde_json::{json, Value};
use std::time::Duration;

fn parse_numeric_ref_id(args: &Value) -> Result<String, String> {
    let Some(v) = args.get("ref") else {
        return Ok(String::new());
    };
    if let Some(n) = v.as_u64() {
        return Ok(n.to_string());
    }
    if let Some(s) = v.as_str() {
        let cleaned = s.trim().trim_start_matches(['e', 'E', '#']);
        if cleaned.is_empty() {
            return Ok(String::new());
        }
        if cleaned.chars().all(|c| c.is_ascii_digit()) {
            return Ok(cleaned.to_string());
        }
        return Err(format!("Geçersiz ref kimliği (yalnızca sayı kabul edilir): {s}"));
    }
    Err("Geçersiz ref parametresi".into())
}

fn eval_js_timeout(ws_url: &str, expr: &str, timeout: Duration) -> Result<Value, String> {
    let res = cdp_ws_command_with_timeout(
        ws_url,
        "Runtime.evaluate",
        json!({
            "expression": expr,
            "returnByValue": true,
            "awaitPromise": true
        }),
        timeout,
    )?;
    if let Some(exc) = res.get("exceptionDetails") {
        return Err(format!("JS hatası: {exc}"));
    }
    Ok(res.pointer("/result/value").cloned().unwrap_or(json!(null)))
}

fn eval_js(ws_url: &str, expr: &str) -> Result<Value, String> {
    eval_js_timeout(ws_url, expr, Duration::from_secs(12))
}

/// Saf-Rust CDP ajan tarayıcı aracı: Minus UI (:8765) sekmesine ASLA dokunmadan
/// doğrudan sağdaki canlı WebView2 tarayıcı sekmesini kontrol eder (sıfır Node.js/Playwright kilidi).
pub fn cdp_run_agent_tool(ws_url: &str, tool: &str, args: &Value) -> Result<Value, String> {
    match tool {
        "browser_navigate" | "navigate" | "goto" => browser_navigate_tool(ws_url, args),
        "browser_snapshot" | "snapshot" | "read" => browser_snapshot_tool(ws_url),
        "browser_click" | "click" => browser_click_tool(ws_url, args),
        "browser_type" | "type" | "fill" => browser_type_tool(ws_url, args),
        "browser_select" | "select" | "select_option" => browser_select_tool(ws_url, args),
        "browser_wait_for" | "wait_for" | "wait" => browser_wait_for_tool(ws_url, args),
        "browser_console" | "console" | "console_messages" => {
            let raw = eval_js(ws_url, "(() => ({ items: (window.__minusConsoleLog || []).slice(-30) }))()")?;
            Ok(redact_and_cap_tool_json(&raw, MAX_AGENT_TOOL_JSON_BYTES))
        }
        "browser_network" | "network" | "network_requests" => {
            let raw = eval_js(ws_url, "(() => ({ items: (window.__minusNetLog || []).slice(-30) }))()")?;
            Ok(redact_and_cap_tool_json(&raw, MAX_AGENT_TOOL_JSON_BYTES))
        }
        "browser_screenshot" | "screenshot" => browser_screenshot_tool(ws_url, args),
        "browser_scroll" | "scroll" => browser_scroll_tool(ws_url, args),
        "browser_back" | "back" => cdp_dispatch_action(ws_url, "back", &json!({})),
        "browser_forward" | "forward" => cdp_dispatch_action(ws_url, "forward", &json!({})),
        "browser_reload" | "reload" => cdp_dispatch_action(ws_url, "reload", &json!({})),
        "browser_eval" | "browser_evaluate" | "eval" => browser_eval_tool(ws_url, args),
        "browser_press_key" | "key" => browser_press_key_tool(ws_url, args),
        other => Err(format!("Desteklenmeyen tarayıcı aracı: {other}. Kullanılabilir: browser_navigate, browser_snapshot, browser_click, browser_type, browser_select, browser_wait_for, browser_console, browser_network, browser_screenshot, browser_scroll, browser_back, browser_forward, browser_reload, browser_press_key, browser_eval")),
    }
}

const MAX_AGENT_TOOL_JSON_BYTES: usize = 64 * 1024;

pub(crate) fn redact_and_cap_tool_json(v: &Value, max_bytes: usize) -> Value {
    let redacted = crate::redact_json_value(v);
    let serialized = serde_json::to_string(&redacted).unwrap_or_default();
    if serialized.len() <= max_bytes {
        return redacted;
    }
    let preview: String = serialized.chars().take(max_bytes.min(4096)).collect();
    json!({
        "truncated": true,
        "original_bytes": serialized.len(),
        "max_bytes": max_bytes,
        "preview": preview
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browser_eval_requires_explicit_confirm_and_ref_rejects_css_injection() {
        let err = cdp_run_agent_tool(
            "ws://127.0.0.1:9222/devtools/page/1",
            "browser_eval",
            &json!({ "code": "document.cookie" }),
        )
        .unwrap_err();
        assert!(err.contains("confirm: true"), "err={err}");

        let ref_err = cdp_run_agent_tool(
            "ws://127.0.0.1:9222/devtools/page/1",
            "browser_click",
            &json!({ "ref": "1\"], a[href*=x" }),
        )
        .unwrap_err();
        assert!(ref_err.contains("Geçersiz ref"), "ref_err={ref_err}");
        assert_eq!(parse_numeric_ref_id(&json!({ "ref": "e42" })).unwrap(), "42");
        assert_eq!(parse_numeric_ref_id(&json!({ "ref": 7 })).unwrap(), "7");

        // Destructive: confirm/confirmed argümanı sunucu politikasını atlayamamalı
        let bypass_err = cdp_run_agent_tool(
            "ws://127.0.0.1:9222/devtools/page/1",
            "browser_eval",
            &json!({ "confirm": true, "confirmed": true, "code": "1+1" }),
        )
        .unwrap_err();
        assert!(bypass_err.contains("sunucu politikası"), "bypass_err={bypass_err}");
    }

    #[test]
    fn p16_redact_and_cap_tool_json_redacts_secrets_and_caps_oversized_payload() {
        let sk_dummy = concat!("sk-", "browserLeak999");
        let frag_url = format!("{}://docs.rs/cb#access_token=fragSecret77", "https");
        let input = json!({
            "logs": [
                format!("token={sk_dummy}"),
                "ŞİFRE=cokGizli123",
                "normal satır"
            ],
            "url": frag_url
        });
        let small = redact_and_cap_tool_json(&input, MAX_AGENT_TOOL_JSON_BYTES);
        let small_s = serde_json::to_string(&small).unwrap();
        assert!(!small_s.contains(sk_dummy), "secret sızmamalı: {small_s}");
        assert!(!small_s.contains("cokGizli123"), "Türkçe şifre sızmamalı: {small_s}");
        assert!(!small_s.contains("fragSecret77"), "fragment token sızmamalı: {small_s}");
        assert!(small_s.contains("normal satır"));

        // Yıkıcı: 64 KiB üstü yük kırpılmalı ve meta alanları dönmeli
        let huge = json!({ "blob": "A".repeat(MAX_AGENT_TOOL_JSON_BYTES + 2048) });
        let capped = redact_and_cap_tool_json(&huge, MAX_AGENT_TOOL_JSON_BYTES);
        assert_eq!(capped["truncated"], json!(true));
        assert!(capped["original_bytes"].as_u64().unwrap() > MAX_AGENT_TOOL_JSON_BYTES as u64);
        assert_eq!(capped["max_bytes"], json!(MAX_AGENT_TOOL_JSON_BYTES));
        assert!(capped["preview"].as_str().unwrap().len() <= 4096);
    }
}


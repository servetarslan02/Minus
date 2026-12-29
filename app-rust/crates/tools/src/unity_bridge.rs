use crate::{hooks, load_unity_tools};
use serde_json::{json, Value};
use std::path::Path;

use reqwest::Client;
use std::time::Duration;

pub const UNITY_MCP_URL: &str = "http://127.0.0.1:18091/mcp";

/// Yalnızca yerel `http://127.0.0.1:<port>` veya `http://localhost:<port>` biçimindeki,
/// userinfo içermeyen ve Minus'un kendi korumalı portlarıyla çakışmayan Unity MCP URL'lerini kabul eder.
pub fn parse_safe_unity_mcp_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let parsed = reqwest::Url::parse(trimmed).ok()?;
    if parsed.scheme() != "http" {
        return None;
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return None;
    }
    let host = parsed.host_str()?.to_ascii_lowercase();
    if host != "127.0.0.1" && host != "localhost" {
        return None;
    }
    let port = parsed.port()?;
    if matches!(port, 8765 | 18081 | 18082 | 18084 | 18500) {
        return None;
    }
    Some(parsed.to_string())
}

pub fn unity_mcp_url() -> String {
    std::env::var("MINUS_UNITY_MCP_URL")
        .ok()
        .and_then(|s| parse_safe_unity_mcp_url(&s))
        .unwrap_or_else(|| UNITY_MCP_URL.to_string())
}

pub fn is_destructive_unity_tool(tool_name: &str) -> bool {
    let low = tool_name.trim().to_ascii_lowercase();
    low.starts_with("delete_")
        || low.starts_with("remove_")
        || low.starts_with("destroy_")
        || low == "execute_menu_item"
        || low == "batch_execute"
}

pub fn extract_unity_csharp_snippets(args: &Value) -> Vec<String> {
    let mut out = Vec::new();
    for key in ["contents", "code", "newText", "replacement", "text"] {
        if let Some(s) = args.get(key).and_then(|v| v.as_str())
            && !s.trim().is_empty()
        {
            out.push(s.to_string());
        }
    }
    if let Some(edits) = args.get("edits").and_then(|v| v.as_array()) {
        for edit in edits {
            for key in ["newText", "new_text", "replacement", "text", "contents", "code"] {
                if let Some(s) = edit.get(key).and_then(|v| v.as_str())
                    && !s.trim().is_empty()
                {
                    out.push(s.to_string());
                }
            }
        }
    }
    out
}

pub fn check_unity_tool_args(tool_name: &str, args: &Value) -> Option<String> {
    if matches!(
        tool_name,
        "create_script" | "apply_text_edits" | "script_apply_edits" | "manage_script"
    ) {
        for snippet in extract_unity_csharp_snippets(args) {
            if let Some(warn) = hooks::check_unity_csharp(&snippet) {
                return Some(warn);
            }
        }
    }
    None
}

pub async fn call_unity_mcp(
    http: &Client,
    tool_name: &str,
    args: &Value,
) -> Result<Value, String> {
    // C# yazan veya düzenleyen çağrıları Unity'ye gitmeden denetle (contents, code ve edits[] dahil).
    if let Some(warn) = check_unity_tool_args(tool_name, args) {
        return Err(warn);
    }
    let url = unity_mcp_url();
    let body = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": { "name": tool_name, "arguments": args }
    });
    let resp = http
        .post(&url)
        .json(&body)
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .map_err(|e| format!("Unity MCP erişilemiyor ({url}): {e}"))?;
    let status = resp.status();
    let raw_text = resp
        .text()
        .await
        .map_err(|e| format!("Unity MCP yanıt okuma hatası ({status}): {e}"))?;
    if !status.is_success() {
        let preview: String = raw_text.chars().take(240).collect();
        return Err(format!("Unity MCP HTTP {status}: {preview}"));
    }
    let val: Value = serde_json::from_str(&raw_text)
        .map_err(|e| format!("Unity MCP JSON hatası ({status}): {e}"))?;
    if let Some(err) = val.get("error") {
        return Err(format!("Unity MCP hatası: {err}"));
    }
    Ok(val.get("result").cloned().unwrap_or(val))
}

pub async fn list_unity_tools_live_or_cached(
    http: &Client,
    root: &Path,
    data_dir: &Path,
) -> Value {
    let url = unity_mcp_url();
    let body = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/list",
        "params": {}
    });
    if let Ok(resp) = http
        .post(&url)
        .json(&body)
        .timeout(Duration::from_secs(3))
        .send()
        .await
        && resp.status().is_success()
        && let Ok(val) = resp.json::<Value>().await
        && let Some(tools) = val.get("result").and_then(|r| r.get("tools"))
    {
        return tools.clone();
    }
    load_unity_tools(root, data_dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unity_edits_array_csharp_is_checked() {
        let args = json!({
            "path": "Assets/Scripts/Cam.cs",
            "edits": [
                { "startLine": 1, "endLine": 2, "newText": "var c = new CinemachineVirtualCamera();" }
            ]
        });
        let warn = check_unity_tool_args("apply_text_edits", &args);
        assert!(warn.is_some(), "edits[].newText deprecated Unity API must be caught");
    }

    #[test]
    fn unity_verbatim_string_does_not_break_comment_stripper() {
        let code = "var p = @\"C:\\temp\\\"; // CinemachineVirtualCamera yorumda\nvar ok = new CinemachineCamera();";
        assert!(hooks::check_unity_csharp(code).is_none());
        let bad = "var p = @\"C:\\temp\\\";\nvar x = new CinemachineVirtualCamera();";
        assert!(hooks::check_unity_csharp(bad).is_some());
    }

    #[test]
    fn destructive_unity_tools_are_flagged() {
        assert!(is_destructive_unity_tool("delete_script"));
        assert!(is_destructive_unity_tool("execute_menu_item"));
        assert!(is_destructive_unity_tool("remove_component"));
        assert!(!is_destructive_unity_tool("read_console"));
        assert!(!is_destructive_unity_tool("create_script"));
    }

    #[test]
    fn unity_mcp_url_rejects_userinfo_and_protected_ports() {
        assert!(parse_safe_unity_mcp_url(concat!("http", "://127.0.0.1:18091/mcp")).is_some());
        assert!(parse_safe_unity_mcp_url(concat!("http", "://localhost:18091/mcp")).is_some());
        assert!(parse_safe_unity_mcp_url(concat!("http", "://localhost:80@evil.example/mcp")).is_none());
        assert!(parse_safe_unity_mcp_url(concat!("http", "://127.0.0.1:18081/mcp")).is_none());
        assert!(parse_safe_unity_mcp_url(concat!("http", "://127.0.0.1:8765/mcp")).is_none());
        assert!(parse_safe_unity_mcp_url(concat!("https", "://127.0.0.1:18091/mcp")).is_none());
        assert!(parse_safe_unity_mcp_url(concat!("http", "://127.0.0.1/mcp")).is_none());
    }
}

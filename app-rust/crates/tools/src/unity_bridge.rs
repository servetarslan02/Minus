use crate::hooks;
use serde_json::Value;

pub const UNITY_MCP_URL: &str = "http://127.0.0.1:18091/mcp";

/// Yalnızca yerel `http://127.0.0.1:<port>` veya `http://localhost:<port>` biçimindeki,
/// userinfo/query/fragment içermeyen ve Minus'un kendi korumalı portlarıyla çakışmayan Unity MCP URL'lerini kabul eder.
pub fn parse_safe_unity_mcp_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let parsed = reqwest::Url::parse(trimmed).ok()?;
    if parsed.scheme() != "http" {
        return None;
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return None;
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return None;
    }
    let host = parsed.host_str()?.to_ascii_lowercase();
    if host != "127.0.0.1" && host != "localhost" {
        return None;
    }
    let port = parsed.port()?;
    if minus_core::is_minus_port(port) {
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

fn check_unity_tool_args_inner(tool_name: &str, args: &Value, depth: usize) -> Option<String> {
    const MAX_BATCH_DEPTH: usize = 8;
    if depth > MAX_BATCH_DEPTH {
        return Some("batch_execute iç içe derinlik sınırını (8) aştı.".to_string());
    }
    let norm = tool_name.trim().to_ascii_lowercase();
    if matches!(
        norm.as_str(),
        "create_script" | "apply_text_edits" | "script_apply_edits" | "manage_script"
    ) {
        for snippet in extract_unity_csharp_snippets(args) {
            if let Some(warn) = hooks::check_unity_csharp(&snippet) {
                return Some(warn);
            }
        }
    } else if norm == "batch_execute" {
        for list_key in ["commands", "steps", "calls", "actions", "batch"] {
            if let Some(items) = args.get(list_key).and_then(|v| v.as_array()) {
                for item in items {
                    let sub_name = item
                        .get("tool")
                        .or_else(|| item.get("name"))
                        .or_else(|| item.get("tool_name"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    let sub_args = item
                        .get("params")
                        .or_else(|| item.get("arguments"))
                        .or_else(|| item.get("args"))
                        .unwrap_or(item);
                    if !sub_name.trim().is_empty()
                        && let Some(warn) = check_unity_tool_args_inner(sub_name, sub_args, depth + 1)
                    {
                        return Some(warn);
                    }
                }
            }
        }
    }
    None
}

pub fn check_unity_tool_args(tool_name: &str, args: &Value) -> Option<String> {
    check_unity_tool_args_inner(tool_name, args, 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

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
    fn unity_mcp_url_rejects_userinfo_query_fragment_and_protected_ports() {
        assert!(parse_safe_unity_mcp_url(concat!("http", "://127.0.0.1:18091/mcp")).is_some());
        assert!(parse_safe_unity_mcp_url(concat!("http", "://localhost:18091/mcp")).is_some());
        assert!(parse_safe_unity_mcp_url(concat!("http", "://localhost:80@evil.example/mcp")).is_none());
        assert!(parse_safe_unity_mcp_url(concat!("http", "://127.0.0.1:18091/mcp?token=1")).is_none());
        assert!(parse_safe_unity_mcp_url(concat!("http", "://127.0.0.1:18091/mcp#frag")).is_none());
        assert!(parse_safe_unity_mcp_url(concat!("http", "://127.0.0.1:18081/mcp")).is_none());
        assert!(parse_safe_unity_mcp_url(concat!("http", "://127.0.0.1:18500/mcp")).is_none());
        assert!(parse_safe_unity_mcp_url(concat!("http", "://127.0.0.1:8765/mcp")).is_none());
        assert!(parse_safe_unity_mcp_url(concat!("https", "://127.0.0.1:18091/mcp")).is_none());
        assert!(parse_safe_unity_mcp_url(concat!("http", "://127.0.0.1/mcp")).is_none());
    }

    #[test]
    fn check_unity_tool_args_normalizes_name_and_scans_batch_execute_recursively() {
        let args = json!({
            "contents": "var c = new CinemachineVirtualCamera();"
        });
        assert!(
            check_unity_tool_args("  Create_Script ", &args).is_some(),
            "Mixed-case and whitespace tool_name must still be checked"
        );

        let batch = json!({
            "commands": [
                {
                    "tool": "batch_execute",
                    "params": {
                        "steps": [
                            {
                                "name": " APPLY_TEXT_EDITS ",
                                "arguments": {
                                    "edits": [{ "newText": "var c = new CinemachineVirtualCamera();" }]
                                }
                            }
                        ]
                    }
                }
            ]
        });
        assert!(
            check_unity_tool_args("BATCH_EXECUTE", &batch).is_some(),
            "Nested batch_execute C# edits must be caught"
        );

        // Excessive recursion depth must fail closed
        let mut deep = json!({ "tool": "read_console", "params": {} });
        for _ in 0..10 {
            deep = json!({ "commands": [{ "tool": "batch_execute", "params": deep }] });
        }
        assert!(
            check_unity_tool_args("batch_execute", &deep).is_some(),
            "Excessive batch_execute nesting must be rejected"
        );
    }

    #[test]
    fn unity_url_env_is_validated() {
        let prev = std::env::var_os("MINUS_UNITY_MCP_URL");
        unsafe {
            std::env::set_var("MINUS_UNITY_MCP_URL", "http://127.0.0.1:18091/mcp?evil=1");
        }
        assert_eq!(unity_mcp_url(), UNITY_MCP_URL);
        unsafe {
            std::env::set_var("MINUS_UNITY_MCP_URL", "http://127.0.0.1:18095/mcp");
        }
        assert_eq!(unity_mcp_url(), "http://127.0.0.1:18095/mcp");
        match prev {
            Some(v) => unsafe { std::env::set_var("MINUS_UNITY_MCP_URL", v); },
            None => unsafe { std::env::remove_var("MINUS_UNITY_MCP_URL"); },
        }
    }
}

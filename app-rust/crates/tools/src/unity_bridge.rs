use crate::{hooks, load_unity_tools};
use serde_json::{json, Value};
use std::path::Path;

    use reqwest::Client;
    use std::time::Duration;

    pub const UNITY_MCP_URL: &str = "http://127.0.0.1:18091/mcp";

    pub async fn call_unity_mcp(
        http: &Client,
        tool_name: &str,
        args: &Value,
    ) -> Result<Value, String> {
        // C# yazan çağrıları Unity'ye gitmeden denetle.
        if matches!(tool_name, "create_script" | "apply_text_edits" | "script_apply_edits") {
            let code = args
                .get("contents")
                .or_else(|| args.get("code"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if let Some(warn) = hooks::check_unity_csharp(code) {
                return Err(warn);
            }
        }
        let body = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": { "name": tool_name, "arguments": args }
        });
        let resp = http
            .post(UNITY_MCP_URL)
            .json(&body)
            .timeout(Duration::from_secs(30))
            .send()
            .await
            .map_err(|e| format!("Unity MCP erişilemiyor ({UNITY_MCP_URL}): {e}"))?;
        let status = resp.status();
        let val: Value = resp
            .json()
            .await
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
        let body = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/list",
            "params": {}
        });
        if let Ok(resp) = http
            .post(UNITY_MCP_URL)
            .json(&body)
            .timeout(Duration::from_secs(3))
            .send()
            .await
        {
            if let Ok(val) = resp.json::<Value>().await {
                if let Some(tools) = val.get("result").and_then(|r| r.get("tools")) {
                    return tools.clone();
                }
            }
        }
        load_unity_tools(root, data_dir)
    }

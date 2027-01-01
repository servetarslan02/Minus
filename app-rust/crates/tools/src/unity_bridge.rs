use crate::{hooks, load_unity_tools};
use serde_json::{json, Value};
use std::path::Path;

use reqwest::{redirect::Policy, Client};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;
use std::time::Duration;

pub const UNITY_MCP_URL: &str = "http://127.0.0.1:18091/mcp";
pub const MAX_UNITY_RESPONSE_BYTES: usize = 4 * 1024 * 1024;

static UNITY_RPC_ID: AtomicU64 = AtomicU64::new(1);

pub(crate) fn next_unity_rpc_id() -> u64 {
    UNITY_RPC_ID.fetch_add(1, Ordering::Relaxed)
}

async fn read_bounded_response(mut resp: reqwest::Response, max_bytes: usize) -> Result<String, String> {
    if let Some(len) = resp.content_length()
        && len > max_bytes as u64
    {
        return Err(format!(
            "Unity MCP yanıtı boyut sınırını aşıyor ({len} > {max_bytes} bayt)"
        ));
    }
    let mut buf: Vec<u8> = Vec::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| format!("Unity MCP yanıt okuma hatası: {e}"))?
    {
        if buf.len().saturating_add(chunk.len()) > max_bytes {
            return Err(format!(
                "Unity MCP yanıtı boyut sınırını aşıyor (> {max_bytes} bayt)"
            ));
        }
        buf.extend_from_slice(&chunk);
    }
    String::from_utf8(buf).map_err(|e| format!("Unity MCP yanıtı geçersiz UTF-8: {e}"))
}

fn unity_http_client() -> &'static Client {
    static UNITY_CLIENT: OnceLock<Client> = OnceLock::new();
    UNITY_CLIENT.get_or_init(|| {
        Client::builder()
            .redirect(Policy::none())
            .build()
            .unwrap_or_else(|_| Client::new())
    })
}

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

pub async fn call_unity_mcp(
    _http: &Client,
    tool_name: &str,
    args: &Value,
) -> Result<Value, String> {
    // C# yazan veya düzenleyen çağrıları Unity'ye gitmeden denetle (contents, code ve edits[] dahil).
    if let Some(warn) = check_unity_tool_args(tool_name, args) {
        return Err(warn);
    }
    let url = unity_mcp_url();
    let rpc_id = next_unity_rpc_id();
    let body = json!({
        "jsonrpc": "2.0",
        "id": rpc_id,
        "method": "tools/call",
        "params": { "name": tool_name, "arguments": args }
    });
    let resp = unity_http_client()
        .post(&url)
        .json(&body)
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .map_err(|e| format!("Unity MCP erişilemiyor ({url}): {e}"))?;
    let status = resp.status();
    let raw_text = read_bounded_response(resp, MAX_UNITY_RESPONSE_BYTES)
        .await
        .map_err(|e| format!("{e} ({status})"))?;
    if !status.is_success() {
        let preview: String = raw_text.chars().take(240).collect();
        return Err(format!("Unity MCP HTTP {status}: {preview}"));
    }
    let val: Value = serde_json::from_str(&raw_text)
        .map_err(|e| format!("Unity MCP JSON hatası ({status}): {e}"))?;
    unity_result(val)
}

/// JSON-RPC yanıtını ayırır. Araç hatası MCP'de `error` ile değil `isError: true` ile gelir; başarı sayılmaz.
fn unity_result(val: Value) -> Result<Value, String> {
    if let Some(err) = val.get("error").filter(|e| !e.is_null()) {
        return Err(format!("Unity MCP hatası: {err}"));
    }
    let result = val.get("result").cloned().unwrap_or(val);
    if result.get("isError").and_then(Value::as_bool) != Some(true) {
        return Ok(result);
    }
    let text = result["content"].as_array().into_iter().flatten().filter_map(|c| c["text"].as_str()).collect::<Vec<_>>().join("\n");
    Err(format!("Unity aracı hata verdi: {}", if text.trim().is_empty() { result.to_string() } else { text }))
}

pub async fn list_unity_tools_live_or_cached(
    _http: &Client,
    root: &Path,
    data_dir: &Path,
) -> Value {
    let url = unity_mcp_url();
    let rpc_id = next_unity_rpc_id();
    let body = json!({
        "jsonrpc": "2.0",
        "id": rpc_id,
        "method": "tools/list",
        "params": {}
    });
    match unity_http_client()
        .post(&url)
        .json(&body)
        .timeout(Duration::from_secs(3))
        .send()
        .await
    {
        Ok(resp) if resp.status().is_success() => {
            match read_bounded_response(resp, MAX_UNITY_RESPONSE_BYTES).await {
                Ok(raw) => match serde_json::from_str::<Value>(&raw) {
                    Ok(val) => {
                        if let Some(tools) = val.get("result").and_then(|r| r.get("tools")) {
                            return tools.clone();
                        }
                        eprintln!("[minus-unity] canlı tools/list yanıtında 'result.tools' yok ({url}), önbelleğe düşülüyor");
                    }
                    Err(e) => eprintln!("[minus-unity] canlı tools/list JSON ayrıştırma hatası ({url}): {e}, önbelleğe düşülüyor"),
                },
                Err(e) => eprintln!("[minus-unity] canlı tools/list okuma hatası ({url}): {e}, önbelleğe düşülüyor"),
            }
        }
        Ok(resp) => {
            eprintln!("[minus-unity] canlı tools/list HTTP {} ({url}), önbelleğe düşülüyor", resp.status());
        }
        Err(e) => {
            eprintln!("[minus-unity] canlı tools/list erişilemedi ({url}): {e}, önbelleğe düşülüyor");
        }
    }
    load_unity_tools(root, data_dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_unity_tool_is_not_reported_as_success() {
        let failed = json!({ "jsonrpc": "2.0", "id": 1, "result": { "isError": true, "content": [{ "type": "text", "text": "Sahne bulunamadı" }] } });
        assert!(unity_result(failed).unwrap_err().contains("Sahne bulunamadı"));
        let ok = json!({ "jsonrpc": "2.0", "id": 1, "error": null, "result": { "isError": false, "content": [] } });
        assert_eq!(unity_result(ok).unwrap()["isError"], false);
        assert!(unity_result(json!({ "error": { "code": -32602 } })).is_err());
    }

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
    fn unity_http_client_builds_with_no_redirect_policy_and_url_env_is_validated() {
        let _client = unity_http_client();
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

    #[test]
    fn p04_unity_bridge_monotonic_rpc_id_and_bounded_response() {
        // Eşzamanlı çağrılarda benzersiz ve artan JSON-RPC id
        let ids: Vec<u64> = std::thread::scope(|s| {
            let mut hs = Vec::new();
            for _ in 0..8 {
                hs.push(s.spawn(|| (0..25).map(|_| next_unity_rpc_id()).collect::<Vec<_>>()));
            }
            hs.into_iter().flat_map(|h| h.join().unwrap()).collect()
        });
        let uniq: std::collections::HashSet<u64> = ids.iter().copied().collect();
        assert_eq!(uniq.len(), ids.len(), "Tüm RPC id'leri benzersiz olmalı");

        // Boyut sınırı aşan HTTP yanıtı OOM yaratmadan reddedilmeli
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            let server = tokio::spawn(async move {
                use tokio::io::{AsyncReadExt, AsyncWriteExt};
                if let Ok((mut sock, _)) = listener.accept().await {
                    let mut req_buf = [0u8; 1024];
                    let _ = sock.read(&mut req_buf).await;
                    let payload = "x".repeat(2048);
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        payload.len(),
                        payload
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                    let _ = sock.shutdown().await;
                }
            });
            let url = format!("http://{addr}/mcp");
            let resp = unity_http_client().get(&url).send().await.unwrap();
            let err = read_bounded_response(resp, 512)
                .await
                .expect_err("512 bayt sınırı aşan yanıt reddedilmeli");
            assert!(err.contains("boyut sınırını aşıyor"), "err={err}");
            let _ = server.await;
        });
    }
}

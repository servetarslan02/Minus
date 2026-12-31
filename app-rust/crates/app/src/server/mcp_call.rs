//! Ajanın dış MCP araçlarını çağırdığı tek yol: araç bilgisini tazeler, çağırır ve hatada doğru
//! çağrı biçimini ekler. Model tam yetkilidir, onay sorulmaz; izin matrisi yalnızca HTTP uçlarında uygulanır.

use super::*;
use minus_mcp_server::{McpPermissionMode, requires_user_approval};
use std::collections::HashSet;
use std::sync::OnceLock;

/// Kayıtlı veya yerleşik bir dış MCP sunucusuysa izin modu; Minus'un kendi ad alanlarında `None`.
pub(super) fn permission_mode(state: &AppState, ns: &str) -> Option<McpPermissionMode> {
    // Terminator, `desktop_control` ile aynı kalıcı köprüyü kullanır.
    if matches!(ns, "core" | "memory" | "notes" | "web") || ns.eq_ignore_ascii_case("terminator") {
        return None;
    }
    if let Some(cfg) = load_mcps(state).iter().find(|m| {
        m.get("name").and_then(|v| v.as_str()).is_some_and(|s| s.eq_ignore_ascii_case(ns))
    }) {
        return Some(match cfg.get("permission_mode").and_then(|v| v.as_str()) {
            Some("always_allow") => McpPermissionMode::AlwaysAllow,
            Some("always_ask") => McpPermissionMode::AlwaysAsk,
            _ => McpPermissionMode::AskBeforeChanges,
        });
    }
    (ns.eq_ignore_ascii_case("unity") || resolve_local_npm_mcp(state, ns).is_some()).then_some(McpPermissionMode::AskBeforeChanges)
}

enum Target {
    Unity,
    Http(String),
    Stdio(String, Vec<String>),
}

fn resolve_target(state: &AppState, ns: &str) -> Result<Target, String> {
    if ns.eq_ignore_ascii_case("unity") {
        return Ok(Target::Unity);
    }
    let field = |m: &Value, k: &str| m.get(k).and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    if let Some(cfg) = load_mcps(state).iter().find(|m| field(m, "name").eq_ignore_ascii_case(ns)) {
        if !mcp_is_enabled(cfg) {
            return Err(format!("'{ns}' MCP sunucusu devre dışı (enable: false)."));
        }
        let (url, command) = (field(cfg, "url"), field(cfg, "command"));
        if !url.is_empty() {
            return Ok(Target::Http(url));
        }
        if !command.is_empty() {
            return Ok(Target::Stdio(command, extract_mcp_args(cfg)));
        }
        return Err(format!("'{ns}' MCP kaydında command veya url tanımlı değil."));
    }
    resolve_local_npm_mcp(state, ns)
        .map(|(program, args)| Target::Stdio(program, args))
        .ok_or_else(|| format!("'{ns}' adlı MCP sunucusu bulunamadı. Kayıtlı sunucular için list_mcp kullan."))
}

/// Sunucunun canlı araç listesini alır ve arama indeksini tazeler.
pub(super) async fn fetch_tools(state: &AppState, ns: &str) -> Result<Vec<Value>, String> {
    let tools = match resolve_target(state, ns)? {
        Target::Unity => {
            unity_bridge::list_unity_tools_live_or_cached(&state.http, &state.paths.root, &state.paths.data_dir)
                .await
                .as_array()
                .cloned()
                .unwrap_or_default()
        }
        Target::Http(url) => {
            let rpc = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {} });
            let v = post_mcp_json_bounded(&state.http, &url, &rpc, 20, ns).await?;
            let raw = v
                .pointer("/result/tools")
                .and_then(|t| t.as_array())
                .cloned()
                .ok_or_else(|| format!("MCP ({ns}) araç listesi döndürmedi: {}", truncate_utf8_chars(&v.to_string(), 300)))?;
            mcp_client::compact_mcp_tools(raw)
        }
        Target::Stdio(program, args) => {
            let owned = ns.to_string();
            tokio::task::spawn_blocking(move || {
                let refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
                mcp_client::list_tools_pooled(&owned, &program, &refs)
            })
            .await
            .map_err(|e| format!("MCP görev hatası: {e}"))?
            .map_err(|e| format!("MCP ({ns}) liste hatası: {e}"))?
        }
    };
    tool_catalog::index_mcp_tools(&state.paths.arac_index_db, ns, &tools);
    Ok(tools)
}

/// `list_mcp`: sunucu verilmezse etkin sunucu adları, verilirse araç imzaları.
pub(super) async fn list(state: &AppState, server: &str) -> Result<String, String> {
    if server.is_empty() {
        let mut names: Vec<String> = load_mcps(state)
            .iter()
            .filter(|m| mcp_is_enabled(m))
            .filter_map(|m| m.get("name").and_then(|v| v.as_str()).map(String::from))
            .collect();
        names.push("unity".to_string());
        return Ok(format!("MCP sunucuları: {}\nAraçları görmek için server ver.", names.join(", ")));
    }
    let tools = fetch_tools(state, server).await?;
    Ok(tool_catalog::format_mcp_tool_list(server, &tools))
}

/// HTTP uçlarından gelen çağrılar için izin matrisi (`permission_mode`).
pub(super) fn check_http_permission(state: &AppState, mode: McpPermissionMode, ns: &str, tool: &str) -> Result<(), String> {
    resolve_target(state, ns)?; // kapalı ya da tanımsız sunucunun hatası izin hatasından önce gelir
    if requires_user_approval(mode, tool, false) {
        return Err(format!("ONAY GEREKLİ: '{ns}.{tool}' aracı izin matrisi gereği HTTP ucundan çalıştırılamaz."));
    }
    Ok(())
}

/// Dış MCP aracını çalıştırır; `_` ile başlayan alanlar sunucuya iletilmez.
pub(super) async fn invoke(
    state: &AppState,
    ns: &str,
    tool: &str,
    args: &Value,
) -> Result<Value, String> {
    let target = resolve_target(state, ns)?;
    let mut args = args.clone();
    if let Some(obj) = args.as_object_mut() {
        obj.retain(|k, _| !k.starts_with('_'));
    }
    let result = match target {
        Target::Unity => return unity_bridge::call_unity_mcp(&state.http, tool, &args).await,
        Target::Http(url) => {
            let rpc = json!({
                "jsonrpc": "2.0", "id": 1, "method": "tools/call",
                "params": { "name": tool, "arguments": args }
            });
            let v = post_mcp_json_bounded(&state.http, &url, &rpc, 30, ns).await?;
            if let Some(err) = v.get("error") {
                return Err(err.to_string());
            }
            v.get("result").cloned().unwrap_or(v)
        }
        Target::Stdio(program, argv) => {
            let (ns_owned, tool_owned) = (ns.to_string(), tool.to_string());
            tokio::task::spawn_blocking(move || {
                let refs: Vec<&str> = argv.iter().map(|s| s.as_str()).collect();
                mcp_client::call_tool_pooled(&ns_owned, &program, &refs, &tool_owned, args)
            })
            .await
            .map_err(|e| format!("MCP görev hatası: {e}"))??
        }
    };
    if result.get("isError").and_then(|v| v.as_bool()) == Some(true) {
        return Err(result_text(&result));
    }
    Ok(result)
}

/// Sunucunun araçlarını bu çalıştırmada ilk kullanımda bir kez listeler (bağlantıyı ısıtır, arama indeksini tazeler).
async fn refresh_once(state: &AppState, ns: &str) -> Result<(), String> {
    static DONE: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    let done = DONE.get_or_init(Default::default);
    let key = ns.to_ascii_lowercase();
    if !done.lock().unwrap_or_else(|e| e.into_inner()).contains(&key) {
        fetch_tools(state, ns).await?;
        done.lock().unwrap_or_else(|e| e.into_inner()).insert(key);
    }
    Ok(())
}

/// Ajanın MCP çağrısı; hatada doğru çağrı biçimini ekler.
pub(super) async fn call(state: &Arc<AppState>, ns: &str, tool: &str, args: &Value) -> Result<Value, String> {
    if permission_mode(state, ns).is_none() {
        // Minus'un kendi ad alanları ve tanınmayan sunucular.
        return dispatch_universal_tool(state, ns, tool, args).await;
    }
    if !ns.eq_ignore_ascii_case("unity") {
        refresh_once(state, ns).await?;
    }
    invoke(state, ns, tool, args)
        .await
        .map_err(|e| format!("{e}{}", tool_catalog::mcp_usage_hint(&state.paths.arac_index_db, ns, tool)))
}

/// MCP yanıtındaki metin parçalarını düz metin yapar; metin dışı içerik varsa JSON'a düşer.
pub(super) fn result_text(v: &Value) -> String {
    if let Some(parts) = v.get("content").and_then(|c| c.as_array())
        && !parts.is_empty()
        && parts.iter().all(|p| p.get("text").is_some_and(|t| t.is_string()))
    {
        return parts.iter().filter_map(|p| p["text"].as_str()).collect::<Vec<_>>().join("\n");
    }
    if let (Some(t), Some(1)) = (v.get("text").and_then(|t| t.as_str()), v.as_object().map(|o| o.len())) {
        return t.to_string();
    }
    serde_json::to_string_pretty(v).unwrap_or_default()
}

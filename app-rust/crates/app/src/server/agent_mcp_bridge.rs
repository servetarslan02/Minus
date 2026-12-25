use super::*;
pub(super) fn call_terminator_mcp_persistent(
    root: &std::path::Path,
    tool: &str,
    args: &Value,
) -> String {
    static TERM_CLIENT: std::sync::OnceLock<Mutex<Option<mcp_client::McpClient>>> =
        std::sync::OnceLock::new();
    let lock = TERM_CLIENT.get_or_init(|| Mutex::new(None));
    let mut guard = lock.lock().unwrap_or_else(|e| {
        let mut g = e.into_inner();
        *g = None;
        g
    });

    if guard.is_none() {
        let exe_path = root
            .join("tools")
            .join("terminator")
            .join("terminator-mcp-agent.exe");
        if !exe_path.is_file() {
            return format!(
                "Hata: Terminator MCP kurulu değil ({}).",
                exe_path.display()
            );
        }
        let exe_s = exe_path.to_string_lossy().to_string();
        match mcp_client::McpClient::spawn("terminator", &exe_s, &[]) {
            Ok(client) => {
                *guard = Some(client);
            }
            Err(e) => return format!("Terminator MCP başlatma hatası: {e}"),
        }
    }

    let Some(client) = guard.as_mut() else {
        return "Hata: Terminator MCP istemcisi başlatılamadı.".to_string();
    };
    match client.call_tool(tool, args.clone()) {
        Ok(val) => {
            let text = if let Some(arr) = val.get("content").and_then(|v| v.as_array()) {
                arr.iter()
                    .filter_map(|item| {
                        item.get("text")
                            .and_then(|t| t.as_str())
                            .map(|s| s.to_string())
                            .or_else(|| {
                                item.get("type")
                                    .and_then(|t| t.as_str())
                                    .map(|ty| format!("[{ty} içerik döndü]"))
                            })
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            } else {
                serde_json::to_string_pretty(&val).unwrap_or_default()
            };
            truncate_utf8_chars(&text, 14000)
        }
        Err(e) => {
            *guard = None;
            format!("Terminator aracı hatası ({tool}): {e}")
        }
    }
}

pub(super) fn call_sculta_mcp_persistent(
    root: &std::path::Path,
    tool: &str,
    args: &Value,
) -> String {
    static SCULTA_CLIENT: std::sync::OnceLock<Mutex<Option<mcp_client::McpClient>>> =
        std::sync::OnceLock::new();
    let lock = SCULTA_CLIENT.get_or_init(|| Mutex::new(None));
    let mut guard = lock.lock().unwrap_or_else(|e| {
        let mut g = e.into_inner();
        *g = None;
        g
    });

    if guard.is_none() {
        let cli_mjs = root
            .join("araclar")
            .join("npm")
            .join("node_modules")
            .join("sculta-3d")
            .join("bin")
            .join("sculta-mcp.mjs");
        if !cli_mjs.is_file() {
            return format!("Hata: sculta-3d kurulu değil ({}).", cli_mjs.display());
        }
        let cli_s = cli_mjs.to_string_lossy().to_string();
        let node_bin = find_node_exe();
        match mcp_client::McpClient::spawn("sculta", &node_bin, &[cli_s.as_str()]) {
            Ok(client) => {
                *guard = Some(client);
            }
            Err(e) => return format!("Sculta MCP başlatma hatası: {e}"),
        }
    }

    let Some(client) = guard.as_mut() else {
        return "Hata: MCP istemcisi başlatılamadı.".to_string();
    };
    match client.call_tool(tool, args.clone()) {
        Ok(val) => {
            let text = if let Some(arr) = val.get("content").and_then(|v| v.as_array()) {
                arr.iter()
                    .filter_map(|item| {
                        item.get("text")
                            .and_then(|t| t.as_str())
                            .map(|s| s.to_string())
                            .or_else(|| {
                                item.get("type")
                                    .and_then(|t| t.as_str())
                                    .map(|ty| format!("[{ty} içerik döndü]"))
                            })
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            } else {
                serde_json::to_string_pretty(&val).unwrap_or_default()
            };
            truncate_utf8_chars(&text, 14000)
        }
        Err(e) => {
            *guard = None;
            format!("Sculta aracı hatası ({tool}): {e}")
        }
    }
}

pub(super) fn call_playwright_mcp_persistent(
    supervisor: &Arc<ProcessSupervisor>,
    root: &std::path::Path,
    data_dir: &std::path::Path,
    tool: &str,
    args: &Value,
) -> String {
    static PW_CLIENT: std::sync::OnceLock<Mutex<Option<mcp_client::McpClient>>> =
        std::sync::OnceLock::new();
    let lock = PW_CLIENT.get_or_init(|| Mutex::new(None));
    let mut guard = lock.lock().unwrap_or_else(|e| {
        let mut g = e.into_inner();
        *g = None;
        g
    });

    // Tek oturumlu headless CDP (:9222) garanti et — ayrı masaüstü Chrome penceresi açma!
    if !port_open(9222) {
        let profile_dir = data_dir.join("veri").join("cdp-profile");
        let _ = minus_browser::launch_cdp_browser(supervisor, &profile_dir, 9222);
        for _ in 0..20 {
            if port_open(9222) {
                break;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }
    crate::v4::extras::record_live_browser_action(tool, args);

    if guard.is_none() {
        let cli_js = root
            .join("araclar")
            .join("npm")
            .join("node_modules")
            .join("@playwright")
            .join("mcp")
            .join("cli.js");
        if !cli_js.is_file() {
            return format!(
                "Hata: Playwright MCP kurulu değil ({}).",
                cli_js.display()
            );
        }
        let out_dir = data_dir.join("veri").join("tarayici");
        let _ = fs::create_dir_all(&out_dir);
        let cli_s = cli_js.to_string_lossy().to_string();
        let out_s = out_dir.to_string_lossy().to_string();
        let cfg_path = data_dir.join("tarayici-ayar.json");
        let cfg_s = cfg_path.to_string_lossy().to_string();
        let mut pw_args: Vec<&str> = vec![
            cli_s.as_str(),
            "--cdp-endpoint",
            "http://127.0.0.1:9222",
            "--output-dir",
            out_s.as_str(),
        ];
        if cfg_path.is_file() {
            pw_args.push("--config");
            pw_args.push(cfg_s.as_str());
        }
        let node_bin = find_node_exe();
        match mcp_client::McpClient::spawn("playwright", &node_bin, &pw_args) {
            Ok(client) => {
                *guard = Some(client);
            }
            Err(e) => return format!("Playwright MCP başlatma hatası: {e}"),
        }
    }

    let Some(client) = guard.as_mut() else {
        return "Hata: MCP istemcisi başlatılamadı.".to_string();
    };
    let res = client.call_tool(tool, args.clone());
    match res {
        Ok(val) => {
            if tool == "browser_close" {
                *guard = None;
            }
            let text = if let Some(arr) = val.get("content").and_then(|v| v.as_array()) {
                arr.iter()
                    .filter_map(|item| {
                        item.get("text")
                            .and_then(|t| t.as_str())
                            .map(|s| s.to_string())
                            .or_else(|| {
                                item.get("type")
                                    .and_then(|t| t.as_str())
                                    .map(|ty| format!("[{ty} içerik döndü]"))
                            })
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            } else {
                serde_json::to_string_pretty(&val).unwrap_or_default()
            };
            truncate_utf8_chars(&text, 14000)
        }
        Err(e) => {
            *guard = None;
            format!("Playwright aracı hatası ({tool}): {e}")
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct ToolExecResult {
    pub(super) stdout: String,
    pub(super) stderr: String,
    pub(super) exit_code: Option<i32>,
    pub(super) is_error: bool,
    pub(super) duration_ms: u64,
    pub(super) combined: String,
    pub(super) cached: bool,
}

impl ToolExecResult {
    pub(super) fn error_only(msg: String, duration_ms: u64) -> Self {
        Self {
            stdout: String::new(),
            stderr: msg.clone(),
            exit_code: Some(1),
            is_error: true,
            duration_ms,
            combined: msg,
            cached: false,
        }
    }

    pub(super) fn from_cached_text(txt: String, duration_ms: u64) -> Self {
        let mut r = Self::from_text(txt, duration_ms);
        r.cached = true;
        r
    }

    pub(super) fn from_text(txt: String, duration_ms: u64) -> Self {
        let trimmed = txt.trim_start();
        let is_err = trimmed.starts_with("Hata:")
            || trimmed.starts_with("Okuma hatası")
            || trimmed.starts_with("Yazma hatası")
            || trimmed.starts_with("Güvenlik engeli")
            || trimmed.starts_with("Bağlantı hatası")
            || trimmed.starts_with("Sayfa okuma hatası")
            || trimmed.starts_with("Unity MCP hatası")
            || trimmed.starts_with("Çalıştırma hatası");
        Self {
            stdout: if is_err { String::new() } else { txt.clone() },
            stderr: if is_err { txt.clone() } else { String::new() },
            exit_code: Some(if is_err { 1 } else { 0 }),
            is_error: is_err,
            duration_ms,
            combined: txt,
            cached: false,
        }
    }
}


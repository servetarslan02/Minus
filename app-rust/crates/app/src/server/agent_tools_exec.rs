use super::*;
pub(super) fn execute_agent_tool(state: &AppState, name: &str, args: &Value) -> ToolExecResult {
    let started = std::time::Instant::now();
    if name == "powershell" || name == "shell" {
        let cmd_str = args
            .get("command")
            .or_else(|| args.get("cmd"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim();
        if cmd_str.is_empty() {
            return ToolExecResult::error_only("Hata: command boş".to_string(), started.elapsed().as_millis() as u64);
        }
        if let Err(reason) = guard::check_command(cmd_str) {
            return ToolExecResult::error_only(format!("Güvenlik engeli: {reason}"), started.elapsed().as_millis() as u64);
        }
        if let Err(reason) = crate::v4::system::global_self_kill_guard()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .check_shell_command(cmd_str)
        {
            return ToolExecResult::error_only(format!("Güvenlik engeli: {reason}"), started.elapsed().as_millis() as u64);
        }
        if let Err(reason) = state.supervisor.check_shell_command(cmd_str) {
            return ToolExecResult::error_only(format!("Güvenlik engeli: {reason}"), started.elapsed().as_millis() as u64);
        }
        let cwd = args
            .get("cwd")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| state.paths.root.clone());
        let full_cmd = format!("[Console]::OutputEncoding=[Text.Encoding]::UTF8; $OutputEncoding=[Text.Encoding]::UTF8; {cmd_str}");
        let mut cmd = Command::new("powershell.exe");
        cmd.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &full_cmd])
            .current_dir(&cwd);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }
        return match cmd.output() {
            Ok(out) => {
                let duration_ms = started.elapsed().as_millis() as u64;
                let exit_code = out.status.code();
                let stdout_raw = String::from_utf8_lossy(&out.stdout).trim_end().to_string();
                let stderr_raw = hooks::strip_ps_error_noise(String::from_utf8_lossy(&out.stderr).trim_end());
                let is_error = exit_code.unwrap_or(-1) != 0 || !stderr_raw.trim().is_empty();
                let mut combined = String::new();
                if !stdout_raw.trim().is_empty() {
                    combined.push_str(&stdout_raw);
                }
                if !stderr_raw.trim().is_empty() {
                    if !combined.is_empty() {
                        combined.push_str("\n[STDERR]\n");
                    }
                    combined.push_str(&stderr_raw);
                }
                if combined.is_empty() {
                    combined = format!("(exit code: {})", exit_code.unwrap_or(-1));
                }
                ToolExecResult {
                    stdout: trim_head_tail(&stdout_raw, 12000),
                    stderr: trim_head_tail(&stderr_raw, 6000),
                    exit_code,
                    is_error,
                    duration_ms,
                    combined: trim_head_tail(&combined, 12000),
                    cached: false,
                }
            }
            Err(e) => ToolExecResult::error_only(format!("Çalıştırma hatası: {e}"), started.elapsed().as_millis() as u64),
        };
    }
    let txt = execute_agent_tool_inner(state, name, args);
    ToolExecResult::from_text(txt, started.elapsed().as_millis() as u64)
}

pub(super) fn execute_agent_tool_inner(state: &AppState, name: &str, args: &Value) -> String {
    if let Some(res) = try_exec_bg_job_tool(state, name, args) { return res; }
    if let Some(res) = try_exec_fs_tool(state, name, args) { return res; }
    if let Some(res) = try_exec_memory_tool(state, name, args) { return res; }
    match name {
        "tarayici_ac" => {
            let url = args.get("url").and_then(|v| v.as_str()).unwrap_or("").trim();
            if !(url.starts_with("http://") || url.starts_with("https://")) {
                return "Hata: Geçerli bir http:// veya https:// URL gerekli.".to_string();
            }
            crate::v4::extras::record_live_browser_action("tarayici_ac", &json!({ "url": url }));
            if crate::window::send_window_cmd(crate::window::WindowCmd::BrowserNavigate(url.to_string())) {
                return format!("Canlı gömülü tarayıcıda açıldı: {url}");
            }
            let mut cmd = Command::new("cmd.exe");
            cmd.args(["/C", "start", "", url]);
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                cmd.creation_flags(0x0800_0000);
            }
            match cmd.spawn() {
                Ok(_) => format!("Tarayıcıda açıldı: {url}"),
                Err(e) => format!("Tarayıcı açma hatası: {e}"),
            }
        }
        "tarayici_kontrol" => {
            let tool = args.get("tool").and_then(|v| v.as_str()).unwrap_or("").trim();
            if tool.is_empty() {
                return "Hata: tool adı gerekli (ör. browser_navigate, browser_snapshot).".to_string();
            }
            let t_args = args.get("args").cloned().unwrap_or_else(|| json!({}));
            call_playwright_mcp_persistent(&state.supervisor, &state.paths.root, &state.paths.data_dir, tool, &t_args)
        }
        "sculta_cagir" => {
            let tool = args.get("tool").and_then(|v| v.as_str()).unwrap_or("").trim();
            if tool.is_empty() {
                return "Hata: tool adı gerekli (eval, inspect, tx, export).".to_string();
            }
            let t_args = args.get("args").cloned().unwrap_or_else(|| json!({}));
            call_sculta_mcp_persistent(&state.paths.root, tool, &t_args)
        }
        "masaustu_kontrol" => {
            let tool = args.get("tool").and_then(|v| v.as_str()).unwrap_or("").trim();
            if tool.is_empty() {
                return "Hata: tool adı gerekli (ör. get_applications_and_windows_list, get_window_tree, click_element, type_into_element).".to_string();
            }
            let t_args = args.get("args").cloned().unwrap_or_else(|| json!({}));
            call_terminator_mcp_persistent(&state.paths.root, tool, &t_args)
        }
        "ekran_ayar" => {
            "Devre dışı: Eski ekran aracı çift başlılığı önlemek için kapatıldı. Tüm Windows masaüstü ve ekran işlemleri için doğrudan masaustu_kontrol (Terminator MCP) kullan.".to_string()
        }
        other => match dispatch_builtin_tool(
            &state.paths.root,
            &state.paths.arac_index_db,
            &state.paths.skills_dir,
            other,
            args,
        ) {
            Ok(v) => truncate_utf8_chars(&serde_json::to_string_pretty(&v).unwrap_or_default(), 10000),
            Err(e) => format!("Araç hatası ({other}): {e}"),
        },
    }
}


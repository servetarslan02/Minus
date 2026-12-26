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
            if tool == "parallel_fetch" {
                let urls: Vec<String> = t_args
                    .get("urls")
                    .and_then(|v| v.as_array())
                    .map(|arr| arr.iter().filter_map(|x| x.as_str().map(String::from)).collect())
                    .unwrap_or_default();
                if urls.is_empty() {
                    return "Hata: parallel_fetch için 'urls' dizisi gerekli.".to_string();
                }
                let http = state.http.clone();
                let pages = tokio::task::block_in_place(|| {
                    tokio::runtime::Handle::current()
                        .block_on(crate::v4::extras::parallel_fetch_pages(&http, &urls))
                });
                return truncate_utf8_chars(
                    &serde_json::to_string_pretty(&json!({ "ok": true, "pages": pages })).unwrap_or_default(),
                    12000,
                );
            }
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
        "proje_analiz" => {
            let target = args
                .get("path")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
                .map(std::path::PathBuf::from)
                .unwrap_or_else(|| state.paths.root.clone());
            let v = minus_tools::project_intel::analyze_project(&target);
            truncate_utf8_chars(&serde_json::to_string_pretty(&v).unwrap_or_default(), 10000)
        }
        "ast_ara" => {
            let pat = args.get("pattern").and_then(|v| v.as_str()).unwrap_or("");
            let lang = args.get("lang").and_then(|v| v.as_str()).unwrap_or("");
            let target = args
                .get("path")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
                .map(std::path::PathBuf::from);
            let lim = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(25) as usize;
            match minus_tools::project_intel::run_ast_grep(
                &state.paths.root,
                pat,
                lang,
                target.as_deref(),
                lim,
            ) {
                Ok(v) => truncate_utf8_chars(&serde_json::to_string_pretty(&v).unwrap_or_default(), 10000),
                Err(e) => format!("AST arama hatası: {e}"),
            }
        }
        "beceri_olustur" => {
            let raw_name = args.get("ad").or_else(|| args.get("name")).and_then(|v| v.as_str()).unwrap_or("").trim();
            let desc = args.get("aciklama").or_else(|| args.get("description")).and_then(|v| v.as_str()).unwrap_or("").trim();
            let body = args.get("icerik").or_else(|| args.get("content")).and_then(|v| v.as_str()).unwrap_or("").trim();
            let slug: String = raw_name
                .to_lowercase()
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '-' })
                .collect::<String>()
                .trim_matches('-')
                .to_string();
            if slug.is_empty() || body.is_empty() {
                return "Hata: beceri_olustur için 'ad' ve 'icerik' gerekli.".to_string();
            }
            let dir = state.paths.skills_dir.join(&slug);
            let _ = fs::create_dir_all(&dir);
            let md_path = dir.join("SKILL.md");
            let next_ver = if let Ok(existing) = fs::read_to_string(&md_path) {
                let mut cur_minor = 0u32;
                for line in existing.lines() {
                    if let Some(rest) = line.trim().strip_prefix("version:") {
                        let v_str = rest.trim().trim_matches('"').trim_matches('\'');
                        if let Some((_, m)) = v_str.split_once('.') {
                            cur_minor = m.parse::<u32>().unwrap_or(0);
                        }
                    }
                }
                format!("1.{}", cur_minor + 1)
            } else {
                "1.0".to_string()
            };
            let full_md = if body.starts_with("---") {
                body.to_string()
            } else {
                format!(
                    "---\nname: {slug}\ndescription: {}\nmetadata:\n  version: \"{next_ver}\"\n---\n\n{body}\n",
                    if desc.is_empty() { &slug } else { desc }
                )
            };
            match fs::write(&md_path, full_md) {
                Ok(()) => json!({ "ok": true, "skill": slug, "version": next_ver, "path": md_path.display().to_string() }).to_string(),
                Err(e) => format!("Beceri yazma hatası: {e}"),
            }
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


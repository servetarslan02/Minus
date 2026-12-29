use super::*;
pub(super) fn execute_agent_tool(state: &AppState, name: &str, args: &Value) -> ToolExecResult {
    execute_agent_tool_impl(None, Some(state), None, name, args)
}

pub(super) fn execute_agent_tool_with_ctx(
    state_arc: &Arc<AppState>,
    sid: Option<&str>,
    name: &str,
    args: &Value,
) -> ToolExecResult {
    execute_agent_tool_impl(Some(state_arc), Some(state_arc.as_ref()), sid, name, args)
}

fn execute_agent_tool_impl(
    state_arc: Option<&Arc<AppState>>,
    state_ref: Option<&AppState>,
    sid: Option<&str>,
    name: &str,
    args: &Value,
) -> ToolExecResult {
    let state = match state_arc.map(|a| a.as_ref()).or(state_ref) {
        Some(s) => s,
        None => return ToolExecResult::error_only("AppState eksik".to_string(), 0),
    };
    let started = std::time::Instant::now();
    let name = minus_tools::canonical_tool_name(name);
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
        let timeout_secs = args
            .get("timeout_secs")
            .and_then(|v| v.as_u64())
            .unwrap_or(60)
            .clamp(1, 60);
        let full_cmd = format!("[Console]::OutputEncoding=[Text.Encoding]::UTF8; $OutputEncoding=[Text.Encoding]::UTF8; {cmd_str}");
        let mut cmd = Command::new("powershell.exe");
        cmd.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &full_cmd])
            .current_dir(&cwd)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        if let Some(s) = sid.filter(|v| !v.trim().is_empty()) {
            cmd.env("MINUS_SESSION_ID", s);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }
        let started_ms = now_ms();
        return match cmd.spawn() {
            Ok(mut child) => {
                let _ = minus_core::assign_child_to_global_job(&child);
                use std::io::Read;
                let shared_out = Arc::new(Mutex::new(String::new()));
                let stdout_buf = Arc::new(Mutex::new(String::new()));
                let stderr_buf = Arc::new(Mutex::new(String::new()));
                let out_pipe = child.stdout.take();
                let err_pipe = child.stderr.take();
                let out_handle = out_pipe.map(|mut r| {
                    let s_all = shared_out.clone();
                    let s_out = stdout_buf.clone();
                    std::thread::spawn(move || {
                        let mut buf = [0u8; 4096];
                        while let Ok(n) = r.read(&mut buf) {
                            if n == 0 { break; }
                            let txt = String::from_utf8_lossy(&buf[..n]).to_string();
                            bg_jobs::append_shared_output(&s_all, &txt);
                            bg_jobs::append_shared_output(&s_out, &txt);
                        }
                    })
                });
                let err_handle = err_pipe.map(|mut r| {
                    let s_all = shared_out.clone();
                    let s_err = stderr_buf.clone();
                    std::thread::spawn(move || {
                        let mut buf = [0u8; 4096];
                        let mut first = true;
                        while let Ok(n) = r.read(&mut buf) {
                            if n == 0 { break; }
                            let raw = String::from_utf8_lossy(&buf[..n]);
                            let cleaned = hooks::strip_ps_error_noise(&raw);
                            if !cleaned.trim().is_empty() {
                                if first {
                                    bg_jobs::append_shared_output(&s_all, "\n[STDERR]\n");
                                    first = false;
                                }
                                bg_jobs::append_shared_output(&s_all, &cleaned);
                                bg_jobs::append_shared_output(&s_err, &cleaned);
                            }
                        }
                    })
                });

                let deadline = started + std::time::Duration::from_secs(timeout_secs);
                let mut exited_code: Option<Option<i32>> = None;
                while std::time::Instant::now() < deadline {
                    if let Ok(Some(st)) = child.try_wait() {
                        exited_code = Some(st.code());
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(80));
                }

                if let Some(exit_code) = exited_code {
                    let drain_deadline = std::time::Instant::now() + std::time::Duration::from_millis(400);
                    while std::time::Instant::now() < drain_deadline {
                        let out_done = out_handle.as_ref().map(|h| h.is_finished()).unwrap_or(true);
                        let err_done = err_handle.as_ref().map(|h| h.is_finished()).unwrap_or(true);
                        if out_done && err_done {
                            break;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(20));
                    }
                    if let Some(h) = out_handle && h.is_finished() { let _ = h.join(); }
                    if let Some(h) = err_handle && h.is_finished() { let _ = h.join(); }
                    let duration_ms = started.elapsed().as_millis() as u64;
                    let stdout_raw = stdout_buf.lock().unwrap_or_else(|e| e.into_inner()).trim_end().to_string();
                    let stderr_raw = stderr_buf.lock().unwrap_or_else(|e| e.into_inner()).trim_end().to_string();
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
                } else {
                    let (job_id, pid) = bg_jobs::promote_child_to_bg_job(
                        state_arc,
                        sid,
                        cmd_str,
                        &cwd,
                        child,
                        shared_out.clone(),
                        started_ms,
                    );
                    let partial = shared_out.lock().unwrap_or_else(|e| e.into_inner()).trim_end().to_string();
                    let msg = if partial.is_empty() {
                        format!("Komut {} sn sınırını aştığı için iptal edilmeden arka plan işine ({}) dönüştürüldü (PID: {}). İş bitince sonuç kendiliğinden bildirilecektir.", timeout_secs, job_id, pid)
                    } else {
                        format!("Komut {} sn sınırını aştığı için iptal edilmeden arka plan işine ({}) dönüştürüldü (PID: {}). İş bitince sonuç kendiliğinden bildirilecektir.\nŞu ana kadarki çıktı:\n{}", timeout_secs, job_id, pid, trim_head_tail(&partial, 4000))
                    };
                    ToolExecResult::from_text(msg, started.elapsed().as_millis() as u64)
                }
            }
            Err(e) => ToolExecResult::error_only(format!("Çalıştırma hatası: {e}"), started.elapsed().as_millis() as u64),
        };
    }
    if let Some(res) = bg_jobs::try_exec_bg_job_tool_with_ctx(state_arc, Some(state), sid, name, args) {
        return ToolExecResult::from_text(res, started.elapsed().as_millis() as u64);
    }
    if let Some(res) = try_exec_fs_tool_with_sid(state, sid, name, args) {
        return ToolExecResult::from_text(res, started.elapsed().as_millis() as u64);
    }
    let txt = execute_agent_tool_inner(state, name, args);
    ToolExecResult::from_text(txt, started.elapsed().as_millis() as u64)
}

pub(super) fn execute_agent_tool_inner(state: &AppState, name: &str, args: &Value) -> String {
    let name = minus_tools::canonical_tool_name(name);
    if let Some(res) = try_exec_bg_job_tool(state, name, args) { return res; }
    if let Some(res) = try_exec_fs_tool(state, name, args) { return res; }
    if let Some(res) = try_exec_memory_tool(state, name, args) { return res; }
    match name {
        "open_browser" => {
            let raw_url = args
                .get("url")
                .or_else(|| args.get("path"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            if raw_url.is_empty() {
                return "Hata: Geçerli bir http(s) URL veya yerel medya/3B/PDF dosya yolu gerekli.".to_string();
            }
            let target_url = if raw_url.starts_with("http://") || raw_url.starts_with("https://") {
                raw_url.to_string()
            } else {
                let low = raw_url.to_ascii_lowercase();
                if low.starts_with("javascript:") || low.starts_with("vbscript:") || low.starts_with("data:") {
                    return "Hata: Geçerli bir http:// veya https:// URL ya da desteklenen yerel medya dosyası gerekli.".to_string();
                }
                let cleaned = raw_url.strip_prefix("file:").map(|s| s.trim_start_matches('/')).unwrap_or(raw_url);
                let ext = std::path::Path::new(cleaned)
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|s| s.to_ascii_lowercase())
                    .unwrap_or_default();
                let is_supported_media = matches!(
                    ext.as_str(),
                    "glb" | "gltf" | "fbx" | "obj" | "stl"
                        | "wav" | "mp3" | "ogg" | "m4a" | "flac"
                        | "mp4" | "webm" | "pdf" | "csv" | "json"
                        | "png" | "jpg" | "jpeg" | "webp" | "gif" | "svg" | "bmp" | "ico"
                );
                if !is_supported_media {
                    return "Hata: Geçerli bir http:// veya https:// URL ya da desteklenen medya/3B/PDF dosyası gerekli.".to_string();
                }
                let mut encoded = String::with_capacity(cleaned.len() * 2);
                for b in cleaned.as_bytes() {
                    if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
                        encoded.push(*b as char);
                    } else {
                        encoded.push_str(&format!("%{:02X}", b));
                    }
                }
                format!("http://127.0.0.1:{}/?media_viewer={}", state.paths.web_port, encoded)
            };
            crate::v4::extras::record_live_browser_action("open_browser", &json!({ "url": target_url }));
            if crate::window::send_window_cmd(crate::window::WindowCmd::BrowserNavigate(target_url.clone())) {
                return format!("Canlı gömülü tarayıcıda açıldı: {target_url}");
            }
            let mut cmd = Command::new("cmd.exe");
            cmd.args(["/C", "start", "", &target_url]);
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                cmd.creation_flags(0x0800_0000);
            }
            match cmd.spawn() {
                Ok(_) => format!("Tarayıcıda açıldı: {target_url}"),
                Err(e) => format!("Tarayıcı açma hatası: {e}"),
            }
        }
        "browser_control" => {
            let tool = args.get("tool").and_then(|v| v.as_str()).unwrap_or("").trim();
            if tool.is_empty() {
                return "Hata: tool adı gerekli (ör. browser_navigate, browser_snapshot).".to_string();
            }
            let mut t_args = args.get("args").cloned().unwrap_or_else(|| json!({}));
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
            // Playwright MCP güvenlik gereği `file://` protokolünü engeller; güvenli yerel medya yollarını
            // Minus'un yerel medya görüntüleyicisine (http://127.0.0.1:<port>/?media_viewer=...) çevir.
            if matches!(tool, "browser_navigate" | "navigate")
                && let Some(raw_url) = t_args.get("url").and_then(|v| v.as_str()).map(str::to_string) {
                    let trimmed = raw_url.trim();
                    let local_candidate = if let Some(rest) = trimmed
                        .strip_prefix("file:///")
                        .or_else(|| trimmed.strip_prefix("FILE:///"))
                    {
                        Some(percent_encoding::percent_decode_str(rest).decode_utf8_lossy().replace('/', "\\"))
                    } else if let Some(rest) = trimmed
                        .strip_prefix("file://")
                        .or_else(|| trimmed.strip_prefix("FILE://"))
                    {
                        Some(percent_encoding::percent_decode_str(rest).decode_utf8_lossy().replace('/', "\\"))
                    } else if trimmed.len() > 2 && trimmed.as_bytes()[1] == b':' {
                        Some(trimmed.replace('/', "\\"))
                    } else {
                        None
                    };
                    if let Some(local_path) = local_candidate {
                        let pb = std::path::PathBuf::from(&local_path);
                        let ext = pb
                            .extension()
                            .and_then(|e| e.to_str())
                            .map(|s| s.to_ascii_lowercase())
                            .unwrap_or_default();
                        let is_supported = matches!(
                            ext.as_str(),
                            "png" | "jpg" | "jpeg" | "webp" | "gif" | "svg" | "bmp" | "ico"
                                | "pdf" | "mp4" | "webm" | "wav" | "mp3" | "ogg" | "glb" | "gltf"
                        );
                        if is_supported && !is_protected_windows_path(&pb) && pb.is_file() {
                            let encoded = percent_encoding::utf8_percent_encode(
                                &local_path,
                                percent_encoding::NON_ALPHANUMERIC,
                            )
                            .to_string();
                            let viewer_url = format!(
                                "http://127.0.0.1:{}/?media_viewer={}",
                                state.paths.web_port, encoded
                            );
                            if let Some(obj) = t_args.as_object_mut() {
                                obj.insert("url".to_string(), json!(viewer_url));
                            }
                        }
                    }
                }
            call_playwright_mcp_persistent(&state.supervisor, &state.paths.root, &state.paths.data_dir, tool, &t_args)
        }
        "call_sculta" => {
            let tool = args.get("tool").and_then(|v| v.as_str()).unwrap_or("").trim();
            if tool.is_empty() {
                return "Error: 'tool' name is required (eval, inspect, tx, export).".to_string();
            }
            let t_args = args.get("args").cloned().unwrap_or_else(|| json!({}));
            call_sculta_mcp_persistent(&state.paths.root, tool, &t_args)
        }
        "desktop_control" => {
            let tool = args.get("tool").and_then(|v| v.as_str()).unwrap_or("").trim();
            if tool.is_empty() {
                return "Error: 'tool' name is required (e.g. get_applications_and_windows_list, get_window_tree, click_element, type_into_element).".to_string();
            }
            let t_args = args.get("args").cloned().unwrap_or_else(|| json!({}));
            call_terminator_mcp_persistent(&state.paths.root, tool, &t_args)
        }
        "analyze_project" => {
            let target = args
                .get("path")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| {
                    let p = std::path::PathBuf::from(s);
                    if p.is_absolute() { p } else { state.paths.root.join(p) }
                })
                .unwrap_or_else(|| state.paths.root.clone());
            if is_protected_windows_path(&target) {
                return "Güvenlik engeli: Korumalı sistem veya sır dizini analiz edilemez.".to_string();
            }
            let v = minus_tools::project_intel::analyze_project(&target);
            truncate_utf8_chars(&serde_json::to_string_pretty(&v).unwrap_or_default(), 10000)
        }
        "ast_search" => {
            let pat = args.get("pattern").and_then(|v| v.as_str()).unwrap_or("");
            let lang = args.get("lang").and_then(|v| v.as_str()).unwrap_or("");
            let target = args
                .get("path")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| {
                    let p = std::path::PathBuf::from(s);
                    if p.is_absolute() { p } else { state.paths.root.join(p) }
                });
            if let Some(ref t) = target
                && is_protected_windows_path(t)
            {
                return "Güvenlik engeli: Korumalı sistem veya sır yolunda AST araması yapılamaz.".to_string();
            }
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
        "create_skill" => {
            let raw_name = args.get("name").or_else(|| args.get("ad")).and_then(|v| v.as_str()).unwrap_or("").trim();
            let desc = args.get("description").or_else(|| args.get("aciklama")).and_then(|v| v.as_str()).unwrap_or("").trim();
            let body = args.get("content").or_else(|| args.get("icerik")).and_then(|v| v.as_str()).unwrap_or("").trim();
            let slug: String = minus_memory::normalize_tr_lower(raw_name)
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' })
                .collect::<String>()
                .trim_matches(|c| c == '-' || c == '_')
                .chars()
                .take(64)
                .collect();
            if slug.is_empty() || !minus_memory::is_valid_skill_name(&slug) || body.is_empty() {
                return "Hata: beceri_olustur için geçerli 'ad' ve 'icerik' gerekli.".to_string();
            }
            let dir = state.paths.skills_dir.join(&slug);
            let md_path = dir.join("SKILL.md");
            let extract_ver = |src: &str| -> Option<(u32, u32)> {
                let trimmed = src.trim_start_matches('\u{feff}');
                let rest = trimmed.strip_prefix("---")?;
                let rest = rest.strip_prefix("\r\n").or_else(|| rest.strip_prefix('\n'))?;
                let end = rest.find("\n---").or_else(|| rest.find("\r\n---"))?;
                for line in rest[..end].lines() {
                    if let Some(v) = line.trim().strip_prefix("version:") {
                        let v_str = v.trim().trim_matches('"').trim_matches('\'');
                        if let Some((maj, min)) = v_str.split_once('.')
                            && let (Ok(maj_n), Ok(min_n)) = (maj.parse::<u32>(), min.parse::<u32>())
                        {
                            return Some((maj_n, min_n));
                        }
                    }
                }
                None
            };
            let next_ver = if let Ok(existing) = fs::read_to_string(&md_path) {
                let (maj, min) = extract_ver(&existing).unwrap_or((1, 0));
                format!("{maj}.{}", min.saturating_add(1))
            } else {
                "1.0".to_string()
            };
            let (full_md, effective_ver) = if body.starts_with("---") {
                let body_ver = extract_ver(body)
                    .map(|(maj, min)| format!("{maj}.{min}"))
                    .unwrap_or_else(|| next_ver.clone());
                (body.to_string(), body_ver)
            } else {
                let clean_desc = if desc.is_empty() {
                    slug.clone()
                } else {
                    desc.replace(['\r', '\n'], " ").trim().to_string()
                };
                let quoted_desc = serde_json::to_string(&clean_desc).unwrap_or_else(|_| format!("\"{slug}\""));
                (
                    format!(
                        "---\nname: {slug}\ndescription: {quoted_desc}\nmetadata:\n  version: \"{next_ver}\"\n---\n\n{body}\n"
                    ),
                    next_ver,
                )
            };
            match save_skill(&state.paths.skills_dir, &slug, &full_md) {
                Ok(()) => {
                    let index_synced = match minus_memory::upsert_skill_index(
                        &state.paths.arac_index_db,
                        &slug,
                        &md_path,
                        &full_md,
                    ) {
                        Ok(()) => true,
                        Err(e) => {
                            eprintln!("[minus] create_skill index hatası ({slug}): {e}");
                            false
                        }
                    };
                    let cache_db = tool_cache_db_path(state);
                    let _ = tool_cache::invalidate_ns(&cache_db, "api_skills");
                    json!({
                        "ok": true,
                        "skill": slug,
                        "version": effective_ver,
                        "index_synced": index_synced,
                        "path": md_path.display().to_string()
                    })
                    .to_string()
                }
                Err(e) => format!("Beceri yazma hatası: {e}"),
            }
        }
        "screen_config" => {
            "Disabled: Legacy screen tool is deprecated. Use desktop_control (Terminator MCP) for all Windows desktop and UI automation.".to_string()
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

#[cfg(test)]
mod create_skill_module13_tests {
    use super::*;

    #[test]
    fn create_skill_preserves_major_version_and_reports_frontmatter_version() {
        let tmp = std::env::temp_dir().join(format!("minus_m13_create_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(tmp.join("data").join("beceriler")).unwrap();
        let mut paths = AppPaths::from_env();
        paths.root = tmp.clone();
        paths.data_dir = tmp.join("data");
        paths.skills_dir = tmp.join("data").join("beceriler");
        paths.arac_index_db = tmp.join("data").join("arac-index.db");
        let state = AppState {
            paths,
            http: Client::new(),
            metrics_lock: Mutex::new(()),
            supervisor: ProcessSupervisor::new(),
            agent_proc: Mutex::new(None),
            llama_proc: Mutex::new(None),
            active_streams: Mutex::new(HashMap::new()),
            live_metrics: Mutex::new(LiveMetrics::default()),
        };

        // Mevcut 2.3 becerisi güncellendiğinde 2.4 olmalı (1.4'e düşmemeli)
        fs::create_dir_all(state.paths.skills_dir.join("ileri-rust")).unwrap();
        fs::write(
            state.paths.skills_dir.join("ileri-rust").join("SKILL.md"),
            "---\nname: ileri-rust\ndescription: \"Eski\"\nmetadata:\n  version: \"2.3\"\n---\n# Eski\n",
        )
        .unwrap();

        let out1 = execute_agent_tool(
            &state,
            "create_skill",
            &json!({"name": "İleri Rust", "description": "Güncel rehber", "content": "# Güncel"}),
        );
        let v1: Value = serde_json::from_str(&out1.stdout).expect("create_skill JSON dönmeli");
        assert_eq!(v1["ok"], json!(true));
        assert_eq!(v1["skill"], json!("ileri-rust"));
        assert_eq!(v1["version"], json!("2.4"), "Ana sürüm 2 korunmalı");

        // Açık frontmatter ile gelen sürüm yanıt JSON'u ile uyumlu olmalı
        let custom_md = "---\nname: ileri-rust\ndescription: \"Özel\"\nmetadata:\n  version: \"3.1\"\n---\n# Özel\n";
        let out2 = execute_agent_tool(
            &state,
            "create_skill",
            &json!({"name": "ileri-rust", "content": custom_md}),
        );
        let v2: Value = serde_json::from_str(&out2.stdout).expect("create_skill JSON dönmeli");
        assert_eq!(v2["version"], json!("3.1"), "Frontmatter sürümü doğru raporlanmalı");

        let _ = fs::remove_dir_all(&tmp);
    }
}


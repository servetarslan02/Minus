use super::*;
#[cfg(test)]
pub(super) fn execute_agent_tool(state: &AppState, name: &str, args: &Value) -> ToolExecResult {
    execute_agent_tool_impl(None, Some(state), None, name, args)
}

pub(super) fn execute_agent_tool_with_ctx(
    state_arc: &Arc<AppState>,
    sid: Option<&str>,
    name: &str,
    args: &Value,
) -> ToolExecResult {
    if let Some(error) = minus_agent::context::copied_mark_error(args) {
        return ToolExecResult::error_only(error, 0);
    }
    let run = || execute_agent_tool_impl(Some(state_arc), Some(state_arc.as_ref()), sid, name, args);
    match name {
        "powershell" | "shell" => match resolve_command_cwd(state_arc, sid, args) {
            Ok(cwd) => tools_fs::with_shell_history(state_arc, sid, &cwd, run),
            Err(_) => run(),
        },
        "schedule_task" => {
            let started = std::time::Instant::now();
            let text = tools_schedule::schedule_task(state_arc, args);
            ToolExecResult::from_text(text, started.elapsed().as_millis() as u64)
        }
        _ => run(),
    }
}

fn screen_caller(state: &AppState, sid: Option<&str>, args: &Value) -> Caller {
    Caller { chat: sid.unwrap_or_default().to_string(), model: args["_model"].as_str().unwrap_or_default().to_string(), data_dir: state.paths.data_dir.clone() }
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
        if let Some(error) = super::shell_host::too_long(cmd_str) {
            return ToolExecResult::error_only(error, started.elapsed().as_millis() as u64);
        }
        let cwd = match resolve_command_cwd(state, sid, args) {
            Ok(p) => p,
            Err(reason) => return ToolExecResult::error_only(reason, started.elapsed().as_millis() as u64),
        };
        let timeout_secs = args
            .get("timeout_secs")
            .and_then(|v| v.as_u64())
            .unwrap_or(60)
            .clamp(1, 60);
        let mut cmd = super::shell_host::command(cmd_str, &cwd, sid);
        let started_ms = now_ms();
        return match cmd.spawn() {
            Ok(mut child) => {
                let _ = minus_core::assign_shell_to_job(&child);
                use std::io::Read;
                let shared_out = Arc::new(Mutex::new(String::new()));
                let stdout_buf = Arc::new(Mutex::new(String::new()));
                let stderr_buf = Arc::new(Mutex::new(String::new()));
                let promoted = Arc::new(std::sync::atomic::AtomicBool::new(false));
                let out_pipe = child.stdout.take();
                let err_pipe = child.stderr.take();
                let out_handle = out_pipe.map(|mut r| {
                    let s_all = shared_out.clone();
                    let s_out = stdout_buf.clone();
                    let prom = promoted.clone();
                    std::thread::spawn(move || {
                        let mut buf = [0u8; 4096];
                        let mut pending = Vec::new();
                        loop {
                            match r.read(&mut buf) {
                                Ok(0) => {
                                    let tail = decode_ps_utf8_streaming(&mut pending, &[], true);
                                    if !tail.is_empty() {
                                        bg_jobs::append_shared_output(&s_all, &tail);
                                        if !prom.load(std::sync::atomic::Ordering::Relaxed) {
                                            bg_jobs::append_shared_output(&s_out, &tail);
                                        }
                                    }
                                    break;
                                }
                                Ok(n) => {
                                    let txt = decode_ps_utf8_streaming(&mut pending, &buf[..n], false);
                                    if !txt.is_empty() {
                                        bg_jobs::append_shared_output(&s_all, &txt);
                                        if !prom.load(std::sync::atomic::Ordering::Relaxed) {
                                            bg_jobs::append_shared_output(&s_out, &txt);
                                        }
                                    }
                                }
                                Err(_) => break,
                            }
                        }
                    })
                });
                let cmdlet_error = Arc::new(std::sync::atomic::AtomicBool::new(false));
                let err_handle = err_pipe.map(|mut r| {
                    let s_all = shared_out.clone();
                    let s_err = stderr_buf.clone();
                    let prom = promoted.clone();
                    let failed = cmdlet_error.clone();
                    std::thread::spawn(move || {
                        let mut buf = [0u8; 4096];
                        let mut pending = Vec::new();
                        let mut filter = hooks::PsErrorFilter::default();
                        let mut first = true;
                        while let Ok(n) = r.read(&mut buf) {
                            let raw = decode_ps_utf8_streaming(&mut pending, &buf[..n], n == 0);
                            let mut cleaned = filter.push(&raw);
                            if n == 0 {
                                cleaned.push_str(&filter.finish());
                            }
                            failed.store(filter.cmdlet_error, std::sync::atomic::Ordering::Relaxed);
                            // Baştaki boş satırlar tek başına [STDERR] başlığı açtırmaz.
                            if !cleaned.is_empty() && !(first && cleaned.trim().is_empty()) {
                                if first {
                                    bg_jobs::append_shared_output(&s_all, "\n[STDERR]\n");
                                    first = false;
                                }
                                bg_jobs::append_shared_output(&s_all, &cleaned);
                                if !prom.load(std::sync::atomic::Ordering::Relaxed) {
                                    bg_jobs::append_shared_output(&s_err, &cleaned);
                                }
                            }
                            if n == 0 {
                                break;
                            }
                        }
                    })
                });

                let task_id = args.get("_task_id").and_then(|v| v.as_str()).unwrap_or("");
                let deadline = started + std::time::Duration::from_secs(timeout_secs);
                let Ok(exited_code) = wait_for_command(&mut child, deadline, task_id) else {
                    let partial = trim_head_tail(shared_out.lock().unwrap_or_else(|e| e.into_inner()).trim_end(), 4000);
                    return ToolExecResult::error_only(
                        format!("Komut kullanıcı tarafından durduruldu; süreçleri kapatıldı.\n{partial}").trim_end().to_string(),
                        started.elapsed().as_millis() as u64,
                    );
                };

                if let Some(exit_code) = exited_code {
                    let _ = child.wait();
                    let drain_deadline = std::time::Instant::now() + std::time::Duration::from_millis(2000);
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
                    // `2>&1` hatayı çıktıya katar; kimlik satırları orada da gürültüdür. Başka çıktıya dokunulmaz.
                    let stdout_raw = if cmd_str.contains(">&1") && stdout_raw.contains("+ FullyQualifiedErrorId") { hooks::strip_ps_error_noise(&stdout_raw) } else { stdout_raw };
                    let stderr_raw = stderr_buf.lock().unwrap_or_else(|e| e.into_inner()).trim_end().to_string();
                    // Cargo/git/npm gibi araclar ilerleme satirlarini (Compiling, Doc-tests vb.)
                    // stderr'e yazar ama exit_code 0 doner; yalnizca sifirdan farkli cikis kodu
                    // veya PowerShell'in non-terminating hata imzalari gercek hata sayilir.
                    // İmza satırları metinden ayıklandığı için kararı süzgeç verir (bkz. hooks::PsErrorFilter).
                    let ps_non_terminating_err = cmdlet_error.load(std::sync::atomic::Ordering::Relaxed)
                        || (!stderr_raw.contains("NativeCommandError") && stderr_raw.contains("ParserError"));
                    let is_error = exit_code.unwrap_or(-1) != 0 || ps_non_terminating_err;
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
                    let mut combined = trim_head_tail(&combined, 400_000);
                    if let Some(hint) = native_file_tool_hint(cmd_str) {
                        combined.push_str("\n\n");
                        combined.push_str(hint);
                    }
                    ToolExecResult {
                        stdout: trim_head_tail(&stdout_raw, 12000),
                        stderr: trim_head_tail(&stderr_raw, 6000),
                        exit_code,
                        is_error,
                        duration_ms,
                        // Tam metin dosyaya taşınıp modele bütçeli özet verilir (bkz. minus_agent::tool_output).
                        combined,
                        cached: false,
                        file_changes: Vec::new(),
                    }
                } else {
                    promoted.store(true, std::sync::atomic::Ordering::Relaxed);
                    stdout_buf.lock().unwrap_or_else(|e| e.into_inner()).clear();
                    stderr_buf.lock().unwrap_or_else(|e| e.into_inner()).clear();
                    let (job_id, pid) = bg_jobs::promote_child_to_bg_job(
                        state_arc,
                        sid,
                        cmd_str,
                        &cwd,
                        child,
                        shared_out.clone(),
                        [out_handle, err_handle].into_iter().flatten().collect(),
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
    // Boş sorgu "sonuç yok" gibi görünürse model aradığının olmadığını sanır.
    const NEEDS_QUERY: &[&str] = &["web_search", "search_skills", "memory_search", "session_search", "note_search", "rag_search"];
    if NEEDS_QUERY.contains(&name) && args.get("query").and_then(|v| v.as_str()).is_none_or(|q| q.trim().is_empty()) {
        return ToolExecResult::error_only(format!("Error: {name} needs a non-empty query."), started.elapsed().as_millis() as u64);
    }
    if let Some(res) = bg_jobs::run_bg_job_tool(state_arc, state, sid, name, args) {
        let ms = started.elapsed().as_millis() as u64;
        return res.map_or_else(|e| ToolExecResult::error_only(e, ms), |out| ToolExecResult::success(out, ms));
    }
    if let Some(res) = try_exec_fs_tool_with_sid(state, sid, name, args) {
        return ToolExecResult::from_text(res, started.elapsed().as_millis() as u64);
    }
    let txt = execute_agent_tool_inner(state, sid, name, args);
    ToolExecResult::from_text(txt, started.elapsed().as_millis() as u64)
}

/// Sculta'nın yazacağı dosyalar (`out`, `path`, `paths`) yalnızca adla verildiyse sohbetin klasörüne konur; yoksa
/// Minus'un kendi klasörüne düşer ve model onları arar. Sonuçta tam yol görünür.
fn sculta_files_in_chat(state: &AppState, sid: Option<&str>, mut args: Value) -> Value {
    let fix = |v: &mut Value| {
        let Some(path) = v.as_str().map(str::trim).filter(|p| !p.is_empty()).map(|p| resolve_fs_tool_path(state, sid, p, true)) else { return };
        if let Some(dir) = path.parent() {
            let _ = fs::create_dir_all(dir);
        }
        *v = json!(path.display().to_string());
    };
    for key in ["out", "path", "paths"] {
        match args.get_mut(key) {
            Some(Value::Array(items)) => items.iter_mut().for_each(fix),
            Some(one) => fix(one),
            None => {}
        }
    }
    args
}

pub(super) fn execute_agent_tool_inner(state: &AppState, sid: Option<&str>, name: &str, args: &Value) -> String {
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
            let active_port = crate::server::actual_web_port().unwrap_or(state.paths.web_port);
            // Göreli yol önce sohbetin kendi klasöründe aranır; model dosyalarını oraya yazar.
            let in_chat = sid.and_then(|s| super::sessions::session_sandbox_dir(&state.paths.root, s)).map(|dir| dir.join(raw_url)).filter(|p| !raw_url.is_empty() && p.is_file());
            let raw_url = in_chat.as_ref().map_or(raw_url.into(), |p| p.to_string_lossy());
            let target_url = match validate_open_browser_target(&raw_url, active_port, &state.paths.root) {
                Ok(u) => u,
                Err(e) => return e,
            };
            crate::v4::extras::record_live_browser_action("open_browser", &json!({ "url": target_url }));
            if crate::window::send_window_cmd(crate::window::WindowCmd::BrowserNavigate(target_url.clone())) {
                return format!("Canlı gömülü tarayıcıda açıldı: {target_url}");
            }
            match open_url_without_shell(&target_url) {
                Ok(()) => format!("Tarayıcıda açıldı: {target_url}"),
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
                let web_pol = minus_browser::WebAccessPolicy::for_public_web();
                if let Some((u, err)) = urls.iter().find_map(|u| web_pol.check_url(u).err().map(|e| (u, e))) {
                    return format!("Güvenlik engeli (parallel_fetch SSRF): '{u}' -> {err}");
                }
                let pages = run_async_from_sync(async move {
                    crate::v4::extras::parallel_fetch_pages(&urls).await
                });
                let pages = match pages {
                    Ok(pages) => pages,
                    Err(e) => return format!("Error: parallel_fetch could not run: {e}"),
                };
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
                    let mut rewritten_safe_local = false;
                    if let Some(local_path) = local_candidate {
                        let port = crate::server::actual_web_port().unwrap_or(state.paths.web_port);
                        match validate_open_browser_target(&local_path, port, &state.paths.root) {
                            Ok(viewer_url) => {
                                if let Some(obj) = t_args.as_object_mut() {
                                    obj.insert("url".to_string(), json!(viewer_url));
                                }
                                rewritten_safe_local = true;
                            }
                            Err(err) => {
                                return format!("Güvenlik engeli ({tool}): {err}");
                            }
                        }
                    }
                    if !rewritten_safe_local
                        && let Err(err) = chat::tool_runner::validate_agent_browser_url(trimmed) {
                            return format!("Güvenlik engeli ({tool}): {err}");
                        }
                }
            call_playwright_mcp_persistent(&state.supervisor, &state.paths.root, &state.paths.data_dir, &screen_caller(state, sid, args), tool, &t_args)
        }
        "call_sculta" => {
            let tool = args.get("tool").and_then(|v| v.as_str()).unwrap_or("").trim();
            if tool.is_empty() {
                return "Error: 'tool' name is required (eval, inspect, tx, export).".to_string();
            }
            let t_args = args.get("args").cloned().unwrap_or_else(|| json!({}));
            let text = call_sculta_mcp_persistent(&state.paths.root, sid, tool, &sculta_files_in_chat(state, sid, t_args));
            if text.starts_with("Hata:") { text + &tool_catalog::mcp_usage_hint(&state.paths.arac_index_db, "sculta", tool) } else { text }
        }
        "desktop_control" => {
            let tool = args.get("tool").and_then(|v| v.as_str()).unwrap_or("").trim();
            if tool.is_empty() {
                return "Error: 'tool' name is required (e.g. get_applications_and_windows_list, get_window_tree, click_element, type_into_element).".to_string();
            }
            let t_args = args.get("args").cloned().unwrap_or_else(|| json!({}));
            if let Err(reason) = guard::check_tool_arguments(tool, &t_args) {
                return format!("Güvenlik engeli: {reason}");
            }
            let mut t_args = t_args;
            if let (Some(map), Some(id)) = (t_args.as_object_mut(), args.get("_task_id")) {
                map.insert("_task_id".to_string(), id.clone());
            }
            screen_files::clean_in_background(state);
            call_terminator_mcp_persistent(&state.paths.root, &screen_caller(state, sid, args), tool, &t_args)
        }
        "analyze_project" => {
            let target = args
                .get("path")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| {
                    let p = std::path::PathBuf::from(s);
                    if p.is_absolute() { p } else { session_workspace(state, sid).join(p) }
                })
                .unwrap_or_else(|| session_workspace(state, sid));
            if is_protected_windows_path(&target) {
                return "Güvenlik engeli: Korumalı sistem veya sır dizini analiz edilemez.".to_string();
            }
            short_results::project(&minus_tools::project_intel::analyze_project(&target))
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
                    if p.is_absolute() { p } else { session_workspace(state, sid).join(p) }
                });
            if let Some(ref t) = target
                && is_protected_windows_path(t)
            {
                return "Güvenlik engeli: Korumalı sistem veya sır yolunda AST araması yapılamaz.".to_string();
            }
            let lim = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(25) as usize;
            let target = target.unwrap_or_else(|| session_workspace(state, sid));
            match minus_tools::project_intel::run_ast_grep(&state.paths.root, pat, lang, &target, lim, &is_protected_windows_path) {
                Ok(v) => short_results::code_matches(&v),
                Err(e) => format!("Error: ast_search: {e}"),
            }
        }
        "file_outline" => {
            let raw_path = args.get("path").and_then(|v| v.as_str()).unwrap_or("").trim();
            if raw_path.is_empty() {
                return "Error: file_outline requires 'path'.".to_string();
            }
            let ws = session_workspace(state, sid);
            let p = PathBuf::from(raw_path);
            let target = if p.is_absolute() { p } else { ws.join(p) };
            if is_protected_windows_path(&target)
                || is_sensitive_filename(&target)
                || has_symlink_component(&target, Some(&ws))
            {
                return "Güvenlik engeli: Korumalı, hassas veya symlink dosya incelenemez.".to_string();
            }
            match minus_tools::symbols::outline(&target) {
                Ok(syms) => short_results::symbol_outline(&ws, &target, &syms),
                Err(e) => format!("Error: file_outline: {e}"),
            }
        }
        "find_symbol" => {
            let sym_name = args.get("name").and_then(|v| v.as_str()).unwrap_or("").trim();
            if sym_name.is_empty() {
                return "Error: find_symbol requires 'name'.".to_string();
            }
            let ws = session_workspace(state, sid);
            let target = args
                .get("path")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| {
                    let p = PathBuf::from(s);
                    if p.is_absolute() { p } else { ws.join(p) }
                })
                .unwrap_or_else(|| ws.clone());
            if is_protected_windows_path(&target) || is_sensitive_filename(&target) {
                return "Güvenlik engeli: Korumalı sistem veya sır yolunda sembol araması yapılamaz.".to_string();
            }
            let lim = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(50) as usize;
            match minus_tools::symbols::find_symbol(&target, sym_name) {
                Ok(mut syms) => {
                    syms.retain(|s| !is_protected_windows_path(&s.file) && !is_sensitive_filename(&s.file));
                    let suggestions = if syms.is_empty() {
                        minus_tools::symbols::suggest_symbols(&target, sym_name, 3)
                    } else {
                        Vec::new()
                    };
                    short_results::symbol_matches(&ws, sym_name, &syms, lim, &suggestions)
                }
                Err(e) => format!("Error: find_symbol: {e}"),
            }
        }
        "find_references" => {
            let sym_name = args.get("name").and_then(|v| v.as_str()).unwrap_or("").trim();
            if sym_name.is_empty() {
                return "Error: find_references requires 'name'.".to_string();
            }
            let ws = session_workspace(state, sid);
            let target = args
                .get("path")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| {
                    let p = PathBuf::from(s);
                    if p.is_absolute() { p } else { ws.join(p) }
                })
                .unwrap_or_else(|| ws.clone());
            if is_protected_windows_path(&target) || is_sensitive_filename(&target) {
                return "Güvenlik engeli: Korumalı sistem veya sır yolunda referans araması yapılamaz.".to_string();
            }
            let lim = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(50) as usize;
            match minus_tools::symbols::find_references(&target, sym_name) {
                Ok(mut refs) => {
                    refs.retain(|r| !is_protected_windows_path(&r.file) && !is_sensitive_filename(&r.file));
                    let suggestions = if refs.is_empty() {
                        minus_tools::symbols::suggest_symbols(&target, sym_name, 3)
                    } else {
                        Vec::new()
                    };
                    short_results::symbol_references(&ws, sym_name, &refs, lim, &suggestions)
                }
                Err(e) => format!("Error: find_references: {e}"),
            }
        }
        "create_skill" => {
            let arg = |key: &str| args.get(key).and_then(|v| v.as_str()).unwrap_or("");
            let written = match minus_memory::create_skill(&state.paths.skills_dir, arg("name"), arg("description"), arg("content")) {
                Ok(written) => written,
                Err(e) => return format!("Hata: {e}"),
            };
            let path = state.paths.skills_dir.join(&written.name).join("SKILL.md");
            let _ = tool_cache::invalidate_ns(&tool_cache_db_path(state), "api_skills");
            json!({
                "ok": true,
                "skill": written.name,
                "version": written.version,
                "updated": written.updated,
                "path": path.display().to_string()
            })
            .to_string()
        }
        "find_tool" => {
            let query = args.get("query").and_then(|v| v.as_str()).unwrap_or("").trim();
            if query.is_empty() {
                return "Hata: query gerekli (yapmak istediğin işi birkaç sözcükle yaz).".to_string();
            }
            let success = minus_tools::health::ToolHealthStore::for_data_dir(&state.paths.data_dir).success_rates();
            tool_catalog::find_tool(&state.paths.arac_index_db, &success, &state.paths.root, &load_mcps(state), query)
        }
        "web_search" => {
            let query = args.get("query").and_then(|v| v.as_str()).unwrap_or("");
            let max = minus_tools::builtin_dispatch::clamp_web_search_max_results(args.get("max_results").and_then(|v| v.as_u64()).unwrap_or(8));
            match web_search::search(query, max, backup_enabled(&state.paths.data_dir)) {
                Ok(found) => web_search::render_results(query, &found),
                Err(e) => format!("Araç hatası (web_search): {e}"),
            }
        }
        other => match dispatch_builtin_tool(
            &state.paths.skills_dir,
            other,
            args,
        ) {
            Ok(v) if other == "search_skills" => short_results::skills(&v),
            Ok(v) => truncate_utf8_chars(&serde_json::to_string_pretty(&v).unwrap_or_default(), 10000),
            Err(e) => format!("Araç hatası ({other}): {e}"),
        },
    }
}

/// Yalnızca dosya okuyan, arayan veya listeleyen komut için daha hızlı aracı önerir; komut yine de çalışır.
fn native_file_tool_hint(cmd_str: &str) -> Option<&'static str> {
    const LEGIT_SHELL_HEADS: &[&str] = &[
        "cargo", "rustc", "rustup", "npm", "npx", "node", "pnpm", "yarn", "git",
        "python", "python3", "py", "pip", "pytest", "cmake", "msbuild", "dotnet",
        "docker", "kubectl", "netstat", "tasklist", "taskkill", "get-process",
        "stop-process", "start-process", "copy-item", "move-item", "remove-item",
        "new-item", "rename-item", "compress-archive", "expand-archive",
        "invoke-webrequest", "invoke-restmethod", "curl", "curl.exe", "sqlite3",
        "winget", "choco", "reg", "sc.exe", "wmic", "systeminfo", "whoami",
        "hostname", "ipconfig", "ping", "test-netconnection", "mkdir", "rmdir", "del",
        "copy", "move", "ren", "measure-object", "group-object", "get-filehash", "get-acl",
    ];

    // Ortam değişkeni, kayıt defteri ve sertifika sürücülerinin yerel araç karşılığı yoktur.
    let low = cmd_str.to_ascii_lowercase();
    if ["env:", "hklm:", "hkcu:", "cert:", "registry::"].iter().any(|d| low.contains(d)) && !low.contains("$env:") {
        return None;
    }

    let mut heads: Vec<String> = Vec::new();
    for seg in cmd_str.split([';', '|', '\n', '\r']) {
        let mut s = seg.trim();
        if s.is_empty() {
            continue;
        }
        // `$m = Select-String ...` veya `$f = ...` atamalarında sağ taraftaki komutu çıkar
        if s.starts_with('$')
            && let Some(eq_pos) = s.find('=') {
                let rhs = s[eq_pos + 1..].trim_start();
                if rhs.starts_with('"') || rhs.starts_with('\'') || rhs.starts_with('@') {
                    continue;
                }
                s = rhs;
            }
        let s = s.trim_start_matches(['(', '&', '.', ' ']);
        let head = s
            .split(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | '"' | '\''))
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        if !head.is_empty() {
            heads.push(head);
        }
    }

    if heads.iter().any(|h| LEGIT_SHELL_HEADS.contains(&h.as_str())) {
        return None;
    }

    if heads.iter().any(|h| matches!(h.as_str(), "select-string" | "sls" | "grep")) {
        return Some("[Hint: search_files does this faster; several searches can run in one turn.]");
    }
    if heads.iter().any(|h| matches!(h.as_str(), "get-content" | "gc" | "cat" | "type")) {
        return Some("[Hint: read_file does this faster; it takes start_line/end_line and several files can be read in one turn.]");
    }
    if heads.iter().any(|h| matches!(h.as_str(), "get-childitem" | "gci" | "ls" | "dir")) {
        return Some("[Hint: find_files (by name) and list_directory (folder contents) do this faster.]");
    }
    None
}

/// Komutun çalışacağı klasör: `cwd` verilmemişse sohbetin kendi klasörü, göreliyse ona göre.
/// Sohbetin klasörü ilk kullanımda oluşturulur; başka bir klasör yoksa açık hata döner.
pub(super) fn resolve_command_cwd(state: &AppState, sid: Option<&str>, args: &Value) -> Result<PathBuf, String> {
    let ws = session_workspace(state, sid);
    let cwd = match args.get("cwd").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty()) {
        Some(c) => ws.join(c),
        None => ws,
    };
    validate_ps_cwd(&cwd)?;
    if !cwd.is_dir() {
        let own = sid.and_then(|s| session_sandbox_dir(&state.paths.root, s)).is_some_and(|sb| cwd.starts_with(sb));
        if !own || fs::create_dir_all(&cwd).is_err() {
            return Err(format!("Error: cwd does not exist: {}", cwd.display()));
        }
    }
    Ok(cwd)
}

pub(crate) fn validate_ps_cwd(cwd: &Path) -> Result<(), String> {
    if is_protected_windows_path(cwd) {
        return Err("Güvenlik engeli: korumalı/hassas dizinde PowerShell çalıştırılamaz.".to_string());
    }
    Ok(())
}

struct StoppedByUser;

/// Komutun çıkış kodunu bekler; süre dolarsa `None`. Kullanıcı aracı durdurursa süreç ağacı kapatılır.
fn wait_for_command(child: &mut std::process::Child, deadline: std::time::Instant, task_id: &str) -> Result<Option<Option<i32>>, StoppedByUser> {
    while std::time::Instant::now() < deadline {
        if let Ok(Some(status)) = child.try_wait() {
            return Ok(Some(status.code()));
        }
        if crate::v4::system::global_tool_tasks().is_cancelled(task_id) {
            minus_core::kill_process_tree(child);
            return Err(StoppedByUser);
        }
        std::thread::sleep(std::time::Duration::from_millis(40));
    }
    Ok(None)
}

pub(super) fn decode_ps_utf8_streaming(pending: &mut Vec<u8>, chunk: &[u8], eof: bool) -> String {
    pending.extend_from_slice(chunk);
    let mut out = String::new();
    loop {
        match std::str::from_utf8(pending) {
            Ok(valid) => {
                out.push_str(valid);
                pending.clear();
                break;
            }
            Err(err) => {
                let valid_up_to = err.valid_up_to();
                if valid_up_to > 0 {
                    if let Ok(s) = std::str::from_utf8(&pending[..valid_up_to]) {
                        out.push_str(s);
                    }
                    pending.drain(..valid_up_to);
                }
                if let Some(err_len) = err.error_len() {
                    out.push('\u{FFFD}');
                    pending.drain(..err_len);
                } else {
                    if eof && !pending.is_empty() {
                        out.push('\u{FFFD}');
                        pending.clear();
                    }
                    break;
                }
            }
        }
    }
    out
}

fn run_async_from_sync<F, T>(fut: F) -> Result<T, String>
where
    F: std::future::Future<Output = T> + Send + 'static,
    T: Send + 'static,
{
    if let Ok(handle) = tokio::runtime::Handle::try_current()
        && matches!(handle.runtime_flavor(), tokio::runtime::RuntimeFlavor::MultiThread)
    {
        return Ok(tokio::task::block_in_place(|| handle.block_on(fut)));
    }
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        Ok(rt.block_on(fut))
    })
    .join()
    .unwrap_or_else(|_| Err("background thread stopped unexpectedly".to_string()))
}

pub(crate) fn validate_open_browser_target(raw_url: &str, web_port: u16, workspace_root: &Path) -> Result<String, String> {
    let trimmed = raw_url.trim();
    if trimmed.is_empty() || trimmed.chars().any(|c| c.is_control()) {
        return Err("Hata: Geçerli bir http(s) URL veya yerel medya/3B/PDF dosya yolu gerekli.".to_string());
    }
    let low = trimmed.to_ascii_lowercase();
    if low.starts_with("http://") || low.starts_with("https://") {
        if trimmed.chars().any(|c| matches!(c, '"' | '<' | '>' | '|' | '`' | ' ' | '\t')) {
            return Err("Güvenlik engeli: URL geçersiz/tehlikeli karakter içeriyor.".to_string());
        }
        let safe = crate::server::chat::tool_runner::validate_agent_browser_url(trimmed)?;
        minus_browser::WebAccessPolicy::for_public_web().check_url(&safe)?;
        return Ok(safe);
    }
    if low.starts_with("javascript:") || low.starts_with("vbscript:") || low.starts_with("data:") {
        return Err("Hata: Tehlikeli URL şeması engellendi.".to_string());
    }
    let cleaned = trimmed
        .strip_prefix("file:")
        .map(|s| s.trim_start_matches('/'))
        .unwrap_or(trimmed);
    let raw_pb = std::path::PathBuf::from(cleaned);
    let pb = if raw_pb.is_absolute() {
        raw_pb
    } else {
        workspace_root.join(raw_pb)
    };
    if is_protected_windows_path(&pb) {
        return Err("Güvenlik engeli: Korumalı sistem veya sır dosyası tarayıcıda açılamaz.".to_string());
    }
    let ext = pb
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    let is_supported_media = media_api::media_type(&ext).is_some_and(|(_, kind)| kind != "text") || matches!(ext.as_str(), "html" | "md" | "txt");
    if !is_supported_media {
        return Err("Hata: Geçerli bir http:// veya https:// URL ya da desteklenen bir yerel dosya (HTML, resim, ses, video, 3B, PDF, tablo) gerekli.".to_string());
    }
    let meta = fs::symlink_metadata(&pb)
        .map_err(|_| "Hata: Yerel medya dosyası bulunamadı.".to_string())?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err("Güvenlik engeli: Sembolik bağ veya dizin tarayıcıda açılamaz.".to_string());
    }
    let canon_root = fs::canonicalize(workspace_root)
        .map_err(|e| format!("Çalışma alanı kökü çözülemedi: {e}"))?;
    let canon_file = fs::canonicalize(&pb)
        .map_err(|e| format!("Dosya yolu çözülemedi: {e}"))?;
    if !canon_file.starts_with(&canon_root) {
        return Err("Güvenlik engeli: Çalışma alanı dışındaki yerel dosya tarayıcıda açılamaz.".to_string());
    }
    let canon_str = canon_file.to_string_lossy();
    let clean_for_url = canon_str.strip_prefix("\\\\?\\").unwrap_or(&canon_str);
    let mut encoded = String::with_capacity(clean_for_url.len() * 2);
    for b in clean_for_url.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            encoded.push(*b as char);
        } else {
            encoded.push_str(&format!("%{:02X}", b));
        }
    }
    Ok(format!("http://127.0.0.1:{web_port}/?media_viewer={encoded}"))
}

pub(super) fn open_url_without_shell(target_url: &str) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        #[link(name = "shell32")]
        unsafe extern "system" {
            fn ShellExecuteW(
                hwnd: *mut std::ffi::c_void,
                lp_operation: *const u16,
                lp_file: *const u16,
                lp_parameters: *const u16,
                lp_directory: *const u16,
                n_show_cmd: i32,
            ) -> isize;
        }
        let op: Vec<u16> = OsStr::new("open").encode_wide().chain(Some(0)).collect();
        let file: Vec<u16> = OsStr::new(target_url).encode_wide().chain(Some(0)).collect();
        // SAFETY: Geçerli null-sonlandırılmış UTF-16 işaretçileri ShellExecuteW'ye aktarılır;
        // cmd.exe kabuk yorumlaması yapılmaz.
        let rc = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                op.as_ptr(),
                file.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                1,
            )
        };
        if rc <= 32 {
            return Err(format!("ShellExecuteW başarısız (kod: {rc})"));
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        Command::new("xdg-open")
            .arg(target_url)
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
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

    #[test]
    fn open_browser_target_blocks_ssrf_protected_paths_and_dangerous_schemes() {
        let root = std::env::temp_dir().join(format!("minus_open_br_root_{}", std::process::id()));
        let outside = std::env::temp_dir().join(format!("minus_open_br_out_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_dir_all(&outside);
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&outside).unwrap();
        let ok_pdf = root.join("rapor.pdf");
        let out_pdf = outside.join("disari.pdf");
        fs::write(&ok_pdf, b"%PDF-1.4").unwrap();
        fs::write(&out_pdf, b"%PDF-1.4").unwrap();

        assert!(validate_open_browser_target("", 8765, &root).is_err());
        assert!(validate_open_browser_target("javascript:alert(1)", 8765, &root).is_err());
        assert!(validate_open_browser_target("http://127.0.0.1:8765/api/status", 8765, &root).is_err());
        assert!(validate_open_browser_target("http://169.254.169.254/latest/meta-data", 8765, &root).is_err());
        assert!(validate_open_browser_target("http://10.0.0.1/", 8765, &root).is_err());
        assert!(validate_open_browser_target("https://example.com/\"&calc", 8765, &root).is_err());
        assert!(validate_open_browser_target("https://example.com/a|b", 8765, &root).is_err());
        assert!(validate_open_browser_target(r"C:\Windows\System32\calc.exe", 8765, &root).is_err());
        assert!(validate_open_browser_target(r"C:\Users\serve\Minus\data\auth.json", 8765, &root).is_err());
        assert!(validate_open_browser_target(&out_pdf.to_string_lossy(), 8765, &root).is_err(), "Workspace dışı PDF engellenmeli");
        assert!(validate_open_browser_target(&ok_pdf.to_string_lossy(), 8765, &root).is_ok(), "Workspace içi PDF izinli olmalı");
        let page = root.join("sayfa.html");
        fs::write(&page, "<p>a</p>").unwrap();
        assert!(validate_open_browser_target(&page.to_string_lossy(), 8765, &root).unwrap().contains("media_viewer="));
        assert!(validate_open_browser_target("https://example.com/?a=1&b=2", 8765, &root).is_ok());

        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_dir_all(&outside);
    }

    #[test]
    fn ps_cwd_utf8_streaming_and_current_thread_runtime_helper() {
        assert!(validate_ps_cwd(Path::new(r"C:\Windows\System32")).is_err());
        let ok_dir = std::env::temp_dir();
        assert!(validate_ps_cwd(&ok_dir).is_ok());

        let s = "Türkçe şğüöçı çıktı";
        let mut pending = Vec::new();
        let mut out = String::new();
        for ch in s.as_bytes().chunks(3) {
            out.push_str(&decode_ps_utf8_streaming(&mut pending, ch, false));
        }
        out.push_str(&decode_ps_utf8_streaming(&mut pending, &[], true));
        assert_eq!(out, s);

        // Must not panic even when called from a current_thread runtime
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let val = rt.block_on(async { run_async_from_sync(async { 42usize }) });
        assert_eq!(val, Ok(42));
    }

    #[test]
    fn file_cmdlets_get_a_hint_and_real_shell_pipelines_do_not() {
        assert!(native_file_tool_hint(r#"Get-Content "app-rust\crates\app\src\server\status.rs""#).is_some());
        assert!(native_file_tool_hint(r#"Select-String -Path "app-rust\crates\app\src\server" -Pattern "foo""#).is_some());
        assert!(native_file_tool_hint(r#"$f="$env:TEMP\minus\denetim_raporu.txt"; Get-Content $f | Select-Object -First 20"#).is_some());
        assert!(native_file_tool_hint(r#"$f="a.txt"; $m=Select-String -Path $f -Pattern "x""#).is_some());
        assert!(native_file_tool_hint(r#"Get-ChildItem app-rust\crates"#).is_some());
        assert!(native_file_tool_hint(r#"cat src\main.rs"#).is_some());
        assert!(native_file_tool_hint(r#"grep -n "foo" src\main.rs"#).is_some());

        // Gerçek derleme/test/git/sistem komutlarına öneri eklenmez
        assert!(native_file_tool_hint(r#"cargo test 2>&1 | Select-String "FAILED""#).is_none());
        assert!(native_file_tool_hint(r#"git status"#).is_none());
        assert!(native_file_tool_hint(r#"Write-Output 'CORE_PS_OK_İÖÜ'"#).is_none());
        assert!(native_file_tool_hint(r#"netstat -ano | Select-String "LISTENING""#).is_none());
        assert!(native_file_tool_hint(r#"npm run build"#).is_none());
        assert!(native_file_tool_hint("Get-ChildItem Env:").is_none());
        assert!(native_file_tool_hint("Get-ChildItem src -Recurse | Measure-Object -Sum Length").is_none());
        assert!(native_file_tool_hint("Write-Output 'x'; Get-Content a.txt").is_some());
    }
}

#[cfg(test)]
mod command_wait_tests {
    use super::*;

    #[test]
    fn a_stopped_command_is_killed_and_others_report_their_code() {
        let spawn = |script: &str| Command::new("cmd.exe").args(["/d", "/c", script]).stdout(std::process::Stdio::null()).spawn().unwrap();
        let soon = |ms| std::time::Instant::now() + Duration::from_millis(ms);
        assert!(matches!(wait_for_command(&mut spawn("exit 7"), soon(5000), ""), Ok(Some(Some(7)))));
        let mut long = spawn("ping -n 60 127.0.0.1");
        assert!(matches!(wait_for_command(&mut long, soon(150), ""), Ok(None)), "süre dolunca süreç yaşar");
        let tasks = crate::v4::system::global_tool_tasks();
        tasks.start_task("s:durdur", "powershell").unwrap();
        std::thread::spawn(|| {
            std::thread::sleep(Duration::from_millis(200));
            crate::v4::system::global_tool_tasks().cancel("s:durdur");
        });
        let started = std::time::Instant::now();
        assert!(wait_for_command(&mut long, soon(20_000), "s:durdur").is_err());
        assert!(started.elapsed() < Duration::from_secs(5) && long.try_wait().unwrap().is_some(), "süreç hâlâ çalışıyor");
    }
}

#[cfg(test)]
mod sculta_tests {
    use super::*;

    #[test]
    fn plain_model_names_land_in_the_chat_folder() {
        let (state, _dir) = crate::server::tests::make_test_state("sculta_klasor");
        let sid = "sculta-sohbeti";
        let folder = session_workspace(&state, Some(sid));
        let full = env::temp_dir().join("yol.png").display().to_string();
        let args = sculta_files_in_chat(&state, Some(sid), json!({ "code": "x", "out": ["kutu.glb", full.clone()], "path": "a.stl", "scene": true }));
        assert!(Path::new(args["out"][0].as_str().unwrap()).starts_with(&folder) && Path::new(args["path"].as_str().unwrap()).starts_with(&folder), "{args}");
        assert!(args["out"][1] == full.as_str() && args["scene"] == true && args["code"] == "x");
    }
}

#[cfg(test)]
mod failure_tests {
    use super::*;

    #[test]
    fn a_failed_call_is_reported_as_failed() {
        let (state, root) = crate::server::tests::make_test_state("basarisiz_cagri");
        let missing = root.join("yok_boyle").display().to_string();
        fs::write(root.join("bozuk.docx"), "docx değil").unwrap();
        fs::write(root.join("bozuk.pdf"), "pdf değil").unwrap();
        fs::write(root.join("ikili.dat"), [0u8, 1, 2, 0, 9]).unwrap();
        fs::write(root.join("a.txt"), "Hata: bu satır dosyanın kendisinde\n").unwrap();
        let p = |name: &str| root.join(name).display().to_string();
        for (tool, args) in [
            ("read_file", json!({ "path": missing })),
            ("read_file", json!({})),
            ("read_file", json!({ "path": root.display().to_string() })),
            ("read_file", json!({ "path": p("bozuk.docx") })),
            ("read_file", json!({ "path": p("bozuk.pdf") })),
            ("read_file", json!({ "path": p("ikili.dat") })),
            ("edit_file", json!({ "path": p("a.txt"), "old_text": "yok", "new_text": "x" })),
            ("edit_file", json!({ "path": missing, "old_text": "yok", "new_text": "x" })),
            ("edit_file", json!({ "path": p("a.txt"), "old_text": "a", "new_text": "x" })),
            ("write_file", json!({ "path": root.display().to_string(), "content": "x" })),
            ("write_file", json!({ "path": p("y.txt") })),
            ("search_files", json!({ "path": missing, "query": "x" })),
            ("search_files", json!({ "path": p("a.txt"), "query": "" })),
            ("find_files", json!({ "path": missing, "pattern": "*" })),
            ("find_files", json!({ "path": root.display().to_string(), "pattern": "[" })),
            ("list_directory", json!({ "path": missing })),
            ("directory_tree", json!({ "path": missing })),
            ("analyze_project", json!({ "path": missing })),
            ("ast_search", json!({ "pattern": "", "lang": "rust" })),
            ("create_skill", json!({ "name": "", "content": "" })),
            ("search_skills", json!({})),
            ("memory_search", json!({ "query": " " })),
            ("session_search", json!({})),
            ("note_search", json!({})),
            ("web_search", json!({ "query": "" })),
            ("read_skill", json!({ "name": "yok-boyle" })),
            ("memory_add", json!({ "content": "" })),
            ("memory_update", json!({ "id": 99999, "content": "x" })),
            ("memory_delete", json!({ "id": 99999 })),
            ("memory_graph_add", json!({ "subject": "a" })),
            ("note_read", json!({ "name": "yok" })),
            ("note_write", json!({ "name": "x" })),
            ("read_session", json!({ "id": "yok-oturum" })),
            ("manage_todos", json!({ "action": "update", "id": "yok", "status": "done" })),
            ("manage_todos", json!({ "action": "delete", "id": "yok" })),
            ("manage_todos", json!({ "action": "uydurma" })),
            ("open_browser", json!({ "url": missing })),
            ("open_browser", json!({})),
            ("call_sculta", json!({ "tool": "eval", "args": {} })),
            ("find_tool", json!({})),
            ("powershell", json!({})),
            ("run_background_job", json!({})),
            ("view_background_job", json!({ "job_id": "yok" })),
            ("stop_background_job", json!({ "job_id": "yok" })),
            ("uydurma_arac", json!({})),
        ] {
            let res = execute_agent_tool(&state, tool, &args);
            assert!(res.is_error, "{tool} {args}: başarısızlık başarı sayıldı: {}", res.combined);
        }
        let _ = fs::remove_dir_all(root);
    }
}

//! Araç çağrısını alır, denetler ve doğru uygulayıcıya verir.

use minus_core::tool_names as tool;
use super::*;

mod code_arms;
mod run_shell;
mod screen_arms;

#[cfg(test)]
pub(in super::super) fn execute_agent_tool(state: &AppState, name: &str, args: &Value) -> ToolExecResult {
    execute_agent_tool_impl(None, Some(state), None, name, args)
}

pub(in super::super) fn execute_agent_tool_with_ctx(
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
        tool::POWERSHELL | "shell" => {
            let opened = sid.map(desktop_native::watch_opened);
            let result = match resolve_command_cwd(state_arc, sid, args) {
                Ok(cwd) => tools_fs::with_shell_history(state_arc, sid, &cwd, args["command"].as_str().unwrap_or_default(), run),
                Err(_) => run(),
            };
            if let Some(look) = opened {
                look();
            }
            result
        }
        "schedule_task" => {
            let started = std::time::Instant::now();
            let text = tools_schedule::schedule_task(state_arc, args);
            ToolExecResult::from_text(text, started.elapsed().as_millis() as u64)
        }
        _ => run(),
    }
}

pub(super) fn screen_caller(state: &AppState, sid: Option<&str>, args: &Value) -> Caller {
    Caller { chat: sid.unwrap_or_default().to_string(), model: args["_model"].as_str().unwrap_or_default().to_string(), data_dir: state.paths.data_dir.clone() }
}

pub(super) fn execute_agent_tool_impl(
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
    if name == tool::POWERSHELL || name == "shell" {
        return run_shell::run_shell_command(state_arc, state, sid, args, started);
    }
    // Boş sorgu "sonuç yok" gibi görünürse model aradığının olmadığını sanır.
    const NEEDS_QUERY: &[&str] = &[tool::WEB_SEARCH, "search_skills", tool::MEMORY_SEARCH, "session_search", "note_search", tool::RAG_SEARCH];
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

pub(in super::super) fn execute_agent_tool_inner(state: &AppState, sid: Option<&str>, name: &str, args: &Value) -> String {
    if let Some(res) = try_exec_fs_tool(state, name, args) { return res; }
    if let Some(res) = try_exec_memory_tool(state, name, args) { return res; }
    match name {
        "open_browser" => screen_arms::open_browser(state, sid, args),
        tool::BROWSER_CONTROL => screen_arms::browser_control(state, sid, args),
        "call_sculta" => screen_arms::sculta(state, sid, args),
        tool::DESKTOP_CONTROL => screen_arms::desktop(state, sid, args),
        "analyze_project" => code_arms::analyze_project(state, sid, args),
        "ast_search" => code_arms::ast_search(state, sid, args),
        "file_outline" | "find_symbol" | "find_references" => code_arms::symbol_query(state, sid, name, args),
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
        tool::FIND_TOOL => {
            let query = args.get("query").and_then(|v| v.as_str()).unwrap_or("").trim();
            if query.is_empty() {
                return "Hata: query gerekli (yapmak istediğin işi birkaç sözcükle yaz).".to_string();
            }
            let success = minus_tools::health::ToolHealthStore::for_data_dir(&state.paths.data_dir).success_rates();
            tool_catalog::find_tool(&state.paths.arac_index_db, &success, &state.paths.root, &load_mcps(state), query)
        }
        tool::WEB_SEARCH => {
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
pub(super) fn native_file_tool_hint(cmd_str: &str) -> Option<&'static str> {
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

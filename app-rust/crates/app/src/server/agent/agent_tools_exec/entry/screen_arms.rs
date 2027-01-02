//! Tarayıcı, masaüstü ve tasarım araçları.

use super::*;

/// Adresi ya da dosyayı canlı tarayıcıda açar.
pub(super) fn open_browser(state: &AppState, sid: Option<&str>, args: &Value) -> String {
    let raw_url = args
        .get("url")
        .or_else(|| args.get("path"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    let active_port = crate::server::actual_web_port().unwrap_or(state.paths.web_port);
    // Göreli yol önce sohbetin kendi klasöründe aranır; model dosyalarını oraya yazar.
    let in_chat = sid.and_then(|s| super::super::super::sessions::session_sandbox_dir(&state.paths.root, s)).map(|dir| dir.join(raw_url)).filter(|p| !raw_url.is_empty() && p.is_file());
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

/// Playwright tarayıcı komutu.
pub(super) fn browser_control(state: &AppState, sid: Option<&str>, args: &Value) -> String {
    let tool = args.get("tool").and_then(|v| v.as_str()).unwrap_or("").trim();
    if tool.is_empty() {
        return "Hata: tool adı gerekli (ör. browser_navigate, browser_snapshot).".to_string();
    }
    let mut t_args = args.get("args").cloned().unwrap_or_else(|| json!({}));
    // Playwright MCP güvenlik gereği `file://` protokolünü engeller; güvenli yerel medya yollarını
    // Minus'un yerel medya görüntüleyicisine (http://127.0.0.1:<port>/?media_viewer=...) çevir.
    if matches!(tool, "browser_navigate" | "navigate")
        && let Err(refusal) = allow_browser_target(state, tool, &mut t_args)
    {
        return refusal;
    }
    call_playwright_mcp_persistent(&state.supervisor, &state.paths.root, &state.paths.data_dir, &screen_caller(state, sid, args), tool, &t_args)
}

/// `file://` ve disk yolları yerel medya görüntüleyicisine çevrilir; öteki adresler denetlenir.
fn allow_browser_target(state: &AppState, tool: &str, t_args: &mut Value) -> Result<(), String> {
    let Some(raw_url) = t_args.get("url").and_then(|v| v.as_str()).map(str::to_string) else {
        return Ok(());
    };
    let trimmed = raw_url.trim();
    let after = |scheme: &str| trimmed.strip_prefix(scheme).or_else(|| trimmed.strip_prefix(&scheme.to_ascii_uppercase()));
    let local_candidate = if let Some(rest) = after("file:///").or_else(|| after("file://")) {
        Some(percent_encoding::percent_decode_str(rest).decode_utf8_lossy().replace('/', "\\"))
    } else if trimmed.len() > 2 && trimmed.as_bytes()[1] == b':' {
        Some(trimmed.replace('/', "\\"))
    } else {
        None
    };
    let Some(local_path) = local_candidate else {
        return chat::tool_runner::validate_agent_browser_url(trimmed).map(drop).map_err(|err| format!("Güvenlik engeli ({tool}): {err}"));
    };
    let port = crate::server::actual_web_port().unwrap_or(state.paths.web_port);
    let viewer_url = validate_open_browser_target(&local_path, port, &state.paths.root).map_err(|err| format!("Güvenlik engeli ({tool}): {err}"))?;
    if let Some(obj) = t_args.as_object_mut() {
        obj.insert("url".to_string(), json!(viewer_url));
    }
    Ok(())
}

/// Sculta tasarım aracı.
pub(super) fn sculta(state: &AppState, sid: Option<&str>, args: &Value) -> String {
    let (tool, t_args) = sculta_call(args);
    let tool = tool.as_str();
    if tool.is_empty() {
        return "Error: 'tool' name is required (eval, inspect, tx, export).".to_string();
    }
    let text = call_sculta_mcp_persistent(&state.paths.root, sid, tool, &sculta_files_in_chat(state, sid, t_args));
    if text.starts_with("Hata:") { text + &tool_catalog::mcp_usage_hint(&state.paths.arac_index_db, "sculta", tool) } else { text }
}

/// Windows masaüstü denetimi.
pub(super) fn desktop(state: &AppState, sid: Option<&str>, args: &Value) -> String {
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
    call_desktop_tool(&state.paths.root, &screen_caller(state, sid, args), tool, &t_args)
}

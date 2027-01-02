//! Araç sağlık ölçümü.

use super::*;

/// Salt gözlem: araç sağlık ve performans ölçümü (asla engellemez).
pub(super) fn record_health(state_bg: &Arc<AppState>, nm: &str, parsed_args: &Value, exec_res: &ToolExecResult, result_txt: &str, stopped_by_user: bool) {
    let health_dir = state_bg.paths.data_dir.clone();
    // MCP aracının başarısı kendi adına yazılır, hepsi tek `call_mcp` satırında toplanmaz.
    let health_nm = match (nm, parsed_args["server"].as_str(), parsed_args["tool"].as_str()) {
        ("call_mcp", Some(server), Some(tool)) => format!("{server}.{tool}"),
        _ => nm.to_string(),
    };
    let health_ok = !exec_res.is_error || stopped_by_user;
    let health_ms = exec_res.duration_ms;
    let health_err = if !health_ok {
        Some(truncate_utf8_chars(
            if !exec_res.stderr.trim().is_empty() {
                &exec_res.stderr
            } else {
                result_txt
            },
            240,
        ))
    } else {
        None
    };
    tokio::task::spawn_blocking(move || {
        minus_tools::health::ToolHealthStore::for_data_dir(&health_dir).record(
            &health_nm,
            health_ok,
            health_ms,
            health_err.as_deref(),
        );
    });
}

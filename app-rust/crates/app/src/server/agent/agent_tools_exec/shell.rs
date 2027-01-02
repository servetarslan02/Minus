//! Kabuk komutunu çalıştırır, bekler ve çıktısını çözer.

use super::*;

/// Komutun çalışacağı klasör: `cwd` verilmemişse sohbetin kendi klasörü, göreliyse ona göre.
/// Sohbetin klasörü ilk kullanımda oluşturulur; başka bir klasör yoksa açık hata döner.
pub(in super::super) fn resolve_command_cwd(state: &AppState, sid: Option<&str>, args: &Value) -> Result<PathBuf, String> {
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

pub(super) struct StoppedByUser;

/// Komutun çıkış kodunu bekler; süre dolarsa `None`. Kullanıcı aracı durdurursa süreç ağacı kapatılır.
pub(super) fn wait_for_command(child: &mut std::process::Child, deadline: std::time::Instant, task_id: &str) -> Result<Option<Option<i32>>, StoppedByUser> {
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

pub(in super::super) fn decode_ps_utf8_streaming(pending: &mut Vec<u8>, chunk: &[u8], eof: bool) -> String {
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

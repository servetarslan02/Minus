//! Motor komutlarını güvenli çalıştıran yardımcılar.

use super::*;

/// Windows süreç önceliğini `ui_resource_profile` değerine göre belirler.
/// `performance` -> NORMAL_PRIORITY_CLASS (0x20), `work` -> BELOW_NORMAL_PRIORITY_CLASS (0x4000).
pub fn strata_creation_flags_for_profile(profile: &str) -> u32 {
    const NORMAL_PRIORITY_CLASS: u32 = 0x0000_0020;
    const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;
    if profile.eq_ignore_ascii_case("performance") {
        minus_core::CREATE_NO_WINDOW | NORMAL_PRIORITY_CLASS
    } else {
        minus_core::CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS
    }
}

pub fn is_strata_managed_by_minus(state: &AppState) -> bool {
    state
        .supervisor
        .snapshot()
        .into_iter()
        .any(|m| m.name == "strata-server" && m.alive)
}

/// Strata profil JSON `env` bloğundan yalnızca güvenli LLM/GPU ortam değişkenlerine izin verir.
pub fn is_allowed_strata_env_key(key: &str) -> bool {
    let trimmed = key.trim();
    if trimmed.is_empty()
        || trimmed.len() > 64
        || !trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        return false;
    }
    let up = trimmed.to_ascii_uppercase();
    const ALLOWED_PREFIXES: &[&str] = &[
        "STRATA_",
        "CUDA_",
        "GGML_",
        "LLAMA_",
        "OMP_",
        "MKL_",
        "OPENBLAS_",
        "KMP_",
        "HSA_",
        "ROCR_",
        "HIP_",
        "VULKAN_",
        "VK_",
        "TORCH_",
        "PYTORCH_",
        "NCCL_",
        "CUBLAS_",
        "HF_",
        "HUGGINGFACE_",
    ];
    up == "TOKENIZERS_PARALLELISM"
        || ALLOWED_PREFIXES.iter().any(|pref| up.starts_with(pref))
}

pub(crate) fn configure_isolated_python_cmd(cmd: &mut Command, control_dir: &Path) {
    // Not: CPython `-I` (isolated mode) hem `PYTHONPATH`'i hem de çalışma dizinini (`control_dir`)
    // `sys.path`'ten dışladığı için `-m serve.server` çağrısında `ModuleNotFoundError: serve` hatası verir.
    // Ayrıca `PYTHONPATH=control_dir` vermek Strata'nın `update` sırasındaki yeni `control/0.1.xx`
    // handover alt sürecini eski dizinle zehirler. Strata'nın kendi `strata.cmd` başlatıcısı gibi
    // `-s` + `PYTHONNOUSERSITE=1` + `PYTHONPATH` temizliği + `current_dir(control_dir)` kullanılır.
    cmd.arg("-s")
        .current_dir(control_dir)
        .env_remove("PYTHONSTARTUP")
        .env_remove("PYTHONHOME")
        .env_remove("PYTHONUSERBASE")
        .env_remove("PYTHONPATH")
        .env("PYTHONNOUSERSITE", "1")
        .env("PYTHONUTF8", "1")
        .env("PYTHONIOENCODING", "utf-8");
    #[cfg(windows)]
    cmd.creation_flags(minus_core::CREATE_NO_WINDOW);
}

pub(crate) fn canonicalize_script_in_dir(control_dir: &Path, script_name: &str) -> Result<PathBuf, String> {
    let canon_dir = fs::canonicalize(control_dir)
        .map_err(|e| format!("Strata control dizini doğrulanamadı: {e}"))?;
    let candidate = control_dir.join(script_name);
    let canon_script = fs::canonicalize(&candidate)
        .map_err(|_| format!("{script_name} bulunamadı: {}", candidate.display()))?;
    if !canon_script.starts_with(&canon_dir) || !canon_script.is_file() {
        return Err(format!(
            "Güvenlik reddi: {script_name} control dizini dışında."
        ));
    }
    Ok(canon_script)
}

pub(super) fn sanitize_cli_arg(raw: &str, field: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(format!("{field} boş olamaz."));
    }
    if trimmed.starts_with('-') {
        return Err(format!("{field} '-' ile başlayamaz."));
    }
    if trimmed.chars().any(|c| c.is_control()) {
        return Err(format!("{field} geçersiz kontrol karakteri içeriyor."));
    }
    Ok(trimmed.to_string())
}

pub(super) const MAX_STRATA_CMD_OUTPUT_BYTES: usize = 4 * 1024 * 1024;

pub(super) fn read_stream_capped<R: std::io::Read>(mut reader: R) -> Vec<u8> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    let mut truncated = false;
    loop {
        match reader.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                let remaining = MAX_STRATA_CMD_OUTPUT_BYTES.saturating_sub(buf.len());
                if remaining > 0 {
                    let take = n.min(remaining);
                    buf.extend_from_slice(&chunk[..take]);
                    if take < n {
                        truncated = true;
                    }
                } else {
                    truncated = true;
                }
            }
            Err(_) => break,
        }
    }
    if truncated {
        buf.extend_from_slice(b"\n...[4 MiB sinirinda kisaltildi]");
    }
    buf
}

pub(crate) fn run_command_output_with_timeout(
    cmd: &mut Command,
    timeout: Duration,
) -> Result<std::process::Output, String> {
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    let _ = minus_core::assign_child_to_global_job(&child);
    let stdout_handle = child
        .stdout
        .take()
        .map(|s| std::thread::spawn(move || read_stream_capped(s)));
    let stderr_handle = child
        .stderr
        .take()
        .map(|s| std::thread::spawn(move || read_stream_capped(s)));
    let started = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let stdout = stdout_handle
                    .and_then(|h| h.join().ok())
                    .unwrap_or_default();
                let stderr = stderr_handle
                    .and_then(|h| h.join().ok())
                    .unwrap_or_default();
                return Ok(std::process::Output { status, stdout, stderr });
            }
            Ok(None) => {
                if started.elapsed() >= timeout {
                    minus_core::kill_process_tree(&mut child);
                    if let Some(h) = stdout_handle {
                        let _ = h.join();
                    }
                    if let Some(h) = stderr_handle {
                        let _ = h.join();
                    }
                    return Err(format!(
                        "Strata alt süreci zaman aşımına uğradı ({}s).",
                        timeout.as_secs()
                    ));
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(e) => {
                minus_core::kill_process_tree(&mut child);
                return Err(e.to_string());
            }
        }
    }
}

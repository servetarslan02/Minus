//! Kaggle komut satırını süre ve boyut sınırıyla çalıştırır.

use super::*;

pub(super) const ALLOWED_KAGGLE_KINDS: &[&str] = &[
    "muzik",
    "gorsel",
    "ses",
    "seslendirme",
    "model3d",
    "iskelet",
    "hareket",
    "video",
];

pub(super) fn normalize_kaggle_kind(raw: &str) -> String {
    minus_core::fold_tr_lower(raw.trim())
}

pub(super) fn build_kaggle_cmd(root_dir: &Path, args: &[&str]) -> StdCommand {
    let venv_py = root_dir
        .join("tools")
        .join("kaggle-venv")
        .join("Scripts")
        .join("python.exe");
    let mut cmd = if venv_py.exists() {
        let mut c = StdCommand::new(venv_py);
        c.args(["-c", "from kaggle.cli import main; main()"]);
        c
    } else {
        StdCommand::new("kaggle")
    };
    cmd.args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(minus_core::CREATE_NO_WINDOW);
    }
    cmd
}

pub(in super::super) fn is_valid_kaggle_kimlik(s: &str) -> bool {
    let t = s.trim();
    if t.is_empty() || t.len() > 128 || t.starts_with('-') || t.contains("..") {
        return false;
    }
    let Some((owner, slug)) = t.split_once('/') else {
        return false;
    };
    !owner.is_empty()
        && !slug.is_empty()
        && !slug.contains('/')
        && !owner.starts_with('-')
        && !slug.starts_with('-')
        && owner
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        && slug
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

pub(super) const MAX_KAGGLE_CMD_OUTPUT_BYTES: u64 = 2 * 1024 * 1024;

pub(super) fn drain_pipe_bounded<R: std::io::Read>(mut r: R, cap: usize) -> Vec<u8> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        match r.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                if buf.len() < cap {
                    let take = (cap - buf.len()).min(n);
                    buf.extend_from_slice(&chunk[..take]);
                }
            }
        }
    }
    buf
}

pub(super) fn run_cmd_with_timeout(
    cmd: &mut StdCommand,
    timeout: Duration,
) -> Result<std::process::Output, String> {
    cmd.stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();
    let cap = MAX_KAGGLE_CMD_OUTPUT_BYTES as usize;
    let stdout_t = std::thread::spawn(move || {
        stdout_pipe.map(|r| drain_pipe_bounded(r, cap)).unwrap_or_default()
    });
    let stderr_t = std::thread::spawn(move || {
        stderr_pipe.map(|r| drain_pipe_bounded(r, cap)).unwrap_or_default()
    });
    let deadline = std::time::Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => {
                if std::time::Instant::now() >= deadline {
                    minus_core::kill_process_tree(&mut child);
                    let _ = stdout_t.join();
                    let _ = stderr_t.join();
                    return Err(format!("komut {} sn zaman aşımına uğradı", timeout.as_secs()));
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(e) => {
                minus_core::kill_process_tree(&mut child);
                let _ = stdout_t.join();
                let _ = stderr_t.join();
                return Err(e.to_string());
            }
        }
    };
    let stdout = stdout_t.join().unwrap_or_default();
    let stderr = stderr_t.join().unwrap_or_default();
    Ok(std::process::Output {
        status,
        stdout,
        stderr,
    })
}

pub(super) fn find_python_exe(root_dir: &Path) -> String {
    let venv_py = root_dir
        .join("tools")
        .join("kaggle-venv")
        .join("Scripts")
        .join("python.exe");
    if venv_py.is_file() {
        return venv_py.to_string_lossy().to_string();
    }
    if let Some(local_app_data) = std::env::var_os("LOCALAPPDATA") {
        let local_py = PathBuf::from(local_app_data)
            .join("Python")
            .join("bin")
            .join("python.exe");
        if local_py.is_file() {
            return local_py.to_string_lossy().to_string();
        }
    }
    "python".to_string()
}

pub(super) fn parse_kaggle_status(raw: &str) -> &'static str {
    fn match_status_token(tok: &str) -> Option<&'static str> {
        let cleaned = tok
            .trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '.')
            .to_ascii_uppercase();
        let leaf = cleaned.rsplit('.').next().unwrap_or(&cleaned);
        match leaf {
            "COMPLETE" | "COMPLETED" => Some("COMPLETE"),
            "RUNNING" => Some("RUNNING"),
            "QUEUED" | "PENDING" => Some("QUEUED"),
            "ERROR" | "FAILED" => Some("ERROR"),
            "CANCEL" | "CANCELLED" | "CANCELED" | "CANCEL_REQUESTED" | "CANCEL_ACKNOWLEDGED" => {
                Some("CANCELLED")
            }
            _ => None,
        }
    }

    // Önce 'has status "..."' (resmi Kaggle CLI formatı) aranır
    for line in raw.lines().rev() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let low = trimmed.to_ascii_lowercase();
        if let Some(idx) = low.find("has status") {
            let rest = &trimmed[idx + "has status".len()..];
            for part in rest.split(|c: char| c.is_whitespace() || c == '"' || c == '\'' || c == ',') {
                if let Some(st) = match_status_token(part) {
                    return st;
                }
            }
        }
        if let Some(st) = match_status_token(trimmed) {
            return st;
        }
        // KernelWorkerStatus.COMPLETE gibi nitelikli belirteçler
        for part in trimmed.split(|c: char| c.is_whitespace() || c == '"' || c == '\'' || c == ',') {
            let up = part.to_ascii_uppercase();
            if (up.contains("STATUS.") || up.starts_with("KERNELWORKERSTATUS."))
                && let Some(st) = match_status_token(part)
            {
                return st;
            }
        }
    }
    "UNKNOWN"
}

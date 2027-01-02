//! Strata kurulumunu ve günlüklerini bulur.

use super::*;

/// `logs/strata-server.log` son satırlarını yükleme ilerlemesi/hata takibi için okur.
pub fn read_strata_log_tail(logs_dir: &Path, max_lines: usize) -> Vec<String> {
    use std::io::{Read, Seek, SeekFrom};
    let path = logs_dir.join("strata-server.log");
    let Ok(mut file) = fs::File::open(&path) else {
        return Vec::new();
    };
    const MAX_TAIL_BYTES: u64 = 256 * 1024;
    let len = file.metadata().map(|m| m.len()).unwrap_or(0);
    if len > MAX_TAIL_BYTES {
        let _ = file.seek(SeekFrom::End(-(MAX_TAIL_BYTES as i64)));
    }
    let mut buf = Vec::with_capacity(len.min(MAX_TAIL_BYTES) as usize);
    if file.read_to_end(&mut buf).is_err() {
        return Vec::new();
    }
    let raw = String::from_utf8_lossy(&buf);
    let mut lines: Vec<String> = raw
        .lines()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty())
        .map(|l| l.to_string())
        .collect();
    if len > MAX_TAIL_BYTES && !lines.is_empty() {
        lines.remove(0);
    }
    let start = lines.len().saturating_sub(max_lines);
    lines[start..].to_vec()
}

pub(crate) fn local_appdata_dir() -> Option<PathBuf> {
    env::var("LOCALAPPDATA")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            minus_core::home_var()
                .ok()
                .filter(|s| !s.trim().is_empty())
                .map(|p| PathBuf::from(p).join("AppData").join("Local"))
        })
}

pub(super) fn user_home_dir() -> Option<PathBuf> {
    minus_core::home_var()
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            env::var("HOME")
                .ok()
                .filter(|s| !s.trim().is_empty())
                .map(PathBuf::from)
        })
}

/// Kurulu Strata headless çalışma zamanını (`python.exe`, `control_dir`) bulur.
pub fn find_strata_runtime() -> Option<(PathBuf, PathBuf)> {
    let local = local_appdata_dir()?;
    let primary_ctrl = local.join("Programs").join("Strata").join("control");
    let primary_py = primary_ctrl.join("python").join("python.exe");
    if primary_py.is_file() {
        return Some((primary_py, primary_ctrl));
    }
    let comp_ctrl = local.join("Strata").join("components").join("control");
    if let Ok(rd) = fs::read_dir(&comp_ctrl) {
        let mut versions: Vec<PathBuf> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir() && p.join("python").join("python.exe").is_file())
            .collect();
        versions.sort_by(|a, b| {
            let ka = parse_semver_key(a.file_name().and_then(|s| s.to_str()).unwrap_or(""));
            let kb = parse_semver_key(b.file_name().and_then(|s| s.to_str()).unwrap_or(""));
            ka.cmp(&kb).then_with(|| a.cmp(b))
        });
        if let Some(latest) = versions.pop() {
            return Some((latest.join("python").join("python.exe"), latest));
        }
    }
    None
}

pub(crate) fn parse_semver_key(name: &str) -> (u64, u64, u64) {
    let trimmed = name.trim().trim_start_matches(['v', 'V']);
    let mut parts = trimmed.split('.');
    let p0 = parts.next().and_then(|s| s.chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse().ok()).unwrap_or(0);
    let p1 = parts.next().and_then(|s| s.chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse().ok()).unwrap_or(0);
    let p2 = parts.next().and_then(|s| s.chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse().ok()).unwrap_or(0);
    (p0, p1, p2)
}

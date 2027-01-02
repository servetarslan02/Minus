//! Sohbetin kendi klasörü.

use super::*;

pub(in super::super) fn session_sandbox_dir(root: &Path, sid: &str) -> Option<PathBuf> {
    let clean = sid.trim();
    if clean.is_empty()
        || clean.len() > 96
        || !clean.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
    {
        return None;
    }
    Some(root.join("calismalar").join("sohbetler").join(clean))
}

pub(super) fn dir_stats_recursive(dir: &Path) -> (usize, u64) {
    let mut files = 0usize;
    let mut bytes = 0u64;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(entries) = fs::read_dir(&d) else { continue };
        for entry in entries.flatten() {
            let p = entry.path();
            let Ok(meta) = fs::symlink_metadata(&p) else { continue };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                stack.push(p);
            } else if meta.is_file() {
                files += 1;
                bytes += meta.len();
            }
        }
    }
    (files, bytes)
}

/// Klasördeki dosyalar, en son değişen önde. Gizli klasörler ve derleme artıkları atlanır.
pub(super) fn newest_files(dir: &Path, limit: usize) -> Vec<Value> {
    const SKIP: [&str; 6] = ["node_modules", "target", "dist", "build", "venv", "__pycache__"];
    let mut found: Vec<(u64, u64, PathBuf)> = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(folder) = stack.pop() {
        let Ok(entries) = fs::read_dir(&folder) else { continue };
        for entry in entries.flatten() {
            let (path, name) = (entry.path(), entry.file_name().to_string_lossy().to_string());
            let Ok(meta) = fs::symlink_metadata(&path) else { continue };
            if name.starts_with('.') || meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                if !SKIP.contains(&name.as_str()) {
                    stack.push(path);
                }
            } else {
                let changed = meta.modified().ok().map_or(0, |t| minus_core::since_epoch(t).as_millis() as u64);
                found.push((changed, meta.len(), path));
            }
        }
    }
    found.sort_by(|a, b| b.cmp(a));
    found.truncate(limit);
    found.into_iter().map(|(changed_ms, bytes, path)| json!({ "path": path.display().to_string(), "bytes": bytes, "changed_ms": changed_ms })).collect()
}

pub(in super::super) async fn api_session_sandbox(
    State(state): State<Arc<AppState>>,
    AxumPath(sid): AxumPath<String>,
) -> Json<Value> {
    const LISTED: usize = 200;
    let Some(dir) = session_sandbox_dir(&state.paths.root, &sid) else {
        return Json(json!({ "ok": false, "exists": false, "file_count": 0, "total_bytes": 0, "files": [] }));
    };
    let folder = dir.clone();
    let (exists, (file_count, total_bytes), files) =
        tokio::task::spawn_blocking(move || (folder.is_dir(), dir_stats_recursive(&folder), newest_files(&folder, LISTED))).await.unwrap_or_default();
    Json(json!({
        "ok": true,
        "exists": exists,
        "path": dir.display().to_string(),
        "file_count": file_count,
        "total_bytes": total_bytes,
        "files": files
    }))
}

#[allow(clippy::permissions_set_readonly_false)] // Windows'ta .git nesne dosyalarındaki FILE_ATTRIBUTE_READONLY bitini temizlemek için gerekli
pub(super) fn clear_readonly_recursive(dir: &Path) {
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        if let Ok(meta) = fs::symlink_metadata(&d) {
            if meta.file_type().is_symlink() {
                continue;
            }
            let mut perms = meta.permissions();
            if perms.readonly() {
                perms.set_readonly(false);
                let _ = fs::set_permissions(&d, perms);
            }
        }
        let Ok(entries) = fs::read_dir(&d) else { continue };
        for entry in entries.flatten() {
            let p = entry.path();
            let Ok(meta) = fs::symlink_metadata(&p) else { continue };
            if meta.file_type().is_symlink() {
                continue;
            }
            let mut perms = meta.permissions();
            if perms.readonly() {
                perms.set_readonly(false);
                let _ = fs::set_permissions(&p, perms);
            }
            if meta.is_dir() {
                stack.push(p);
            }
        }
    }
}

pub(in super::super) fn remove_session_sandbox_dir(root: &Path, sid: &str) -> Result<bool, String> {
    let dir = session_sandbox_dir(root, sid)
        .ok_or_else(|| "Geçersiz oturum kimliği; klasör silinmedi.".to_string())?;
    let meta = match fs::symlink_metadata(&dir) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(format!("Oturum klasörü okunamadı: {e}")),
    };
    if meta.file_type().is_symlink() {
        fs::remove_dir(&dir)
            .or_else(|_| fs::remove_file(&dir))
            .map_err(|e| format!("Oturum bağlantısı silinemedi: {e}"))?;
        return Ok(!dir.exists());
    }
    if !meta.is_dir() {
        return Err("Oturum yolu bir klasör değil.".to_string());
    }
    let parent = root.join("calismalar").join("sohbetler");
    let canon_parent = fs::canonicalize(&parent)
        .map_err(|e| format!("Sandbox üst klasörü doğrulanamadı: {e}"))?;
    let canon_dir = fs::canonicalize(&dir)
        .map_err(|e| format!("Oturum klasörü doğrulanamadı: {e}"))?;
    if !canon_dir.starts_with(&canon_parent) || canon_dir == canon_parent {
        return Err("Oturum klasörü sandbox dışına işaret ediyor; silme engellendi.".to_string());
    }
    clear_readonly_recursive(&dir);
    fs::remove_dir_all(&dir).map_err(|e| format!("Oturum klasörü silinemedi: {e}"))?;
    if dir.exists() {
        return Err("Oturum klasörü silindikten sonra hâlâ mevcut.".to_string());
    }
    Ok(true)
}

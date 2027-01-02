//! Çalışma klasöründe dosya okuma, yazma, yükleme ve gösterme.

use super::*;

pub(in super::super) fn is_sensitive_filename(path: &Path) -> bool {
    let fname = path
        .file_name()
        .and_then(|n| n.to_str())
        .map(|s| s.trim_end_matches(['.', ' ']).to_ascii_lowercase())
        .unwrap_or_default();
    fname == ".env"
        || fname.starts_with(".env.")
        || fname.ends_with(".pem")
        || fname.ends_with(".key")
        || fname.ends_with(".pfx")
        || fname.ends_with(".p12")
        || fname.ends_with(".kdbx")
        || matches!(
            fname.as_str(),
            ".npmrc"
                | ".netrc"
                | ".git-credentials"
                | "id_rsa"
                | "id_ed25519"
                | "auth.json"
                | "cloud-providers.json"
                | "embed-config.json"
                | "minus-memory.db"
                | "web-session.db"
                | "session.db"
        )
}

/// Yolu bir klasöre ve onun altındaki göreli parçaya ayırır; göreli yollar çalışma alanına aittir.
/// Var olmayan, ağda duran ya da korunan bir yeri gösteren mutlak yollar için `None` döner.
pub(super) fn split_allowed_path(raw: &str, root: &Path) -> Option<(PathBuf, String)> {
    let cleaned = raw.strip_prefix("file:").map_or(raw, |s| s.trim_start_matches('/'));
    if !Path::new(cleaned).is_absolute() {
        return Some((root.to_path_buf(), cleaned.to_string()));
    }
    if tools_fs::is_forbidden_path_form(Path::new(cleaned)) {
        return None;
    }
    let canon = std::fs::canonicalize(cleaned).ok().filter(|p| !is_protected_windows_path(p))?;
    let inner = canon.file_name()?.to_str()?.to_string();
    Some((canon.parent()?.to_path_buf(), inner))
}

pub(in super::super) fn has_symlink_component(path: &Path, stop_at: Option<&Path>) -> bool {
    let mut cur = path;
    loop {
        if let Ok(meta) = std::fs::symlink_metadata(cur)
            && meta.file_type().is_symlink()
        {
            return true;
        }
        if stop_at.is_some_and(|s| cur == s) {
            break;
        }
        match cur.parent() {
            Some(p) if p != cur => cur = p,
            _ => break,
        }
    }
    false
}

pub(in super::super) async fn api_file_read(
    State(state): State<Arc<AppState>>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let rel = q.get("path").map(|s| s.as_str()).unwrap_or("").trim();
    if rel.is_empty() {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "path gerekli" }))).into_response();
    }
    let Some((base, inner)) = split_allowed_path(rel, &state.paths.root) else {
        return crate::server::api_error(StatusCode::BAD_REQUEST, "dosya bulunamadı ya da korunan bir yerde");
    };
    if is_sensitive_filename(Path::new(&inner)) {
        return crate::server::api_error(StatusCode::FORBIDDEN, "gizli bilgi içeren dosya okunamaz");
    }
    match read_text_file_safe(&base, &inner) {
        Ok(content) => Json(json!({ "ok": true, "path": rel, "content": content })).into_response(),
        Err(e) => crate::server::api_error(StatusCode::BAD_REQUEST, e),
    }
}

pub(in super::super) async fn api_reveal_file(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Response {
    let raw = body.get("path").and_then(|v| v.as_str()).unwrap_or("").trim();
    if raw.is_empty() {
        return crate::server::api_error(StatusCode::BAD_REQUEST, "path gerekli");
    }
    let cleaned = raw.strip_prefix("file:").map(|s| s.trim_start_matches('/')).unwrap_or(raw);
    let candidate = std::path::PathBuf::from(cleaned);
    let resolved = if candidate.is_absolute() {
        candidate
    } else {
        state.paths.root.join(candidate)
    };
    if is_protected_windows_path(&resolved) || has_symlink_component(&resolved, Some(&state.paths.root)) {
        return crate::server::api_error(StatusCode::FORBIDDEN, "korumalı veya symlink yolu");
    }
    let Ok(canon) = std::fs::canonicalize(&resolved) else {
        return crate::server::api_error(StatusCode::NOT_FOUND, "dosya bulunamadı");
    };
    if is_protected_windows_path(&canon) {
        return crate::server::api_error(StatusCode::FORBIDDEN, "korunan sistem klasörü");
    }
    let display = canon.display().to_string();
    let clean_win = display.strip_prefix(r"\\?\").unwrap_or(&display).to_string();
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let mut cmd = Command::new("explorer.exe");
        if canon.is_dir() {
            cmd.arg(&clean_win);
        } else {
            // Rust'un Command::arg'ı iç tırnakları \" olarak kaçırdığı için explorer.exe /select, bozulur;
            // raw_arg doğrudan Windows'un beklediği /select,"C:\yol\dosya.glb" sözdizimini iletir.
            let safe_win = clean_win.replace('"', "");
            cmd.raw_arg(format!("/select,\"{safe_win}\""));
        }
        match cmd.spawn() {
            Ok(_) => Json(json!({ "ok": true, "path": clean_win })).into_response(),
            Err(e) => crate::server::api_error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
        }
    }
    #[cfg(not(windows))]
    Json(json!({ "ok": true, "path": clean_win })).into_response()
}

pub(in super::super) async fn api_upload_drop(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Response {
    use std::sync::atomic::{AtomicU64, Ordering};
    static DROP_SEQ: AtomicU64 = AtomicU64::new(1);

    let raw_name = body
        .get("filename")
        .and_then(|v| v.as_str())
        .unwrap_or("dosya.bin")
        .trim()
        .to_string();
    let b64_raw = body
        .get("content_base64")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let session_id = body
        .get("session_id")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    if b64_raw.is_empty() {
        return crate::server::api_error(StatusCode::BAD_REQUEST, "content_base64 boş");
    }
    let root = state.paths.root.clone();
    let res = tokio::task::spawn_blocking(move || -> Result<(StatusCode, Value), (StatusCode, String)> {
        let bytes = decode_drop(&b64_raw)?;
        let safe_name = safe_drop_name(&raw_name);
        let drop_dir = if let Some(ref sid) = session_id
            && let Some(sb) = session_sandbox_dir(&root, sid)
        {
            sb.join(tools_fs::sandbox_category_for_file(&safe_name))
        } else {
            minus_core::minus_temp_dir().join("drops")
        };
        std::fs::create_dir_all(&drop_dir)
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        let ts = now_ms();
        let seq = DROP_SEQ.fetch_add(1, Ordering::Relaxed);
        let out_name = format!("{ts}_{seq}_{safe_name}");
        let out_path = drop_dir.join(&out_name);
        if let Ok(meta) = std::fs::symlink_metadata(&out_path)
            && meta.file_type().is_symlink()
        {
            return Err((StatusCode::FORBIDDEN, "symlink üzerine yazılamaz".to_string()));
        }
        write_new_file(&out_path, &bytes).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        let ext = out_path
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        Ok((
            StatusCode::OK,
            json!({
                "ok": true,
                "path": out_path.display().to_string(),
                "filename": safe_name,
                "ext": ext,
                "size": bytes.len()
            }),
        ))
    })
    .await;

    match res {
        Ok(Ok((status, val))) => (status, Json(val)).into_response(),
        Ok(Err((status, err))) => (status, Json(minus_core::fail(err))).into_response(),
        Err(e) => crate::server::api_error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

fn decode_drop(b64_raw: &str) -> Result<Vec<u8>, (StatusCode, String)> {
    let b64_clean = b64_raw.split_once(',').map(|(_, d)| d).unwrap_or(b64_raw);
    if b64_clean.len() > 140 * 1024 * 1024 {
        return Err((StatusCode::PAYLOAD_TOO_LARGE, "dosya 100 MB sınırını aşıyor".to_string()));
    }
    // `decode_base64_simple` 32 MB'ta durur; buradaki sınır 100 MB.
    let bytes = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, b64_clean)
        .map_err(|_| (StatusCode::BAD_REQUEST, "geçersiz base64".to_string()))?;
    if bytes.len() > 100 * 1024 * 1024 {
        return Err((StatusCode::PAYLOAD_TOO_LARGE, "dosya 100 MB sınırını aşıyor".to_string()));
    }
    Ok(bytes)
}

/// Dosya adı yalın ASCII'ye indirilir ve kısaltılır.
fn safe_drop_name(raw_name: &str) -> String {
    let mut safe_name: String = std::path::Path::new(&raw_name)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("dosya.bin")
        .chars()
        .map(|c| match c {
            'ç' => 'c',
            'Ç' => 'C',
            'ğ' => 'g',
            'Ğ' => 'G',
            'ı' => 'i',
            'İ' => 'I',
            'ö' => 'o',
            'Ö' => 'O',
            'ş' => 's',
            'Ş' => 'S',
            'ü' => 'u',
            'Ü' => 'U',
            c if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') => c,
            _ => '_',
        })
        .collect();
    // Uzun adın ortası kısalır: uzantı giderse dosya türü tanınmaz.
    if safe_name.len() > 120 {
        safe_name = format!("{}{}", &safe_name[..90], &safe_name[safe_name.len() - 30..]);
    }
    if safe_name.trim_matches('.').is_empty() {
        safe_name = "dosya.bin".to_string();
    }
    safe_name
}

/// Yeni dosya yazılır ve diske işlenir; var olanın üzerine yazmaz.
fn write_new_file(out_path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write as _;
    let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(out_path)?;
    f.write_all(bytes)?;
    f.sync_all()
}

pub(in super::super) async fn api_file_write(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Response {
    let rel = body.get("path").and_then(|v| v.as_str()).unwrap_or("").trim();
    if rel.is_empty() {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "path gerekli" }))).into_response();
    }
    let Some(content) = body.get("content").and_then(|v| v.as_str()) else {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "content gerekli" }))).into_response();
    };
    let syntax_warning = hooks::validate_file_syntax(rel, content);
    let history = crate::v4::system::global_file_history();
    let target = safe_resolve_under(&state.paths.root, rel).filter(|t| matches!(history.snapshot_before_edit(t), Ok(true)));
    let written = write_text_file_safe(&state.paths.root, rel, content);
    if let Some(target) = target {
        match written {
            Ok(()) => history.record_written(&target, content.as_bytes()),
            Err(_) => history.discard_last(&target),
        }
    }
    match written {
        Ok(()) => Json(json!({ "ok": true, "path": rel, "syntax_warning": syntax_warning })).into_response(),
        Err(e) => crate::server::api_error(StatusCode::BAD_REQUEST, e),
    }
}

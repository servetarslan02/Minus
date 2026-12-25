use super::*;
pub(super) async fn api_hooks_clean_screen(Json(body): Json<Value>) -> Json<Value> {
    let tool = body.get("tool").and_then(|v| v.as_str()).unwrap_or("ekran.Snapshot");
    let args = body.get("args").cloned().unwrap_or(json!({}));
    Json(json!({ "ok": true, "tool": tool, "cleaned": hooks::clean_screen_params(tool, &args) }))
}

pub(super) async fn api_hooks_check_code(Json(body): Json<Value>) -> Json<Value> {
    let path = body.get("path").and_then(|v| v.as_str()).unwrap_or("");
    let content = body.get("content").and_then(|v| v.as_str()).unwrap_or("");
    let warning = if path.is_empty() {
        hooks::check_unity_csharp(content)
    } else {
        hooks::validate_file_syntax(path, content)
    };
    Json(json!({ "ok": warning.is_none(), "warning": warning }))
}

pub(super) async fn api_hooks_check_shell(Json(body): Json<Value>) -> Json<Value> {
    let cmd = body.get("command").and_then(|v| v.as_str()).unwrap_or("");
    let hint = guard::posix_hint(cmd);
    if let Err(reason) = crate::v4::system::global_self_kill_guard()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .check_shell_command(cmd)
    {
        return Json(json!({ "ok": false, "allowed": false, "error": reason, "posix_hint": hint }));
    }
    match guard::check_command(cmd) {
        Ok(()) => Json(json!({ "ok": true, "allowed": true, "posix_hint": hint })),
        Err(reason) => Json(json!({ "ok": false, "allowed": false, "error": reason, "posix_hint": hint })),
    }
}

pub(super) async fn api_logs_list(State(state): State<Arc<AppState>>) -> Json<Value> {
    let mut logs = Vec::new();
    if let Ok(entries) = fs::read_dir(&state.paths.logs_dir) {
        for e in entries.flatten() {
            let p = e.path();
            if p.is_file() {
                let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
                let size = e.metadata().map(|m| m.len()).unwrap_or(0);
                logs.push(json!({ "name": name, "size": size }));
            }
        }
    }
    Json(json!({ "logs": logs }))
}

pub(super) async fn api_logs_get(
    State(state): State<Arc<AppState>>,
    AxumPath(name): AxumPath<String>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let Some(p) = safe_resolve_under(&state.paths.logs_dir, &name) else {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "Geçersiz log" }))).into_response();
    };
    let max_lines = q
        .get("lines")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(250)
        .clamp(1, 5000);
    let filter = q.get("q").cloned().unwrap_or_default().to_lowercase();
    let body_text = tokio::task::spawn_blocking(move || {
        let content = fs::read_to_string(&p).unwrap_or_default();
        let lines: Vec<&str> = content
            .lines()
            .filter(|l| filter.is_empty() || l.to_lowercase().contains(&filter))
            .collect();
        let start = lines.len().saturating_sub(max_lines);
        lines[start..].join("\n")
    })
    .await
    .unwrap_or_default();
    Json(json!({ "name": name, "content": body_text })).into_response()
}

pub(super) async fn api_hooks_list(State(state): State<Arc<AppState>>) -> Json<Value> {
    let mut hooks = Vec::new();
    if let Ok(entries) = fs::read_dir(&state.paths.hooks_dir) {
        for e in entries.flatten() {
            let p = e.path();
            if p.is_file() {
                let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
                let size = e.metadata().map(|m| m.len()).unwrap_or(0);
                hooks.push(json!({ "name": name, "size": size }));
            }
        }
    }
    Json(json!({ "hooks": hooks }))
}

pub(super) async fn api_hooks_get(
    State(state): State<Arc<AppState>>,
    AxumPath(name): AxumPath<String>,
) -> Response {
    let Some(p) = safe_resolve_under(&state.paths.hooks_dir, &name) else {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "Geçersiz hook" }))).into_response();
    };
    Json(json!({ "name": name, "content": fs::read_to_string(&p).unwrap_or_default() })).into_response()
}

pub(super) async fn api_shell(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Response {
    let cmd = body.get("command").and_then(|v| v.as_str()).unwrap_or("").trim();
    if cmd.is_empty() {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "Komut boş" }))).into_response();
    }
    let hint = guard::posix_hint(cmd);
    if let Err(reason) = guard::check_command(cmd) {
        return (StatusCode::FORBIDDEN, Json(json!({ "ok": false, "error": reason, "posix_hint": hint }))).into_response();
    }
    if let Err(reason) = crate::v4::system::global_self_kill_guard()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .check_shell_command(cmd)
    {
        return (StatusCode::FORBIDDEN, Json(json!({ "ok": false, "error": reason, "posix_hint": hint }))).into_response();
    }
    if let Err(reason) = state.supervisor.check_shell_command(cmd) {
        return (StatusCode::FORBIDDEN, Json(json!({ "ok": false, "error": reason, "posix_hint": hint }))).into_response();
    }
    let cwd = body
        .get("cwd")
        .and_then(|v| v.as_str())
        .map(PathBuf::from)
        .filter(|p| p.exists())
        .unwrap_or_else(|| state.paths.root.clone());
    let t0 = now_ms();
    let cwd_bg = cwd.clone();
    let full = format!("[Console]::OutputEncoding=[Text.Encoding]::UTF8; $OutputEncoding=[Text.Encoding]::UTF8; {cmd}");
    let out_res = tokio::task::spawn_blocking(move || {
        let mut ps_cmd = Command::new("powershell.exe");
        ps_cmd
            .args(["-NoLogo", "-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &full])
            .env("JARVIS_TEMP_DIR", minus_core::jarvis_temp_dir())
            .current_dir(&cwd_bg);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            ps_cmd.creation_flags(0x0800_0000);
        }
        ps_cmd.output()
    })
    .await;
    match out_res {
        Ok(Ok(o)) => {
            let stdout = String::from_utf8_lossy(&o.stdout).to_string();
            let raw_stderr = String::from_utf8_lossy(&o.stderr).to_string();
            let stderr = hooks::strip_ps_error_noise(&raw_stderr);
            Json(json!({
                "ok": o.status.success(),
                "returncode": o.status.code().unwrap_or(-1),
                "stdout": stdout,
                "stderr": stderr,
                "posix_hint": hint,
                "duration_ms": now_ms() - t0,
                "cwd": cwd.to_string_lossy()
            }))
            .into_response()
        }
        Ok(Err(e)) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e.to_string() }))).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("Görev hatası: {e}") }))).into_response(),
    }
}

pub(super) async fn serve_static(
    State(_state): State<Arc<AppState>>,
    _headers: HeaderMap,
    uri: axum::http::Uri,
) -> Response {
    let raw_path = uri.path().trim_start_matches('/');
    if raw_path.split('/').any(|seg| seg == "..") {
        return StatusCode::BAD_REQUEST.into_response();
    }

    let (served_path, bytes) = if raw_path.is_empty() {
        match get_embedded_asset("index.html") {
            Some(b) => ("index.html", b),
            None => return StatusCode::NOT_FOUND.into_response(),
        }
    } else if let Some(b) = get_embedded_asset(raw_path) {
        (raw_path, b)
    } else if let Some(b) = get_embedded_asset("index.html") {
        ("index.html", b)
    } else {
        return StatusCode::NOT_FOUND.into_response();
    };

    let mime = mime_guess::from_path(served_path).first_or_octet_stream();
    let cache = if served_path.starts_with("assets/") {
        "public, max-age=31536000, immutable"
    } else {
        "no-store, no-cache, must-revalidate"
    };

    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, mime.as_ref())
        .header(header::CACHE_CONTROL, cache)
        .body(Body::from(bytes))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}


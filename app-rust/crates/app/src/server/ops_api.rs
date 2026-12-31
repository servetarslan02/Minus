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
    let logs_dir = state.paths.logs_dir.clone();
    let logs = tokio::task::spawn_blocking(move || {
        let mut logs = Vec::new();
        if let Ok(entries) = fs::read_dir(&logs_dir) {
            for e in entries.flatten() {
                let p = e.path();
                if p.is_file() {
                    let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
                    let size = e.metadata().map(|m| m.len()).unwrap_or(0);
                    logs.push(json!({ "name": name, "size": size }));
                }
            }
        }
        logs
    })
    .await
    .unwrap_or_default();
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
    let read_res = tokio::task::spawn_blocking(move || -> Result<String, std::io::ErrorKind> {
        use std::io::{Read, Seek, SeekFrom};
        const MAX_LOG_TAIL_BYTES: u64 = 4 * 1024 * 1024;
        let mut f = fs::File::open(&p).map_err(|e| e.kind())?;
        let len = f.metadata().map(|m| m.len()).unwrap_or(0);
        let seeked = len > MAX_LOG_TAIL_BYTES;
        if seeked {
            let _ = f.seek(SeekFrom::End(-(MAX_LOG_TAIL_BYTES as i64)));
        }
        let mut buf = Vec::with_capacity((len.min(MAX_LOG_TAIL_BYTES)) as usize);
        let _ = f.read_to_end(&mut buf);
        let slice = if seeked {
            if let Some(nl) = buf.iter().position(|&b| b == b'\n') {
                &buf[nl + 1..]
            } else {
                &buf[..]
            }
        } else {
            &buf[..]
        };
        let content = String::from_utf8_lossy(slice);
        let lines: Vec<&str> = content
            .lines()
            .filter(|l| filter.is_empty() || l.to_lowercase().contains(&filter))
            .collect();
        let start = lines.len().saturating_sub(max_lines);
        Ok(lines[start..].join("\n"))
    })
    .await;
    match read_res {
        Ok(Ok(body_text)) => Json(json!({ "name": name, "content": body_text })).into_response(),
        Ok(Err(std::io::ErrorKind::NotFound)) => {
            (StatusCode::NOT_FOUND, Json(json!({ "error": "Log dosyası bulunamadı" }))).into_response()
        }
        Ok(Err(e)) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": format!("Log okunamadı: {e:?}") })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": format!("Log okuma görevi başarısız: {e}") })),
        )
            .into_response(),
    }
}

pub(super) async fn api_hooks_list(State(state): State<Arc<AppState>>) -> Json<Value> {
    let hooks_dir = state.paths.hooks_dir.clone();
    let hooks = tokio::task::spawn_blocking(move || {
        let mut hooks = Vec::new();
        if let Ok(entries) = fs::read_dir(&hooks_dir) {
            for e in entries.flatten() {
                let p = e.path();
                if p.is_file() {
                    let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
                    let size = e.metadata().map(|m| m.len()).unwrap_or(0);
                    hooks.push(json!({ "name": name, "size": size }));
                }
            }
        }
        hooks
    })
    .await
    .unwrap_or_default();
    Json(json!({ "hooks": hooks }))
}

pub(super) async fn api_hooks_get(
    State(state): State<Arc<AppState>>,
    AxumPath(name): AxumPath<String>,
) -> Response {
    let Some(p) = safe_resolve_under(&state.paths.hooks_dir, &name) else {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "Geçersiz hook" }))).into_response();
    };
    match tokio::task::spawn_blocking(move || fs::read_to_string(&p)).await {
        Ok(Ok(content)) => Json(json!({ "name": name, "content": content })).into_response(),
        Ok(Err(e)) if e.kind() == std::io::ErrorKind::NotFound => {
            (StatusCode::NOT_FOUND, Json(json!({ "error": "Hook dosyası bulunamadı" }))).into_response()
        }
        Ok(Err(e)) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": format!("Hook okunamadı: {e}") })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": format!("Hook okuma görevi başarısız: {e}") })),
        )
            .into_response(),
    }
}

fn b64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((n >> 6) & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(n & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

const WARM_PS_DEFAULT_TIMEOUT_SECS: u64 = 60;
const MAX_PS_OUTPUT_BYTES: usize = 4 * 1024 * 1024;

struct WarmPsWorker {
    child: std::process::Child,
    stdin: std::process::ChildStdin,
    stdout_rx: std::sync::mpsc::Receiver<Result<String, String>>,
    seq: u64,
}

impl WarmPsWorker {
    fn spawn_new() -> Result<Self, String> {
        let mut ps_cmd = Command::new("powershell.exe");
        ps_cmd
            .args(["-NoLogo", "-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", "-"])
            .env("JARVIS_TEMP_DIR", minus_core::jarvis_temp_dir())
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            ps_cmd.creation_flags(0x0800_0000);
        }
        let mut child = ps_cmd.spawn().map_err(|e| format!("Warm PS başlatma hatası: {e}"))?;
        let _ = minus_core::assign_child_to_global_job(&child);
        let kill_child = |c: &mut std::process::Child| {
            let _ = c.kill();
            let _ = c.wait();
        };
        let mut stdin = match child.stdin.take() {
            Some(s) => s,
            None => {
                kill_child(&mut child);
                return Err("Warm PS stdin yok".to_string());
            }
        };
        let stdout_pipe = match child.stdout.take() {
            Some(s) => s,
            None => {
                kill_child(&mut child);
                return Err("Warm PS stdout yok".to_string());
            }
        };
        let (tx, stdout_rx) = std::sync::mpsc::sync_channel::<Result<String, String>>(256);
        std::thread::spawn(move || {
            use std::io::BufRead;
            let mut reader = std::io::BufReader::new(stdout_pipe);
            loop {
                let mut line = String::new();
                match reader.read_line(&mut line) {
                    Ok(0) => {
                        let _ = tx.send(Err("Warm PS EOF".to_string()));
                        break;
                    }
                    Ok(_) => {
                        if tx.send(Ok(line)).is_err() {
                            break;
                        }
                    }
                    Err(e) => {
                        let _ = tx.send(Err(format!("Warm PS okuma hatası: {e}")));
                        break;
                    }
                }
            }
        });
        {
            use std::io::Write;
            if let Err(e) = writeln!(
                stdin,
                "[Console]::InputEncoding=[Text.Encoding]::UTF8; [Console]::OutputEncoding=[Text.Encoding]::UTF8; $OutputEncoding=[Text.Encoding]::UTF8; $ProgressPreference='SilentlyContinue'"
            ) {
                drop(stdin);
                kill_child(&mut child);
                return Err(format!("Warm PS init yazma hatası: {e}"));
            }
            if let Err(e) = stdin.flush() {
                drop(stdin);
                kill_child(&mut child);
                return Err(format!("Warm PS init flush hatası: {e}"));
            }
        }
        Ok(Self { child, stdin, stdout_rx, seq: 0 })
    }

    fn exec(&mut self, cmd: &str, cwd: &Path, timeout: Duration) -> Result<(bool, i32, String, String), String> {
        use std::io::Write;
        if let Ok(Some(status)) = self.child.try_wait() {
            return Err(format!("Warm PS kapandı: {status}"));
        }
        self.seq = self.seq.wrapping_add(1);
        let nonce_hex = minus_auth::generate_ephemeral_secret().unwrap_or_else(|_| {
            let fallback = (now_ms() as u64)
                .wrapping_mul(6364136223846793005)
                .wrapping_add(std::process::id() as u64 ^ self.seq);
            format!("{fallback:016x}")
        });
        let marker = format!("__MINUS_PS_DONE_{}_{}__:", self.seq, nonce_hex);
        let cmd_b64 = b64_encode(cmd.as_bytes());
        let cwd_b64 = b64_encode(cwd.to_string_lossy().as_bytes());
        let script = format!(
            "$global:LASTEXITCODE=0; $__out=@(); $__err=@(); $__exc=''; try {{ $__cwd=[Text.Encoding]::UTF8.GetString([Convert]::FromBase64String('{cwd_b64}')); $__cmd=[Text.Encoding]::UTF8.GetString([Convert]::FromBase64String('{cmd_b64}')); Set-Location -LiteralPath $__cwd -ErrorAction Stop; $__raw=& ([ScriptBlock]::Create($__cmd)) 2>&1; foreach($__it in $__raw){{ if($__it -is [System.Management.Automation.ErrorRecord]){{ $__err+=$__it }} else {{ $__out+=$__it }} }} }} catch {{ $__exc=$_.ToString() + \"`n\"; if($global:LASTEXITCODE -eq 0){{ $global:LASTEXITCODE=1 }} }}; $__rc=0; if($null -ne $global:LASTEXITCODE){{ $__rc=[int]$global:LASTEXITCODE }}; $__os=''; if($__out.Count -gt 0){{ $__os=($__out | Out-String) }}; $__es=''; if($__err.Count -gt 0){{ $__es=($__err | Out-String) }}; if($__exc -ne ''){{ $__es+=$__exc }}; $__j=@{{rc=$__rc;out=$__os;err=$__es}} | ConvertTo-Json -Compress -Depth 2; [Console]::Out.WriteLine('{marker}'+$__j); [Console]::Out.Flush()"
        );
        writeln!(self.stdin, "{script}").map_err(|e| format!("Warm PS yazma hatası: {e}"))?;
        self.stdin.flush().map_err(|e| format!("Warm PS flush hatası: {e}"))?;

        let deadline = std::time::Instant::now() + timeout;
        let mut extra_out = String::new();
        let mut extra_truncated = false;
        loop {
            let rem = deadline.saturating_duration_since(std::time::Instant::now());
            if rem.is_zero() {
                return Err(format!("Warm PS zaman aşımı ({} sn)", timeout.as_secs()));
            }
            let line = match self.stdout_rx.recv_timeout(rem) {
                Ok(Ok(l)) => l,
                Ok(Err(e)) => return Err(e),
                Err(_) => return Err(format!("Warm PS zaman aşımı ({} sn)", timeout.as_secs())),
            };
            let trimmed = line.trim_end_matches(['\r', '\n']);
            if let Some(json_str) = trimmed.strip_prefix(&marker) {
                let v: Value = serde_json::from_str(json_str)
                    .map_err(|e| format!("Warm PS JSON hatası: {e}"))?;
                let rc_raw = v.get("rc").and_then(|x| x.as_i64()).unwrap_or(0);
                let rc = i32::try_from(rc_raw).unwrap_or(if rc_raw < 0 { i32::MIN } else { i32::MAX });
                let mut out = v.get("out").and_then(|x| x.as_str()).unwrap_or("").to_string();
                if !extra_out.is_empty() {
                    if extra_truncated {
                        extra_out.push_str("\n[çıktı 4 MB sınırını aştı]\n");
                    }
                    extra_out.push_str(&out);
                    out = extra_out;
                }
                let err = v.get("err").and_then(|x| x.as_str()).unwrap_or("").to_string();
                return Ok((rc == 0, rc, out, err));
            } else if extra_out.len() < MAX_PS_OUTPUT_BYTES {
                let remaining = MAX_PS_OUTPUT_BYTES - extra_out.len();
                if line.len() <= remaining {
                    extra_out.push_str(&line);
                } else {
                    let mut end = remaining;
                    while end > 0 && !line.is_char_boundary(end) {
                        end -= 1;
                    }
                    extra_out.push_str(&line[..end]);
                    extra_truncated = true;
                }
            } else {
                extra_truncated = true;
            }
        }
    }

    fn kill_quiet(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn global_warm_ps() -> &'static std::sync::Mutex<Option<WarmPsWorker>> {
    static WARM_PS: std::sync::OnceLock<std::sync::Mutex<Option<WarmPsWorker>>> = std::sync::OnceLock::new();
    WARM_PS.get_or_init(|| std::sync::Mutex::new(None))
}

pub(super) fn shutdown_warm_ps() {
    if let Ok(mut guard) = global_warm_ps().lock()
        && let Some(mut w) = guard.take() {
            w.kill_quiet();
        }
}

fn read_pipe_bounded<R: std::io::Read + Send + 'static>(mut pipe: R, cap: usize) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        let mut tmp = [0u8; 8192];
        loop {
            match pipe.read(&mut tmp) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if buf.len() < cap {
                        let take = (cap - buf.len()).min(n);
                        buf.extend_from_slice(&tmp[..take]);
                    }
                }
            }
        }
        buf
    })
}

fn run_warm_ps_with_fallback(cmd: &str, cwd: &Path) -> Result<(bool, i32, String, String, bool), String> {
    let timeout = Duration::from_secs(WARM_PS_DEFAULT_TIMEOUT_SECS);
    let taken_worker = global_warm_ps().lock().ok().and_then(|mut slot| slot.take());
    let worker_opt = match taken_worker {
        Some(w) => Some(w),
        None => WarmPsWorker::spawn_new().ok(),
    };
    if let Some(mut worker) = worker_opt {
        match worker.exec(cmd, cwd, timeout) {
            Ok((ok, rc, out, err)) => {
                if let Ok(mut slot) = global_warm_ps().lock() {
                    if slot.is_none() {
                        *slot = Some(worker);
                    } else {
                        worker.kill_quiet();
                    }
                } else {
                    worker.kill_quiet();
                }
                return Ok((ok, rc, out, err, true));
            }
            Err(err_msg) => {
                worker.kill_quiet();
                if err_msg.contains("zaman aşımı") {
                    return Err(err_msg);
                }
            }
        }
    }
    // Güvenli soğuk yedek (Job Object + zaman aşımı + sınırlı pipe okuma)
    let full = format!("[Console]::OutputEncoding=[Text.Encoding]::UTF8; $OutputEncoding=[Text.Encoding]::UTF8; {cmd}");
    let mut ps_cmd = Command::new("powershell.exe");
    ps_cmd
        .args(["-NoLogo", "-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &full])
        .env("JARVIS_TEMP_DIR", minus_core::jarvis_temp_dir())
        .current_dir(cwd)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        ps_cmd.creation_flags(0x0800_0000);
    }
    let mut child = ps_cmd.spawn().map_err(|e| e.to_string())?;
    let _ = minus_core::assign_child_to_global_job(&child);
    let stdout_handle = child.stdout.take().map(|p| read_pipe_bounded(p, MAX_PS_OUTPUT_BYTES));
    let stderr_handle = child.stderr.take().map(|p| read_pipe_bounded(p, MAX_PS_OUTPUT_BYTES));
    let deadline = std::time::Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => {
                if std::time::Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!("Soğuk PS zaman aşımı ({} sn)", timeout.as_secs()));
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(e.to_string());
            }
        }
    };
    let stdout_bytes = stdout_handle.and_then(|h| h.join().ok()).unwrap_or_default();
    let stderr_bytes = stderr_handle.and_then(|h| h.join().ok()).unwrap_or_default();
    let stdout = String::from_utf8_lossy(&stdout_bytes).to_string();
    let stderr = String::from_utf8_lossy(&stderr_bytes).to_string();
    Ok((status.success(), status.code().unwrap_or(-1), stdout, stderr, false))
}

fn validate_shell_cwd(raw_cwd: Option<&str>, root: &Path) -> Result<PathBuf, String> {
    let canon_root = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let Some(raw) = raw_cwd.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(canon_root);
    };
    let cand = Path::new(raw);
    let target = if cand.is_absolute() {
        cand.to_path_buf()
    } else {
        canon_root.join(cand)
    };
    let canon = fs::canonicalize(&target)
        .map_err(|e| format!("Geçersiz cwd ({raw}): {e}"))?;
    if !canon.is_dir() {
        return Err("cwd bir klasör olmalıdır.".to_string());
    }
    if !canon.starts_with(&canon_root) {
        return Err("Güvenlik engeli: cwd çalışma alanı kökünün dışında.".to_string());
    }
    Ok(canon)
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
    let cwd = match validate_shell_cwd(body.get("cwd").and_then(|v| v.as_str()), &state.paths.root) {
        Ok(p) => p,
        Err(e) => return (StatusCode::FORBIDDEN, Json(json!({ "ok": false, "error": e }))).into_response(),
    };
    let t0 = now_ms();
    let cmd_owned = cmd.to_string();
    let cwd_bg = cwd.clone();
    let out_res = tokio::task::spawn_blocking(move || run_warm_ps_with_fallback(&cmd_owned, &cwd_bg)).await;
    match out_res {
        Ok(Ok((ok, rc, stdout, raw_stderr, warm))) => {
            let stderr = hooks::strip_ps_error_noise(&raw_stderr);
            Json(json!({
                "ok": ok,
                "returncode": rc,
                "stdout": stdout,
                "stderr": stderr,
                "posix_hint": hint,
                "duration_ms": now_ms() - t0,
                "warm": warm,
                "cwd": cwd.to_string_lossy()
            }))
            .into_response()
        }
        Ok(Err(e)) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e }))).into_response(),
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

#[cfg(test)]
mod ops_tests {
    use super::validate_shell_cwd;

    #[test]
    fn validate_shell_cwd_blocks_escape_and_files() {
        let dir = std::env::temp_dir().join(format!("minus_ops_cwd_test_{}", std::process::id()));
        let sub = dir.join("sub");
        let _ = std::fs::create_dir_all(&sub);
        let file = dir.join("f.txt");
        std::fs::write(&file, b"x").unwrap();

        assert!(validate_shell_cwd(None, &dir).is_ok());
        assert!(validate_shell_cwd(Some("sub"), &dir).is_ok());
        assert!(validate_shell_cwd(Some("f.txt"), &dir).is_err());
        assert!(validate_shell_cwd(Some(".."), &dir).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}


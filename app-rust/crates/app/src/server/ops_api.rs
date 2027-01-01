use super::*;
use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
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

const WARM_PS_DEFAULT_TIMEOUT_SECS: u64 = 60;
const MAX_PS_OUTPUT_BYTES: usize = 4 * 1024 * 1024;

struct WarmPsWorker {
    child: std::process::Child,
    stdin: std::process::ChildStdin,
    stdout_rx: std::sync::mpsc::Receiver<Result<String, String>>,
    seq: u64,
}

/// Açık kabukta çalıştırma neden sonuç vermedi? Komut kabuğa ulaştıysa bir daha çalıştırılmaz.
#[derive(Debug)]
enum PsFailure {
    NotSent(String),
    Sent(String),
}

type PsOutput = (bool, i32, String, String);

impl WarmPsWorker {
    fn spawn_new() -> Result<Self, String> {
        let mut ps_cmd = Command::new("powershell.exe");
        ps_cmd
            .args(["-NoLogo", "-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", "-"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            ps_cmd.creation_flags(0x0800_0000);
        }
        Self::start(ps_cmd)
    }

    fn start(mut ps_cmd: Command) -> Result<Self, String> {
        let mut child = ps_cmd.spawn().map_err(|e| format!("Warm PS başlatma hatası: {e}"))?;
        let _ = minus_core::assign_shell_to_job(&child);
        let mut stdin = match child.stdin.take() {
            Some(s) => s,
            None => {
                kill_process_tree(&mut child);
                return Err("Warm PS stdin yok".to_string());
            }
        };
        let stdout_pipe = match child.stdout.take() {
            Some(s) => s,
            None => {
                kill_process_tree(&mut child);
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
                kill_process_tree(&mut child);
                return Err(format!("Warm PS init yazma hatası: {e}"));
            }
            if let Err(e) = stdin.flush() {
                drop(stdin);
                kill_process_tree(&mut child);
                return Err(format!("Warm PS init flush hatası: {e}"));
            }
        }
        Ok(Self { child, stdin, stdout_rx, seq: 0 })
    }

    fn exec(&mut self, cmd: &str, cwd: &Path, timeout: Duration) -> Result<PsOutput, PsFailure> {
        use std::io::Write;
        if let Ok(Some(status)) = self.child.try_wait() {
            return Err(PsFailure::NotSent(format!("Warm PS kapandı: {status}")));
        }
        self.seq = self.seq.wrapping_add(1);
        let nonce_hex = minus_auth::generate_ephemeral_secret().unwrap_or_else(|_| {
            let fallback = (now_ms() as u64)
                .wrapping_mul(6364136223846793005)
                .wrapping_add(std::process::id() as u64 ^ self.seq);
            format!("{fallback:016x}")
        });
        let marker = format!("__MINUS_PS_DONE_{}_{}__:", self.seq, nonce_hex);
        let cmd_b64 = BASE64.encode(cmd);
        let cwd_b64 = BASE64.encode(cwd.to_string_lossy().as_bytes());
        let script = format!(
            "$global:LASTEXITCODE=$null; $global:__minus_ok=$true; $__out=@(); $__err=@(); $__exc=''; try {{ $__cwd=[Text.Encoding]::UTF8.GetString([Convert]::FromBase64String('{cwd_b64}')); $__cmd=[Text.Encoding]::UTF8.GetString([Convert]::FromBase64String('{cmd_b64}')); Set-Location -LiteralPath $__cwd -ErrorAction Stop; $__raw=& ([ScriptBlock]::Create($__cmd+\"`n`$global:__minus_ok=`$?\")) 2>&1; foreach($__it in $__raw){{ if($__it -is [System.Management.Automation.ErrorRecord]){{ $__err+=$__it }} else {{ $__out+=$__it }} }} }} catch {{ $__exc=$_.ToString() + \"`n\"; if(-not $global:LASTEXITCODE){{ $global:LASTEXITCODE=1 }} }}; if($null -eq $global:LASTEXITCODE -and -not $global:__minus_ok){{ $global:LASTEXITCODE=1 }}; $__rc=0; if($null -ne $global:LASTEXITCODE){{ $__rc=[int]$global:LASTEXITCODE }}; $__os=''; if($__out.Count -gt 0){{ $__os=($__out | Out-String) }}; $__es=''; if($__err.Count -gt 0){{ $__es=($__err | Out-String) }}; if($__exc -ne ''){{ $__es+=$__exc }}; $__j=@{{rc=$__rc;out=$__os;err=$__es}} | ConvertTo-Json -Compress -Depth 2; [Console]::Out.WriteLine('{marker}'+$__j); [Console]::Out.Flush()"
        );
        writeln!(self.stdin, "{script}").map_err(|e| PsFailure::NotSent(format!("Warm PS yazma hatası: {e}")))?;
        self.stdin.flush().map_err(|e| PsFailure::NotSent(format!("Warm PS flush hatası: {e}")))?;

        let deadline = std::time::Instant::now() + timeout;
        let mut extra_out = String::new();
        let mut extra_truncated = false;
        loop {
            let rem = deadline.saturating_duration_since(std::time::Instant::now());
            if rem.is_zero() {
                return Err(PsFailure::Sent(format!("Warm PS zaman aşımı ({} sn)", timeout.as_secs())));
            }
            let line = match self.stdout_rx.recv_timeout(rem) {
                Ok(Ok(l)) => l,
                // Komutun kendisi `exit` ile kabuğu kapattı ya da kabuk çöktü.
                Ok(Err(e)) => {
                    return match self.child.wait().ok().and_then(|status| status.code()) {
                        Some(rc) => Ok((rc == 0, rc, extra_out, String::new())),
                        None => Err(PsFailure::Sent(e)),
                    };
                }
                Err(_) => return Err(PsFailure::Sent(format!("Warm PS zaman aşımı ({} sn)", timeout.as_secs()))),
            };
            let trimmed = line.trim_end_matches(['\r', '\n']);
            if let Some(json_str) = trimmed.strip_prefix(&marker) {
                let v: Value = serde_json::from_str(json_str)
                    .map_err(|e| PsFailure::Sent(format!("Warm PS JSON hatası: {e}")))?;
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
        kill_process_tree(&mut self.child);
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
    let taken_worker = global_warm_ps().lock().ok().and_then(|mut slot| slot.take());
    run_ps(taken_worker.or_else(|| WarmPsWorker::spawn_new().ok()), cmd, cwd, || run_cold_ps(cmd, cwd))
}

/// Komutu açık kabukta, kabuk yoksa ya da komutu hiç almadıysa `cold` ile yeni kabukta çalıştırır; asla ikisinde birden değil.
fn run_ps(
    worker: Option<WarmPsWorker>,
    cmd: &str,
    cwd: &Path,
    cold: impl FnOnce() -> Result<PsOutput, String>,
) -> Result<(bool, i32, String, String, bool), String> {
    if let Some(mut worker) = worker {
        let timeout = Duration::from_secs(WARM_PS_DEFAULT_TIMEOUT_SECS);
        match worker.exec(cmd, cwd, timeout) {
            Ok((ok, rc, out, err)) => {
                if let Ok(mut slot) = global_warm_ps().lock() {
                    if slot.is_none() && matches!(worker.child.try_wait(), Ok(None)) {
                        *slot = Some(worker);
                    } else {
                        worker.kill_quiet();
                    }
                } else {
                    worker.kill_quiet();
                }
                return Ok((ok, rc, out, err, true));
            }
            Err(failure) => {
                worker.kill_quiet();
                match failure {
                    PsFailure::Sent(message) => return Err(message),
                    PsFailure::NotSent(message) => eprintln!("[minus] {message}; yeni kabuk açılıyor"),
                }
            }
        }
    }
    cold().map(|(ok, rc, out, err)| (ok, rc, out, err, false))
}

/// Tek komutluk yeni kabuk (Job Object + zaman aşımı + sınırlı pipe okuma).
fn run_cold_ps(cmd: &str, cwd: &Path) -> Result<PsOutput, String> {
    let timeout = Duration::from_secs(WARM_PS_DEFAULT_TIMEOUT_SECS);
    let full = format!("[Console]::OutputEncoding=[Text.Encoding]::UTF8; $OutputEncoding=[Text.Encoding]::UTF8; {cmd}\n\
         $__minus_ok=$?; if ($LASTEXITCODE) {{ exit $LASTEXITCODE }}; if (-not $__minus_ok -and $null -eq $LASTEXITCODE) {{ exit 1 }}; exit 0");
    let mut ps_cmd = Command::new("powershell.exe");
    ps_cmd
        .args(["-NoLogo", "-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &full])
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
    let _ = minus_core::assign_shell_to_job(&child);
    let stdout_handle = child.stdout.take().map(|p| read_pipe_bounded(p, MAX_PS_OUTPUT_BYTES));
    let stderr_handle = child.stderr.take().map(|p| read_pipe_bounded(p, MAX_PS_OUTPUT_BYTES));
    let deadline = std::time::Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => {
                if std::time::Instant::now() >= deadline {
                    kill_process_tree(&mut child);
                    return Err(format!("Soğuk PS zaman aşımı ({} sn)", timeout.as_secs()));
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(e) => {
                kill_process_tree(&mut child);
                return Err(e.to_string());
            }
        }
    };
    let stdout_bytes = stdout_handle.and_then(|h| h.join().ok()).unwrap_or_default();
    let stderr_bytes = stderr_handle.and_then(|h| h.join().ok()).unwrap_or_default();
    let stdout = String::from_utf8_lossy(&stdout_bytes).to_string();
    let stderr = String::from_utf8_lossy(&stderr_bytes).to_string();
    Ok((status.success(), status.code().unwrap_or(-1), stdout, stderr))
}

fn validate_shell_cwd(raw_cwd: Option<&str>, root: &Path) -> Result<PathBuf, String> {
    // `cmd` ve .bat dosyaları `\\?\C:\…` klasöründe çalışamaz, sessizce C:\Windows'a düşer.
    let plain = |p: &Path| match p.to_str().and_then(|s| s.strip_prefix(r"\\?\")) {
        Some(rest) => rest.strip_prefix(r"UNC\").map_or_else(|| PathBuf::from(rest), |share| PathBuf::from(format!(r"\\{share}"))),
        None => p.to_path_buf(),
    };
    let canon_root = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let Some(raw) = raw_cwd.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(plain(&canon_root));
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
    Ok(plain(&canon))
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

/// Gömülü arayüz dosyaları. Olmayan bir uç arayüz sayfasıyla "başarılı" görünmesin diye 404 alır.
pub(super) async fn serve_static(uri: axum::http::Uri) -> Response {
    let served_path = match uri.path().trim_start_matches('/') {
        "" => "index.html",
        path => path,
    };
    let Some(bytes) = get_embedded_asset(served_path) else {
        let error = format!("Böyle bir adres yok: {}", uri.path());
        return (StatusCode::NOT_FOUND, Json(json!({ "ok": false, "error": error }))).into_response();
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
    use super::*;

    /// PowerShell yerine, hazırlık satırını okuyup komut gelene kadar bekleyen ve sonra `then` çalıştıran kabuk.
    #[cfg(windows)]
    fn fake_shell(then: &str) -> WarmPsWorker {
        let mut cmd = Command::new("cmd.exe");
        cmd.args(["/Q", "/C", &format!("set /p a=& ping -n 2 127.0.0.1 >nul & {then}")])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null());
        WarmPsWorker::start(cmd).unwrap()
    }

    #[cfg(windows)]
    #[test]
    fn a_command_that_closes_the_shell_is_not_run_twice() {
        let cwd = std::env::temp_dir();
        let result = run_ps(Some(fake_shell("echo eklendi& exit 3")), "Add-Content x; exit 3", &cwd, || panic!("komut ikinci kez çalıştı"));
        let (ok, rc, out, _, warm) = result.unwrap();
        assert_eq!((ok, rc, out.trim(), warm), (false, 3, "eklendi", true));
        // Komutu hiç almamış kabuğun yerine yenisi açılır.
        let mut dead = fake_shell("exit 0");
        dead.kill_quiet();
        let _ = dead.child.wait();
        let cold = run_ps(Some(dead), "dir", &cwd, || Ok((true, 0, "soğuk".into(), String::new()))).unwrap();
        assert_eq!(cold.2, "soğuk");
    }

    #[cfg(windows)]
    #[test]
    fn a_failed_console_command_is_not_reported_as_done() {
        let cwd = std::env::temp_dir();
        for (cmd, want) in [("Get-Item C:/olmayan_dosya", 1), ("cmd /c exit 3", 3), ("throw 'x'", 1), ("'tamam' # not", 0), ("cmd /c 'echo uyari 1>&2'", 0), ("Get-Item C:/olmayan_dosya; 'devam'", 0)] {
            let (ok, rc, _, _, _) = run_ps(WarmPsWorker::spawn_new().ok(), cmd, &cwd, || panic!("açık kabuk bekleniyordu")).unwrap();
            assert_eq!((ok, rc), (want == 0, want), "açık kabuk: {cmd}");
            let (ok, rc, _, _) = run_cold_ps(cmd, &cwd).unwrap();
            assert_eq!((ok, rc), (want == 0, want), "yeni kabuk: {cmd}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn the_console_starts_in_a_folder_that_cmd_accepts() {
        let dir = fs::canonicalize(std::env::temp_dir()).unwrap();
        assert!(dir.to_string_lossy().starts_with(r"\\?\"), "{}", dir.display());
        for cwd in [validate_shell_cwd(None, &dir).unwrap(), validate_shell_cwd(Some("."), &dir).unwrap()] {
            assert!(!cwd.to_string_lossy().starts_with(r"\\"), "{}", cwd.display());
            assert!(cwd.is_dir());
        }
    }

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


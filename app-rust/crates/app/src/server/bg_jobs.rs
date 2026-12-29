use super::*;
use std::io::Read;
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;

const MAX_BG_OUTPUT_BYTES: usize = 1024 * 1024;
const MAX_BG_JOBS_RETAINED: usize = 48;

struct BgJob {
    id: String,
    command: String,
    cwd: String,
    pid: u32,
    started_ms: i64,
    session_id: Option<String>,
    recall_notified: Mutex<bool>,
    finished_ms: Mutex<Option<i64>>,
    status: Mutex<String>,
    exit_code: Mutex<Option<i32>>,
    output: Arc<Mutex<String>>,
    child: Mutex<Option<Child>>,
}

static BG_JOBS: OnceLock<Mutex<HashMap<String, Arc<BgJob>>>> = OnceLock::new();
static BG_RECALLS: OnceLock<Mutex<HashMap<String, Vec<String>>>> = OnceLock::new();
static BG_JOB_SEQ: AtomicU64 = AtomicU64::new(1);
static BG_RECALL_SEQ: AtomicU64 = AtomicU64::new(0);

#[allow(dead_code)]
pub(super) fn clear_pending_bg_recalls(sid: &str) {
    if sid.is_empty() {
        return;
    }
    if let Some(m) = BG_RECALLS.get() {
        let mut g = m.lock().unwrap_or_else(|e| e.into_inner());
        g.remove(sid);
    }
}

pub(super) fn kill_all_bg_jobs() {
    if let Some(m) = BG_JOBS.get() {
        let jobs: Vec<Arc<BgJob>> = m.lock().unwrap_or_else(|e| e.into_inner()).values().cloned().collect();
        for job in jobs {
            if let Ok(mut cg) = job.child.lock()
                && let Some(mut ch) = cg.take() {
                    let _ = ch.kill();
                    let _ = ch.wait();
                }
        }
    }
}

pub(super) fn bg_telemetry_snapshot() -> (usize, u64, Vec<Value>) {
    let jobs: Vec<Arc<BgJob>> = jobs_map()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .values()
        .cloned()
        .collect();
    let mut running = 0usize;
    let mut list = Vec::with_capacity(jobs.len());
    for j in jobs {
        refresh_job_status(&j);
        let st = j.status.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if st == "running" {
            running += 1;
        }
        let exit_code = *j.exit_code.lock().unwrap_or_else(|e| e.into_inner());
        let end_ms = j
            .finished_ms
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .unwrap_or_else(now_ms);
        let elapsed_ms = end_ms.saturating_sub(j.started_ms).max(0);
        list.push(json!({
            "job_id": j.id,
            "status": st,
            "started_ms": j.started_ms,
            "elapsed_ms": elapsed_ms,
            "exit_code": exit_code
        }));
    }
    (running, BG_RECALL_SEQ.load(Ordering::Relaxed), list)
}

fn jobs_map() -> &'static Mutex<HashMap<String, Arc<BgJob>>> {
    BG_JOBS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn recalls_map() -> &'static Mutex<HashMap<String, Vec<String>>> {
    BG_RECALLS.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(super) fn take_pending_bg_recalls(sid: &str) -> Vec<String> {
    let mut map = recalls_map().lock().unwrap_or_else(|e| e.into_inner());
    map.remove(sid).unwrap_or_default()
}

pub(super) fn append_shared_output(buf: &Arc<Mutex<String>>, chunk: &str) {
    if chunk.is_empty() {
        return;
    }
    let mut out = buf.lock().unwrap_or_else(|e| e.into_inner());
    out.push_str(chunk);
    if out.len() > MAX_BG_OUTPUT_BYTES {
        let mut cut = out.len() - MAX_BG_OUTPUT_BYTES;
        while cut < out.len() && !out.is_char_boundary(cut) {
            cut += 1;
        }
        out.drain(..cut);
    }
}

fn append_job_output(job: &BgJob, chunk: &str) {
    append_shared_output(&job.output, chunk);
}

fn spawn_pipe_reader<R: Read + Send + 'static>(mut reader: R, job: Arc<BgJob>, is_stderr: bool) {
    std::thread::spawn(move || {
        let mut buf = [0u8; 4096];
        let mut first_err = true;
        loop {
            match reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    let text = String::from_utf8_lossy(&buf[..n]);
                    if is_stderr {
                        let cleaned = hooks::strip_ps_error_noise(&text);
                        if !cleaned.trim().is_empty() {
                            if first_err {
                                append_job_output(&job, "\n[STDERR]\n");
                                first_err = false;
                            }
                            append_job_output(&job, &cleaned);
                        }
                    } else {
                        append_job_output(&job, &text);
                    }
                }
                Err(_) => break,
            }
        }
    });
}

fn refresh_job_status(job: &BgJob) {
    let mut child_guard = job.child.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(child) = child_guard.as_mut()
        && let Ok(Some(exit_status)) = child.try_wait() {
            let code = exit_status.code();
            *job.exit_code.lock().unwrap_or_else(|e| e.into_inner()) = code;
            *job.finished_ms.lock().unwrap_or_else(|e| e.into_inner()) = Some(now_ms());
            let mut st = job.status.lock().unwrap_or_else(|e| e.into_inner());
            if *st != "killed" {
                *st = if code == Some(0) {
                    "done".to_string()
                } else {
                    "failed".to_string()
                };
            }
            *child_guard = None;
        }
}

fn tail_utf8_chars(s: &str, max_chars: usize) -> String {
    let total = s.chars().count();
    if total <= max_chars {
        return s.to_string();
    }
    let skip = total - max_chars;
    let tail: String = s.chars().skip(skip).collect();
    format!("...[önceki {} karakter kırpıldı]...\n{}", skip, tail)
}

fn prune_finished_jobs(map: &mut HashMap<String, Arc<BgJob>>) {
    if map.len() <= MAX_BG_JOBS_RETAINED {
        return;
    }
    let mut finished: Vec<(String, i64)> = map
        .iter()
        .filter_map(|(id, j)| {
            let st = j.status.lock().unwrap_or_else(|e| e.into_inner()).clone();
            if st != "running" {
                Some((id.clone(), j.started_ms))
            } else {
                None
            }
        })
        .collect();
    finished.sort_by_key(|(_, ts)| *ts);
    let to_remove = map.len().saturating_sub(MAX_BG_JOBS_RETAINED);
    for (id, _) in finished.into_iter().take(to_remove) {
        map.remove(&id);
    }
}

fn spawn_completion_watcher(job: Arc<BgJob>, state_opt: Option<Arc<AppState>>) {
    let Some(sid) = job.session_id.clone() else { return };
    let Some(state) = state_opt else { return };
    let rt_handle = tokio::runtime::Handle::try_current().ok();
    std::thread::spawn(move || {
        loop {
            refresh_job_status(&job);
            let st = job.status.lock().unwrap_or_else(|e| e.into_inner()).clone();
            if st != "running" {
                if st == "killed" {
                    return;
                }
                let mut notified = job.recall_notified.lock().unwrap_or_else(|e| e.into_inner());
                if *notified {
                    return;
                }
                *notified = true;
                drop(notified);

                std::thread::sleep(Duration::from_millis(120));
                let exit_code = *job.exit_code.lock().unwrap_or_else(|e| e.into_inner());
                let end_ms = job
                    .finished_ms
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .unwrap_or_else(now_ms);
                let elapsed_ms = end_ms.saturating_sub(job.started_ms).max(0);
                let raw_out = job.output.lock().unwrap_or_else(|e| e.into_inner()).clone();
                let tail = tail_utf8_chars(raw_out.trim_end(), 4000);
                let recall_msg = format!(
                    "[Arka Plan İşi Tamamlandı: {}] durum={}, çıkış={:?}, süre={}ms\nKomut: {}\nÇıktı:\n{}",
                    job.id, st, exit_code, elapsed_ms, job.command, tail
                );

                // Atomik kilit sırası (active_streams -> BG_RECALLS) ile kayıp recall yarışını önle.
                let pushed_to_active = {
                    let streams = state.active_streams.lock().unwrap_or_else(|e| e.into_inner());
                    let is_streaming_now = streams
                        .get(&sid)
                        .map(|j| j.inner.lock().map(|g| !g.done).unwrap_or(false))
                        .unwrap_or(false);
                    if is_streaming_now {
                        let mut rmap = recalls_map().lock().unwrap_or_else(|e| e.into_inner());
                        rmap.entry(sid.clone()).or_default().push(recall_msg.clone());
                        BG_RECALL_SEQ.fetch_add(1, Ordering::Relaxed);
                        true
                    } else {
                        false
                    }
                };

                if !pushed_to_active {
                    // Silinmiş oturuma recall gönderip hayalet oturum oluşturma.
                    if !session_exists_in_db(&state.paths.session_db, &sid) {
                        return;
                    }
                    BG_RECALL_SEQ.fetch_add(1, Ordering::Relaxed);
                    let port = crate::server::actual_web_port().unwrap_or(state.paths.web_port);
                    let url = format!("http://127.0.0.1:{port}/api/sessions/{sid}/send");
                    let http = state.http.clone();
                    let payload = json!({
                        "content": recall_msg,
                        "web_enabled": false,
                        "reasoning_effort": "low"
                    });
                    if let Some(ref handle) = rt_handle {
                        handle.spawn(async move {
                            let _ = http.post(&url).json(&payload).send().await;
                        });
                    } else if let Ok(handle) = tokio::runtime::Handle::try_current() {
                        handle.spawn(async move {
                            let _ = http.post(&url).json(&payload).send().await;
                        });
                    } else if let Ok(rt) = tokio::runtime::Runtime::new() {
                        rt.block_on(async move {
                            let _ = http.post(&url).json(&payload).send().await;
                        });
                    }
                }
                return;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    });
}

pub(super) fn promote_child_to_bg_job(
    state_opt: Option<&Arc<AppState>>,
    sid: Option<&str>,
    cmd_str: &str,
    cwd: &Path,
    child: Child,
    shared_output: Arc<Mutex<String>>,
    started_ms: i64,
) -> (String, u32) {
    let pid = child.id();
    let seq = BG_JOB_SEQ.fetch_add(1, Ordering::Relaxed);
    let job_id = format!("job_{seq}");
    let job = Arc::new(BgJob {
        id: job_id.clone(),
        command: cmd_str.to_string(),
        cwd: cwd.display().to_string(),
        pid,
        started_ms,
        session_id: sid.map(String::from),
        recall_notified: Mutex::new(false),
        finished_ms: Mutex::new(None),
        status: Mutex::new("running".to_string()),
        exit_code: Mutex::new(None),
        output: shared_output,
        child: Mutex::new(Some(child)),
    });
    // Pipe okuyucuları zaten başlatılmış olabilir; yoksa al ve bağla
    {
        let mut cg = job.child.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(ch) = cg.as_mut() {
            if let Some(out_r) = ch.stdout.take() {
                spawn_pipe_reader(out_r, job.clone(), false);
            }
            if let Some(err_r) = ch.stderr.take() {
                spawn_pipe_reader(err_r, job.clone(), true);
            }
        }
    }
    let mut map = jobs_map().lock().unwrap_or_else(|e| e.into_inner());
    prune_finished_jobs(&mut map);
    map.insert(job_id.clone(), job.clone());
    drop(map);
    spawn_completion_watcher(job, state_opt.cloned());
    (job_id, pid)
}

pub(super) fn try_exec_bg_job_tool(state: &AppState, name: &str, args: &Value) -> Option<String> {
    try_exec_bg_job_tool_with_ctx(None, Some(state), None, name, args)
}

pub(super) fn try_exec_bg_job_tool_with_ctx(
    state_arc: Option<&Arc<AppState>>,
    state_ref: Option<&AppState>,
    sid: Option<&str>,
    name: &str,
    args: &Value,
) -> Option<String> {
    let state = state_arc.map(|a| a.as_ref()).or(state_ref)?;
    match name {
        "run_background_job" => {
            let cmd_str = args
                .get("command")
                .or_else(|| args.get("cmd"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            if cmd_str.is_empty() {
                return Some(json!({ "ok": false, "error": "command gerekli" }).to_string());
            }
            if let Err(reason) = guard::check_command(cmd_str) {
                return Some(json!({ "ok": false, "error": format!("Güvenlik engeli: {reason}") }).to_string());
            }
            if let Err(reason) = crate::v4::system::global_self_kill_guard()
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .check_shell_command(cmd_str)
            {
                return Some(json!({ "ok": false, "error": format!("Güvenlik engeli: {reason}") }).to_string());
            }
            if let Err(reason) = state.supervisor.check_shell_command(cmd_str) {
                return Some(json!({ "ok": false, "error": format!("Güvenlik engeli: {reason}") }).to_string());
            }
            const MAX_CONCURRENT_BG_JOBS: usize = 8;
            {
                let running_cnt = jobs_map()
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .values()
                    .filter(|j| {
                        refresh_job_status(j);
                        *j.status.lock().unwrap_or_else(|e| e.into_inner()) == "running"
                    })
                    .count();
                if running_cnt >= MAX_CONCURRENT_BG_JOBS {
                    return Some(
                        json!({
                            "ok": false,
                            "error": format!("Eşzamanlı arka plan işi sınırına ({MAX_CONCURRENT_BG_JOBS}) ulaşıldı; önce bitenleri bekleyin veya stop_background_job ile durdurun.")
                        })
                        .to_string(),
                    );
                }
            }
            let cwd = args
                .get("cwd")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
                .map(PathBuf::from)
                .unwrap_or_else(|| state.paths.root.clone());
            if is_protected_windows_path(&cwd) {
                return Some(json!({ "ok": false, "error": "Güvenlik engeli: korumalı sistem dizininde arka plan işi başlatılamaz." }).to_string());
            }

            let full_cmd = format!(
                "[Console]::OutputEncoding=[Text.Encoding]::UTF8; $OutputEncoding=[Text.Encoding]::UTF8; {cmd_str}"
            );
            let mut cmd = Command::new("powershell.exe");
            cmd.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &full_cmd])
                .current_dir(&cwd)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            if let Some(s) = sid.filter(|v| !v.trim().is_empty()) {
                cmd.env("MINUS_SESSION_ID", s);
            }
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                cmd.creation_flags(0x0800_0000);
            }

            match cmd.spawn() {
                Ok(mut child) => {
                    let _ = minus_core::assign_child_to_global_job(&child);
                    let pid = child.id();
                    let seq = BG_JOB_SEQ.fetch_add(1, Ordering::Relaxed);
                    let job_id = format!("job_{seq}");
                    let stdout_pipe = child.stdout.take();
                    let stderr_pipe = child.stderr.take();
                    let job = Arc::new(BgJob {
                        id: job_id.clone(),
                        command: cmd_str.to_string(),
                        cwd: cwd.display().to_string(),
                        pid,
                        started_ms: now_ms(),
                        session_id: sid.map(String::from),
                        recall_notified: Mutex::new(false),
                        finished_ms: Mutex::new(None),
                        status: Mutex::new("running".to_string()),
                        exit_code: Mutex::new(None),
                        output: Arc::new(Mutex::new(String::new())),
                        child: Mutex::new(Some(child)),
                    });
                    if let Some(out_r) = stdout_pipe {
                        spawn_pipe_reader(out_r, job.clone(), false);
                    }
                    if let Some(err_r) = stderr_pipe {
                        spawn_pipe_reader(err_r, job.clone(), true);
                    }
                    let mut map = jobs_map().lock().unwrap_or_else(|e| e.into_inner());
                    prune_finished_jobs(&mut map);
                    map.insert(job_id.clone(), job.clone());
                    drop(map);
                    spawn_completion_watcher(job, state_arc.cloned());
                    Some(
                        json!({
                            "ok": true,
                            "job_id": job_id,
                            "pid": pid,
                            "status": "running",
                            "recall": sid.is_some(),
                            "cwd": cwd.display().to_string(),
                            "command": cmd_str
                        })
                        .to_string(),
                    )
                }
                Err(e) => Some(json!({ "ok": false, "error": format!("Başlatma hatası: {e}") }).to_string()),
            }
        }
        "view_background_job" => {
            let job_id = args
                .get("job_id")
                .or_else(|| args.get("id"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            if job_id.is_empty() {
                return Some(json!({ "ok": false, "error": "job_id gerekli" }).to_string());
            }
            let wait_ms = args
                .get("wait_ms")
                .and_then(|v| v.as_u64())
                .unwrap_or(0)
                .min(10_000);
            let tail_chars = args
                .get("tail_chars")
                .and_then(|v| v.as_u64())
                .unwrap_or(8000)
                .clamp(500, 32_000) as usize;

            let job_opt = {
                let map = jobs_map().lock().unwrap_or_else(|e| e.into_inner());
                map.get(job_id).cloned()
            };
            let Some(job) = job_opt else {
                return Some(json!({ "ok": false, "error": format!("Arka plan işi bulunamadı: {job_id}") }).to_string());
            };

            if wait_ms > 0 {
                let deadline = std::time::Instant::now() + Duration::from_millis(wait_ms);
                while std::time::Instant::now() < deadline {
                    refresh_job_status(&job);
                    if *job.status.lock().unwrap_or_else(|e| e.into_inner()) != "running" {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
            }
            refresh_job_status(&job);

            let status = job.status.lock().unwrap_or_else(|e| e.into_inner()).clone();
            let exit_code = *job.exit_code.lock().unwrap_or_else(|e| e.into_inner());
            let end_ms = job
                .finished_ms
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .unwrap_or_else(now_ms);
            let elapsed_ms = end_ms.saturating_sub(job.started_ms).max(0);
            let out_raw = job.output.lock().unwrap_or_else(|e| e.into_inner()).clone();
            let output = tail_utf8_chars(out_raw.trim_end(), tail_chars);

            Some(
                json!({
                    "ok": true,
                    "job_id": job.id,
                    "pid": job.pid,
                    "status": status,
                    "exit_code": exit_code,
                    "elapsed_ms": elapsed_ms,
                    "cwd": job.cwd,
                    "command": job.command,
                    "output": output
                })
                .to_string(),
            )
        }
        "list_background_jobs" => {
            let jobs: Vec<Arc<BgJob>> = {
                let map = jobs_map().lock().unwrap_or_else(|e| e.into_inner());
                map.values().cloned().collect()
            };
            let mut items: Vec<Value> = Vec::with_capacity(jobs.len());
            for job in jobs {
                refresh_job_status(&job);
                let status = job.status.lock().unwrap_or_else(|e| e.into_inner()).clone();
                let exit_code = *job.exit_code.lock().unwrap_or_else(|e| e.into_inner());
                let end_ms = job
                    .finished_ms
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .unwrap_or_else(now_ms);
                items.push(json!({
                    "job_id": job.id,
                    "pid": job.pid,
                    "status": status,
                    "exit_code": exit_code,
                    "elapsed_ms": end_ms.saturating_sub(job.started_ms).max(0),
                    "cwd": job.cwd,
                    "command": truncate_utf8_chars(&job.command, 200)
                }));
            }
            items.sort_by(|a, b| {
                let sa = a.get("job_id").and_then(|v| v.as_str()).unwrap_or("");
                let sb = b.get("job_id").and_then(|v| v.as_str()).unwrap_or("");
                sa.cmp(sb)
            });
            Some(
                json!({
                    "ok": true,
                    "count": items.len(),
                    "jobs": items
                })
                .to_string(),
            )
        }
        "stop_background_job" | "kill_background_job" => {
            let job_id = args
                .get("job_id")
                .or_else(|| args.get("id"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            if job_id.is_empty() {
                return Some(json!({ "ok": false, "error": "job_id gerekli" }).to_string());
            }
            let job_opt = {
                let map = jobs_map().lock().unwrap_or_else(|e| e.into_inner());
                map.get(job_id).cloned()
            };
            let Some(job) = job_opt else {
                return Some(json!({ "ok": false, "error": format!("Arka plan işi bulunamadı: {job_id}") }).to_string());
            };

            let pid = job.pid;
            // Önce doğrudan Win32 TerminateProcess (child.kill) ile ana süreci anında durdur;
            // ardından olası alt süreç ağacını temizlemek için taskkill /F /T'yi bloklamadan tetikle.
            let mut child_guard = job.child.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(mut child) = child_guard.take() {
                let _ = child.kill();
                let _ = child.wait();
            }
            drop(child_guard);
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                let mut tk = Command::new("taskkill");
                tk.args(["/F", "/T", "/PID", &pid.to_string()])
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .creation_flags(0x0800_0000);
                let _ = tk.spawn();
            }
            *job.recall_notified.lock().unwrap_or_else(|e| e.into_inner()) = true;
            *job.status.lock().unwrap_or_else(|e| e.into_inner()) = "killed".to_string();
            *job.finished_ms.lock().unwrap_or_else(|e| e.into_inner()) = Some(now_ms());

            Some(
                json!({
                    "ok": true,
                    "job_id": job.id,
                    "pid": pid,
                    "status": "killed"
                })
                .to_string(),
            )
        }
        _ => None,
    }
}

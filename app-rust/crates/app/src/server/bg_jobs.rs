use super::*;
use std::io::Read;
use std::process::Child;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::OnceLock;

const MAX_BG_OUTPUT_BYTES: usize = 1024 * 1024;
const MAX_BG_JOBS_RETAINED: usize = 48;
const MAX_CONCURRENT_BG_JOBS: usize = 8;
const MAX_BG_RECALLS_PER_SESSION: usize = 16;
const MAX_BG_RECALL_SESSIONS: usize = 64;

static ACTIVE_BG_SLOTS: AtomicUsize = AtomicUsize::new(0);

struct BgSlotGuard;

impl BgSlotGuard {
    fn try_acquire(limit: usize) -> Option<Self> {
        ACTIVE_BG_SLOTS
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |cur| {
                if cur < limit {
                    Some(cur + 1)
                } else {
                    None
                }
            })
            .ok()
            .map(|_| Self)
    }
}

impl Drop for BgSlotGuard {
    fn drop(&mut self) {
        ACTIVE_BG_SLOTS.fetch_sub(1, Ordering::SeqCst);
    }
}

#[cfg(windows)]
struct PerJobHandle(usize);

#[cfg(windows)]
impl PerJobHandle {
    fn create_and_assign(child: &Child) -> Option<Self> {
        use std::os::windows::io::AsRawHandle;
        use windows::Win32::Foundation::{CloseHandle, HANDLE};
        use windows::Win32::System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
            SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        };
        unsafe {
            let job = CreateJobObjectW(None, None).ok()?;
            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            if SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const std::ffi::c_void,
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
            .is_err()
            {
                let _ = CloseHandle(job);
                return None;
            }
            let proc_handle = HANDLE(child.as_raw_handle());
            if AssignProcessToJobObject(job, proc_handle).is_err() {
                let _ = CloseHandle(job);
                return None;
            }
            Some(Self(job.0 as usize))
        }
    }

    fn terminate(&self) {
        use windows::Win32::Foundation::HANDLE;
        use windows::Win32::System::JobObjects::TerminateJobObject;
        if self.0 != 0 {
            unsafe {
                let _ = TerminateJobObject(HANDLE(self.0 as *mut std::ffi::c_void), 1);
            }
        }
    }
}

#[cfg(windows)]
impl Drop for PerJobHandle {
    fn drop(&mut self) {
        use windows::Win32::Foundation::{CloseHandle, HANDLE};
        if self.0 != 0 {
            unsafe {
                let _ = CloseHandle(HANDLE(self.0 as *mut std::ffi::c_void));
            }
            self.0 = 0;
        }
    }
}

#[cfg(not(windows))]
struct PerJobHandle;

#[cfg(not(windows))]
impl PerJobHandle {
    fn create_and_assign(_child: &Child) -> Option<Self> {
        None
    }
    fn terminate(&self) {}
}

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
    job_handle: Mutex<Option<PerJobHandle>>,
    slot_guard: Mutex<Option<BgSlotGuard>>,
}

static BG_JOBS: OnceLock<Mutex<HashMap<String, Arc<BgJob>>>> = OnceLock::new();
static BG_RECALLS: OnceLock<Mutex<HashMap<String, Vec<String>>>> = OnceLock::new();
static BG_JOB_SEQ: AtomicU64 = AtomicU64::new(1);
static BG_RECALL_SEQ: AtomicU64 = AtomicU64::new(0);

pub(super) fn clear_pending_bg_recalls(sid: &str) {
    if sid.is_empty() {
        return;
    }
    if let Some(m) = BG_RECALLS.get() {
        let mut g = m.lock().unwrap_or_else(|e| e.into_inner());
        g.remove(sid);
    }
}

fn push_bg_recall_capped(map: &mut HashMap<String, Vec<String>>, sid: &str, msg: String) {
    if !map.contains_key(sid)
        && map.len() >= MAX_BG_RECALL_SESSIONS
        && let Some(evict_key) = map.keys().next().cloned()
    {
        map.remove(&evict_key);
    }
    let entry = map.entry(sid.to_string()).or_default();
    if entry.len() >= MAX_BG_RECALLS_PER_SESSION {
        let excess = entry.len() + 1 - MAX_BG_RECALLS_PER_SESSION;
        entry.drain(..excess);
    }
    entry.push(msg);
}

fn terminate_job_process(job: &BgJob) {
    // Ağaç, kök süreç yaşarken yürünür; kök önce ölürse alt süreçlere ulaşılamaz.
    if let Ok(mut cg) = job.child.lock()
        && let Some(mut ch) = cg.take()
    {
        minus_core::kill_process_tree(&mut ch);
    }
    if let Ok(mut jg) = job.job_handle.lock()
        && let Some(jh) = jg.take()
    {
        jh.terminate();
    }
    if let Ok(mut sg) = job.slot_guard.lock() {
        let _ = sg.take();
    }
}

pub(super) fn kill_all_bg_jobs() {
    if let Some(m) = BG_JOBS.get() {
        let jobs: Vec<Arc<BgJob>> = m.lock().unwrap_or_else(|e| e.into_inner()).values().cloned().collect();
        for job in jobs {
            *job.recall_notified.lock().unwrap_or_else(|e| e.into_inner()) = true;
            *job.status.lock().unwrap_or_else(|e| e.into_inner()) = "killed".to_string();
            *job.finished_ms.lock().unwrap_or_else(|e| e.into_inner()) = Some(now_ms());
            terminate_job_process(&job);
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

/// UI'daki "Arka plan görevleri" paneli için gerçek arka plan işlerini döndürür.
pub(crate) fn list_bg_jobs_for_ui() -> Vec<Value> {
    let jobs: Vec<Arc<BgJob>> = jobs_map()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .values()
        .cloned()
        .collect();
    let mut list = Vec::with_capacity(jobs.len());
    for j in jobs {
        refresh_job_status(&j);
        let st = j.status.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let exit_code = *j.exit_code.lock().unwrap_or_else(|e| e.into_inner());
        let end_ms = j
            .finished_ms
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .unwrap_or_else(now_ms);
        let elapsed_ms = end_ms.saturating_sub(j.started_ms).max(0);
        list.push(json!({
            "id": j.id,
            "job_id": j.id,
            "tool_name": "run_background_job",
            "command": j.command,
            "cwd": j.cwd,
            "pid": j.pid,
            "status": st,
            "started_at_ms": j.started_ms,
            "elapsed_ms": elapsed_ms,
            "exit_code": exit_code,
            "source": "bg_job"
        }));
    }
    list.sort_by(|a, b| {
        let ar = if a.get("status").and_then(|v| v.as_str()) == Some("running") { 1 } else { 0 };
        let br = if b.get("status").and_then(|v| v.as_str()) == Some("running") { 1 } else { 0 };
        br.cmp(&ar).then_with(|| {
            let at = a.get("started_at_ms").and_then(|v| v.as_i64()).unwrap_or(0);
            let bt = b.get("started_at_ms").and_then(|v| v.as_i64()).unwrap_or(0);
            bt.cmp(&at)
        })
    });
    list
}

/// Verilen job_id'ye ait arka plan işini süreç ağacıyla birlikte durdurur.
pub(crate) fn stop_bg_job_by_id(job_id: &str) -> bool {
    let trimmed = job_id.trim();
    if trimmed.is_empty() {
        return false;
    }
    let job_opt = {
        let map = jobs_map().lock().unwrap_or_else(|e| e.into_inner());
        map.get(trimmed).cloned()
    };
    let Some(job) = job_opt else {
        return false;
    };
    *job.recall_notified.lock().unwrap_or_else(|e| e.into_inner()) = true;
    *job.status.lock().unwrap_or_else(|e| e.into_inner()) = "killed".to_string();
    *job.finished_ms.lock().unwrap_or_else(|e| e.into_inner()) = Some(now_ms());
    terminate_job_process(&job);
    true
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

fn decode_utf8_streaming(pending: &mut Vec<u8>, chunk: &[u8], eof: bool) -> String {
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

fn spawn_pipe_reader<R: Read + Send + 'static>(mut reader: R, job: Arc<BgJob>, is_stderr: bool) {
    std::thread::spawn(move || {
        let mut buf = [0u8; 4096];
        let mut pending = Vec::new();
        let mut first_err = true;
        loop {
            match reader.read(&mut buf) {
                Ok(0) => {
                    let tail = decode_utf8_streaming(&mut pending, &[], true);
                    if !tail.is_empty() {
                        if is_stderr {
                            let cleaned = hooks::strip_ps_error_noise(&tail);
                            if !cleaned.trim().is_empty() {
                                if first_err {
                                    append_job_output(&job, "\n[STDERR]\n");
                                }
                                append_job_output(&job, &cleaned);
                            }
                        } else {
                            append_job_output(&job, &tail);
                        }
                    }
                    break;
                }
                Ok(n) => {
                    let text = decode_utf8_streaming(&mut pending, &buf[..n], false);
                    if text.is_empty() {
                        continue;
                    }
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
            if let Ok(mut sg) = job.slot_guard.lock() {
                let _ = sg.take();
            }
            if let Ok(mut jg) = job.job_handle.lock() {
                let _ = jg.take();
            }
        }
}

/// Bitmiş ancak henüz sorgulanmamış arka plan işlerini tarayıp slot ve Job handle'larını serbest bırakır.
fn reap_finished_bg_jobs() {
    let jobs: Vec<Arc<BgJob>> = jobs_map()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .values()
        .cloned()
        .collect();
    for job in jobs {
        refresh_job_status(&job);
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
                        push_bg_recall_capped(&mut rmap, &sid, recall_msg.clone());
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
                    let internal_tok = crate::v4::auth_mw::internal_recall_token();
                    let payload = json!({
                        "content": recall_msg,
                        "web_enabled": false,
                        "reasoning_effort": "low"
                    });
                    let send_req = async move {
                        let _ = http
                            .post(&url)
                            .header(crate::v4::auth_mw::INTERNAL_RECALL_HEADER, internal_tok)
                            .json(&payload)
                            .send()
                            .await;
                    };
                    if let Some(ref handle) = rt_handle {
                        handle.spawn(send_req);
                    } else if let Ok(handle) = tokio::runtime::Handle::try_current() {
                        handle.spawn(send_req);
                    } else if let Ok(rt) = tokio::runtime::Runtime::new() {
                        rt.block_on(send_req);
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
    let per_job = PerJobHandle::create_and_assign(&child);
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
        job_handle: Mutex::new(per_job),
        slot_guard: Mutex::new(None),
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
            let slot_guard = match BgSlotGuard::try_acquire(MAX_CONCURRENT_BG_JOBS) {
                Some(g) => g,
                None => {
                    // Bitmiş ama view/list çağrılmadığı için slotunu tutan işleri süpür ve tekrar dene.
                    reap_finished_bg_jobs();
                    let Some(g) = BgSlotGuard::try_acquire(MAX_CONCURRENT_BG_JOBS) else {
                        return Some(
                            json!({
                                "ok": false,
                                "error": format!("Eşzamanlı arka plan işi sınırına ({MAX_CONCURRENT_BG_JOBS}) ulaşıldı; önce bitenleri bekleyin veya stop_background_job ile durdurun.")
                            })
                            .to_string(),
                        );
                    };
                    g
                }
            };
            let cwd = match resolve_command_cwd(state, sid, args) {
                Ok(p) => p,
                Err(e) => return Some(json!({ "ok": false, "error": e }).to_string()),
            };

            let mut cmd = super::shell_host::command(cmd_str, &cwd, sid);

            match cmd.spawn() {
                Ok(mut child) => {
                    // KRİTİK (Windows iç içe Job Object sırası): Önce süreç-geneli GLOBAL_JOB
                    // atanmalı, ardından iş-başına PerJobHandle alt-job olarak bağlanmalıdır.
                    // Tersi yapılırsa ilk işin PerJobHandle'ı GLOBAL_JOB'un üst-job'ı olur ve
                    // o iş bittiğinde CloseHandle(PerJobHandle) tüm GLOBAL_JOB çocuklarını (exit 0) öldürür.
                    let _ = minus_core::assign_child_to_global_job(&child);
                    let per_job = PerJobHandle::create_and_assign(&child);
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
                        job_handle: Mutex::new(per_job),
                        slot_guard: Mutex::new(Some(slot_guard)),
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
            *job.recall_notified.lock().unwrap_or_else(|e| e.into_inner()) = true;
            *job.status.lock().unwrap_or_else(|e| e.into_inner()) = "killed".to_string();
            *job.finished_ms.lock().unwrap_or_else(|e| e.into_inner()) = Some(now_ms());
            terminate_job_process(&job);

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_utf8_streaming_preserves_split_multibyte_chars() {
        let s = "Türkçe şğüöçı karakter testi";
        let bytes = s.as_bytes();
        let mut pending = Vec::new();
        let mut out = String::new();
        // Split every 3 bytes (cuts right through 2-byte UTF-8 chars)
        for chunk in bytes.chunks(3) {
            out.push_str(&decode_utf8_streaming(&mut pending, chunk, false));
        }
        out.push_str(&decode_utf8_streaming(&mut pending, &[], true));
        assert_eq!(out, s);
    }

    #[test]
    fn bg_recall_cap_and_slot_guard_enforce_limits() {
        let mut map = HashMap::new();
        for i in 0..25 {
            push_bg_recall_capped(&mut map, "s1", format!("m{i}"));
        }
        assert_eq!(map["s1"].len(), MAX_BG_RECALLS_PER_SESSION);
        assert_eq!(map["s1"].first().unwrap(), "m9");

        let g1 = BgSlotGuard::try_acquire(1).expect("first slot");
        assert!(BgSlotGuard::try_acquire(1).is_none());
        drop(g1);
        assert!(BgSlotGuard::try_acquire(1).is_some());
    }

    /// Kabuğun başlattığı asıl süreç (sunucu, izleyici) durdurma sonrası ayakta kalmamalı.
    #[cfg(windows)]
    #[test]
    fn stopping_a_job_kills_the_whole_process_tree() {
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let _serial = crate::server::tests::bg_job_test_lock().lock().unwrap_or_else(|e| e.into_inner());
        let (state, _dir) = crate::server::tests::make_test_state("bg_tree");
        let script = format!("python -m http.server {port} --bind 127.0.0.1");
        let started = try_exec_bg_job_tool(&state, "run_background_job", &json!({ "command": script, "cwd": std::env::temp_dir() })).unwrap();
        let id = serde_json::from_str::<Value>(&started).unwrap()["job_id"].as_str().unwrap().to_string();
        let up = |want: bool| (0..100).any(|_| {
            let ok = std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() == want;
            if !ok { std::thread::sleep(Duration::from_millis(100)); }
            ok
        });
        assert!(up(true), "sunucu açılmalı");
        try_exec_bg_job_tool(&state, "stop_background_job", &json!({ "job_id": id })).unwrap();
        assert!(up(false), "sunucu durdurma sonrası kapanmalı");
    }

    #[test]
    fn ui_list_and_stop_bg_job_kills_real_process_and_handles_missing_id() {
        #[cfg(windows)]
        use std::os::windows::process::CommandExt;

        let _serial = crate::server::tests::bg_job_test_lock().lock().unwrap_or_else(|e| e.into_inner());
        assert!(!stop_bg_job_by_id(""));
        assert!(!stop_bg_job_by_id("bg-does-not-exist-99999"));

        let child = {
            #[cfg(windows)]
            {
                let mut c = Command::new("powershell");
                c.args(["-NoProfile", "-Command", "Start-Sleep -Seconds 30"]);
                c.creation_flags(0x0800_0000);
                c.spawn().expect("spawn powershell sleep")
            }
            #[cfg(not(windows))]
            {
                Command::new("sleep").arg("30").spawn().expect("spawn sleep")
            }
        };
        let (job_id, _pid) = promote_child_to_bg_job(
            None,
            None,
            "Start-Sleep -Seconds 30",
            Path::new("."),
            child,
            Arc::new(Mutex::new(String::new())),
            now_ms(),
        );

        let listed = list_bg_jobs_for_ui();
        let found = listed
            .iter()
            .find(|v| v.get("id").and_then(|x| x.as_str()) == Some(job_id.as_str()))
            .expect("job must appear in list_bg_jobs_for_ui");
        assert_eq!(found.get("status").and_then(|x| x.as_str()), Some("running"));
        assert_eq!(found.get("source").and_then(|x| x.as_str()), Some("bg_job"));

        assert!(stop_bg_job_by_id(&job_id));

        let listed_after = list_bg_jobs_for_ui();
        let after = listed_after
            .iter()
            .find(|v| v.get("id").and_then(|x| x.as_str()) == Some(job_id.as_str()))
            .expect("stopped job record exists");
        assert_eq!(after.get("status").and_then(|x| x.as_str()), Some("killed"));
    }
}

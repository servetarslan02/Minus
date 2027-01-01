//! Arka planda süren komutlar: `run_background_job` ile açılanlar ve süresi dolup arka plana alınan kabuk komutları.
//! Her işi bir izleyici bekler; bitince sonucu sohbete kendisi ulaştırır.

use super::*;
use std::io::Read;
use std::process::{Child, ExitStatus};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Condvar, LazyLock, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::Instant;

const MAX_BG_OUTPUT_BYTES: usize = 1024 * 1024;
const MAX_BG_JOBS_RETAINED: usize = 48;
const MAX_CONCURRENT_BG_JOBS: usize = 8;
const MAX_BG_RECALLS_PER_SESSION: usize = 16;
const MAX_BG_RECALL_SESSIONS: usize = 64;
const RECALL_OUTPUT_CHARS: usize = 4000;
const POLL: Duration = Duration::from_millis(100);
/// Süreç çıktıktan sonra borularda kalan çıktının beklenme süresi. Alt süreç boruyu açık tutabilir, o yüzden sınırlıdır.
const DRAIN: Duration = Duration::from_secs(2);
/// Yeni işin ilk sonucu: hemen çöken komut "çalışıyor" görünmesin, sunucunun yazdığı adres ayrı çağrı istemesin.
const FIRST_LOOK: Duration = Duration::from_secs(3);
/// Çıktı bu kadar susunca ilk bakış biter.
const FIRST_LOOK_QUIET: Duration = Duration::from_millis(600);
const MAX_HELD_LINE_BYTES: usize = 4096;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Status {
    Running,
    Done,
    Failed,
    Killed,
}

impl Status {
    fn as_str(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Done => "done",
            Self::Failed => "failed",
            Self::Killed => "killed",
        }
    }
}

struct JobState {
    status: Status,
    exit_code: Option<i32>,
    finished_ms: Option<i64>,
    /// Bitmiş hâlini model bir araç sonucunda gördü; aynı haber ikinci kez gönderilmez.
    reported: bool,
    child: Option<Child>,
    /// İşin bütün süreçlerini birlikte durdurmak için.
    processes: Option<Job>,
}

struct BgJob {
    id: String,
    command: String,
    cwd: String,
    pid: u32,
    started_ms: i64,
    session_id: Option<String>,
    output: Arc<Mutex<String>>,
    state: Mutex<JobState>,
    finished: Condvar,
}

static BG_JOBS: LazyLock<Mutex<HashMap<String, Arc<BgJob>>>> = LazyLock::new(Mutex::default);
static BG_RECALLS: LazyLock<Mutex<HashMap<String, Vec<String>>>> = LazyLock::new(Mutex::default);
static BG_RECALL_SEQ: AtomicU64 = AtomicU64::new(0);

fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Kimlik açılışa özgüdür: eski sohbetteki `job_…` yeniden başlatmadan sonra başka bir işi göstermez.
fn next_job_id() -> String {
    static OPENED: LazyLock<String> = LazyLock::new(|| {
        let mut n = (now_ms() / 1000).unsigned_abs() % 36_u64.pow(4);
        let mut tag = String::new();
        for _ in 0..4 {
            tag.push(char::from_digit((n % 36) as u32, 36).unwrap_or('0'));
            n /= 36;
        }
        tag
    });
    static SEQ: AtomicU64 = AtomicU64::new(1);
    format!("job_{}_{}", *OPENED, SEQ.fetch_add(1, Ordering::Relaxed))
}

impl BgJob {
    /// Açılmış süreci kaydeder ve izlemeye alır. `readers`, çıktıyı `output` içine yazan iş parçacıklarıdır.
    #[allow(clippy::too_many_arguments)]
    fn track(state: Option<&Arc<AppState>>, sid: Option<&str>, command: &str, cwd: &Path, child: Child, output: Arc<Mutex<String>>, readers: Vec<JoinHandle<()>>, started_ms: i64) -> Arc<Self> {
        let processes = Job::new().ok().filter(|job| job.assign(&child).is_ok());
        let job = Arc::new(Self {
            id: next_job_id(),
            command: command.to_string(),
            cwd: cwd.display().to_string(),
            pid: child.id(),
            started_ms,
            session_id: sid.map(String::from),
            output,
            state: Mutex::new(JobState { status: Status::Running, exit_code: None, finished_ms: None, reported: false, child: Some(child), processes }),
            finished: Condvar::new(),
        });
        {
            let mut jobs = locked(&BG_JOBS);
            prune_finished_jobs(&mut jobs);
            jobs.insert(job.id.clone(), job.clone());
        }
        let (watched, state) = (job.clone(), state.cloned());
        let runtime = tokio::runtime::Handle::try_current().ok();
        std::thread::spawn(move || {
            let Some(exit) = watched.wait_exit() else { return };
            let exited_ms = now_ms();
            let deadline = Instant::now() + DRAIN;
            while Instant::now() < deadline && !readers.iter().all(JoinHandle::is_finished) {
                std::thread::sleep(Duration::from_millis(10));
            }
            if watched.finish(exit, exited_ms)
                && !locked(&watched.state).reported
                && let (Some(state), Some(sid), Some(runtime)) = (state, watched.session_id.as_deref(), runtime)
            {
                deliver_recall(&state, &runtime, sid, watched.recall_message());
                if locked(&watched.state).reported {
                    watched.forget_recall();
                }
            }
        });
        job
    }

    /// Süreç kendiliğinden çıkınca döner; iş durdurulduysa `None`.
    fn wait_exit(&self) -> Option<Option<ExitStatus>> {
        loop {
            {
                let mut s = locked(&self.state);
                match s.child.as_mut()?.try_wait() {
                    Ok(Some(exit)) => return Some(Some(exit)),
                    Ok(None) => {}
                    Err(_) => return Some(None),
                }
            }
            std::thread::sleep(POLL);
        }
    }

    fn finish(&self, exit: Option<ExitStatus>, exited_ms: i64) -> bool {
        let mut s = locked(&self.state);
        if s.status != Status::Running {
            return false;
        }
        s.exit_code = exit.and_then(|e| e.code());
        s.status = if s.exit_code == Some(0) { Status::Done } else { Status::Failed };
        s.finished_ms = Some(exited_ms);
        (s.child, s.processes) = (None, None);
        self.finished.notify_all();
        true
    }

    /// Çalışan işi süreç ağacıyla durdurur. Bitmiş işin sonucu değişmez ve `false` döner.
    fn stop(&self) -> bool {
        let (child, processes) = {
            let mut s = locked(&self.state);
            if s.status != Status::Running {
                return false;
            }
            s.status = Status::Killed;
            s.finished_ms = Some(now_ms());
            self.finished.notify_all();
            (s.child.take(), s.processes.take())
        };
        // Ağaç, kök süreç yaşarken yürünür; kök önce ölürse alt süreçlere ulaşılamaz.
        if let Some(mut child) = child {
            minus_core::kill_process_tree(&mut child);
        }
        if let Some(processes) = processes {
            processes.terminate();
        }
        true
    }

    fn is_running(&self) -> bool {
        locked(&self.state).status == Status::Running
    }

    fn output_tail(&self, max_chars: usize) -> String {
        tail_utf8_chars(locked(&self.output).trim_end(), max_chars)
    }

    /// Her görünümde bulunan alanlar.
    fn summary(&self) -> Map<String, Value> {
        let s = locked(&self.state);
        let elapsed = s.finished_ms.unwrap_or_else(now_ms).saturating_sub(self.started_ms).max(0);
        let Value::Object(map) = json!({
            "job_id": self.id,
            "pid": self.pid,
            "status": s.status.as_str(),
            "exit_code": s.exit_code,
            "elapsed_ms": elapsed,
            "cwd": self.cwd,
            "command": self.command,
        }) else {
            unreachable!()
        };
        map
    }

    fn recall_title(&self) -> String {
        format!("[Arka Plan İşi Tamamlandı: {}]", self.id)
    }

    fn forget_recall(&self) {
        let Some(sid) = &self.session_id else { return };
        let title = self.recall_title();
        let mut all = locked(&BG_RECALLS);
        if let Some(pending) = all.get_mut(sid) {
            pending.retain(|m| !m.starts_with(&title));
            if pending.is_empty() {
                all.remove(sid);
            }
        }
    }

    /// İş ya biter ya da ilk çıktısını verip susar; ikisi de olmazsa `FIRST_LOOK` sonunda döner.
    fn first_look(&self) {
        let deadline = Instant::now() + FIRST_LOOK;
        let (mut length, mut since) = (0, Instant::now());
        while Instant::now() < deadline && self.is_running() {
            let now = locked(&self.output).len();
            if now != length {
                (length, since) = (now, Instant::now());
            } else if length > 0 && since.elapsed() >= FIRST_LOOK_QUIET {
                return;
            }
            std::thread::sleep(Duration::from_millis(30));
        }
    }

    /// Modele giden görünüm. Komutu model zaten yazdı, yinelenmez.
    fn report(&self, sid: Option<&str>, tail_chars: usize) -> Map<String, Value> {
        if sid.is_some() && sid == self.session_id.as_deref() {
            let over = {
                let mut s = locked(&self.state);
                s.reported |= s.status != Status::Running;
                s.reported
            };
            if over {
                self.forget_recall();
            }
        }
        let mut report = self.summary();
        report.remove("command");
        report.insert("output".to_string(), json!(self.output_tail(tail_chars)));
        report
    }

    fn recall_message(&self) -> String {
        let s = self.summary();
        let code = s["exit_code"].as_i64().map_or_else(|| "yok".to_string(), |c| c.to_string());
        format!(
            "{} durum={}, çıkış={code}, süre={}ms\nKomut: {}\nÇıktı:\n{}",
            self.recall_title(),
            s["status"].as_str().unwrap_or_default(),
            s["elapsed_ms"],
            self.command,
            self.output_tail(RECALL_OUTPUT_CHARS)
        )
    }
}

fn find_job(id: &str) -> Option<Arc<BgJob>> {
    locked(&BG_JOBS).get(id.trim()).cloned()
}

/// Bütün işler, başlama sırasıyla.
fn all_jobs() -> Vec<Arc<BgJob>> {
    let mut jobs: Vec<Arc<BgJob>> = locked(&BG_JOBS).values().cloned().collect();
    jobs.sort_by(|a, b| (a.started_ms, a.id.len(), &a.id).cmp(&(b.started_ms, b.id.len(), &b.id)));
    jobs
}

fn prune_finished_jobs(jobs: &mut HashMap<String, Arc<BgJob>>) {
    while jobs.len() >= MAX_BG_JOBS_RETAINED {
        let Some(oldest) = jobs.values().filter(|j| !j.is_running()).min_by_key(|j| j.started_ms).map(|j| j.id.clone()) else { return };
        jobs.remove(&oldest);
    }
}

pub(super) fn kill_all_bg_jobs() {
    for job in all_jobs() {
        job.stop();
    }
}

/// Verilen işi süreç ağacıyla birlikte durdurur; böyle çalışan bir iş yoksa `false`.
pub(crate) fn stop_bg_job_by_id(job_id: &str) -> bool {
    find_job(job_id).is_some_and(|job| job.stop())
}

pub(super) fn bg_telemetry_snapshot() -> (usize, u64, Vec<Value>) {
    let jobs = all_jobs();
    let running = jobs.iter().filter(|j| j.is_running()).count();
    let list = jobs
        .iter()
        .map(|j| {
            let s = j.summary();
            json!({ "job_id": j.id, "status": s["status"], "started_ms": j.started_ms, "elapsed_ms": s["elapsed_ms"], "exit_code": s["exit_code"] })
        })
        .collect();
    (running, BG_RECALL_SEQ.load(Ordering::Relaxed), list)
}

/// Arayüzdeki "Arka plan görevleri" listesi: çalışanlar önce, sonra en yeni başlayan.
pub(crate) fn list_bg_jobs_for_ui() -> Vec<Value> {
    let (running, finished): (Vec<_>, Vec<_>) = all_jobs().into_iter().rev().partition(|j| j.is_running());
    running
        .into_iter()
        .chain(finished)
        .map(|j| {
            let mut s = j.summary();
            s.extend([
                ("id".to_string(), json!(j.id)),
                ("tool_name".to_string(), json!("run_background_job")),
                ("started_at_ms".to_string(), json!(j.started_ms)),
                ("source".to_string(), json!("bg_job")),
            ]);
            Value::Object(s)
        })
        .collect()
}

pub(super) fn clear_pending_bg_recalls(sid: &str) {
    locked(&BG_RECALLS).remove(sid);
}

pub(super) fn take_pending_bg_recalls(sid: &str) -> Vec<String> {
    locked(&BG_RECALLS).remove(sid).unwrap_or_default()
}

fn push_bg_recall_capped(map: &mut HashMap<String, Vec<String>>, sid: &str, msg: String) {
    if !map.contains_key(sid)
        && map.len() >= MAX_BG_RECALL_SESSIONS
        && let Some(evict_key) = map.keys().next().cloned()
    {
        map.remove(&evict_key);
    }
    let entry = map.entry(sid.to_string()).or_default();
    entry.push(msg);
    let excess = entry.len().saturating_sub(MAX_BG_RECALLS_PER_SESSION);
    entry.drain(..excess);
}

/// Haberi sohbetin bekleyenlerine ekler; sohbette yanıt sürüyorsa `true` döner ve haberi o tur alır.
/// Kilit sırası (açık akışlar, sonra bekleyenler) biten turla yarışta haberin sahipsiz kalmasını önler.
fn leave_for_active_turn(state: &AppState, sid: &str, messages: Vec<String>) -> bool {
    let streams = locked(&state.active_streams);
    let mut pending = locked(&BG_RECALLS);
    for message in messages {
        push_bg_recall_capped(&mut pending, sid, message);
    }
    streams.get(sid).is_some_and(|turn| !locked(&turn.inner).done)
}

fn deliver_recall(state: &Arc<AppState>, runtime: &tokio::runtime::Handle, sid: &str, message: String) {
    let _runtime = runtime.enter();
    let taken_by_turn = leave_for_active_turn(state, sid, vec![message]);
    BG_RECALL_SEQ.fetch_add(1, Ordering::Relaxed);
    if !taken_by_turn {
        wake_with_pending_recalls(state, sid);
    }
}

/// Bekleyen haberler için sohbette yeni bir tur başlatır. Kullanıcının süren turu kesilmez; çalışan model yoksa
/// haberler bir sonraki mesajla birlikte gider.
pub(super) fn wake_with_pending_recalls(state: &Arc<AppState>, sid: &str) {
    if !locked(&BG_RECALLS).contains_key(sid) {
        return;
    }
    let (state, sid) = (state.clone(), sid.to_string());
    tokio::spawn(async move {
        loop {
            let (db, id) = (state.paths.session_db.clone(), sid.clone());
            if !tokio::task::spawn_blocking(move || session_exists_in_db(&db, &id)).await.unwrap_or(false) {
                clear_pending_bg_recalls(&sid);
                return;
            }
            let messages = take_pending_bg_recalls(&sid);
            if messages.is_empty() {
                return;
            }
            let body = json!({ "content": messages.join("\n\n"), "web_enabled": false, "reasoning_effort": "low" });
            let Err(refused) = start_turn(&state, &sid, &body, TurnStart::OnlyIfIdle).await else { return };
            let taken_by_turn = leave_for_active_turn(&state, &sid, messages);
            if taken_by_turn || refused.status() != StatusCode::CONFLICT {
                return;
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    });
}

pub(super) fn append_shared_output(buf: &Arc<Mutex<String>>, chunk: &str) {
    if chunk.is_empty() {
        return;
    }
    let mut out = locked(buf);
    out.push_str(chunk);
    if out.len() > MAX_BG_OUTPUT_BYTES {
        let mut cut = out.len() - MAX_BG_OUTPUT_BYTES;
        while !out.is_char_boundary(cut) {
            cut += 1;
        }
        out.drain(..cut);
    }
}

/// stderr satır satır ayıklanır: PowerShell'in hata süsü parça sınırında bölünürse tanınmaz.
fn spawn_pipe_reader<R: Read + Send + 'static>(mut reader: R, output: Arc<Mutex<String>>, is_stderr: bool) -> JoinHandle<()> {
    std::thread::spawn(move || {
        let mut buf = [0u8; 8192];
        let (mut undecoded, mut held, mut labeled) = (Vec::new(), String::new(), false);
        loop {
            let n = match reader.read(&mut buf) {
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                read => read.unwrap_or(0),
            };
            let text = decode_ps_utf8_streaming(&mut undecoded, &buf[..n], n == 0);
            if is_stderr {
                held.push_str(&text);
                let ready = if n == 0 || held.len() > MAX_HELD_LINE_BYTES { held.len() } else { held.rfind('\n').map_or(0, |i| i + 1) };
                let lines: String = held.drain(..ready).collect();
                let cleaned = hooks::strip_ps_error_noise(&lines);
                if !cleaned.trim().is_empty() {
                    if !std::mem::replace(&mut labeled, true) {
                        append_shared_output(&output, "\n[STDERR]\n");
                    }
                    append_shared_output(&output, cleaned.trim_end());
                    append_shared_output(&output, "\n");
                }
            } else {
                append_shared_output(&output, &text);
            }
            if n == 0 {
                return;
            }
        }
    })
}

fn tail_utf8_chars(s: &str, max_chars: usize) -> String {
    let Some((start, _)) = s.char_indices().rev().nth(max_chars.saturating_sub(1)).filter(|(start, _)| *start > 0) else {
        return s.to_string();
    };
    format!("...[önceki {} karakter kırpıldı]...\n{}", s[..start].chars().count(), &s[start..])
}

/// Süresi dolan kabuk komutunu arka plan işine çevirir; süreç kesilmez.
#[allow(clippy::too_many_arguments)]
pub(super) fn promote_child_to_bg_job(
    state: Option<&Arc<AppState>>,
    sid: Option<&str>,
    command: &str,
    cwd: &Path,
    child: Child,
    output: Arc<Mutex<String>>,
    readers: Vec<JoinHandle<()>>,
    started_ms: i64,
) -> (String, u32) {
    let job = BgJob::track(state, sid, command, cwd, child, output, readers, started_ms);
    (job.id.clone(), job.pid)
}

fn start_job(state_arc: Option<&Arc<AppState>>, state: &AppState, sid: Option<&str>, args: &Value) -> Result<Arc<BgJob>, String> {
    let command = text_arg(args, &["command", "cmd"]).ok_or("command gerekli")?;
    guard::check_command(command).map_err(|reason| format!("Güvenlik engeli: {reason}"))?;
    if let Some(error) = super::shell_host::too_long(command) {
        return Err(error);
    }
    let cwd = resolve_command_cwd(state, sid, args)?;
    // Sayım ile kayıt arasında başka iş açılmasın.
    static STARTING: Mutex<()> = Mutex::new(());
    let _starting = locked(&STARTING);
    if all_jobs().iter().filter(|j| j.is_running()).count() >= MAX_CONCURRENT_BG_JOBS {
        return Err(format!(
            "Eşzamanlı arka plan işi sınırına ({MAX_CONCURRENT_BG_JOBS}) ulaşıldı; önce bitenleri bekleyin veya stop_background_job ile durdurun."
        ));
    }
    let mut child = super::shell_host::command(command, &cwd, sid).spawn().map_err(|e| format!("Başlatma hatası: {e}"))?;
    // Sıra önemlidir: önce uygulamanın işi, sonra bu işin kendi alt işi. Ters sırada alt iş
    // uygulamanınkinin üstü olur ve kapatılınca bütün süreçleri götürür.
    let _ = minus_core::assign_child_to_global_job(&child);
    let output = Arc::new(Mutex::new(String::new()));
    let readers = [
        child.stdout.take().map(|pipe| spawn_pipe_reader(pipe, output.clone(), false)),
        child.stderr.take().map(|pipe| spawn_pipe_reader(pipe, output.clone(), true)),
    ];
    Ok(BgJob::track(state_arc, sid, command, &cwd, child, output, readers.into_iter().flatten().collect(), now_ms()))
}

fn text_arg<'a>(args: &'a Value, names: &[&str]) -> Option<&'a str> {
    names.iter().find_map(|name| args.get(name)?.as_str()).map(str::trim).filter(|s| !s.is_empty())
}

fn job_arg(args: &Value) -> Result<Arc<BgJob>, String> {
    let id = text_arg(args, &["job_id", "id"]).ok_or("job_id gerekli")?;
    find_job(id).ok_or_else(|| format!("Arka plan işi bulunamadı: {id}"))
}

fn start_report(state_arc: Option<&Arc<AppState>>, state: &AppState, sid: Option<&str>, args: &Value) -> Result<Value, String> {
    let job = start_job(state_arc, state, sid, args)?;
    let mut report = first_report(&job, sid);
    report.insert("recall".to_string(), json!(state_arc.is_some() && sid.is_some()));
    if report["ok"] == false { Err(Value::Object(report).to_string()) } else { Ok(Value::Object(report)) }
}

/// Başlatılan işin ilk hâli; hemen hatayla çıkan iş başarısız başlatmadır.
fn first_report(job: &BgJob, sid: Option<&str>) -> Map<String, Value> {
    job.first_look();
    let mut report = job.report(sid, RECALL_OUTPUT_CHARS);
    report.insert("ok".to_string(), json!(report["status"] != "failed"));
    report
}

fn view_report(sid: Option<&str>, args: &Value) -> Result<Value, String> {
    let job = job_arg(args)?;
    let wait_ms = args.get("wait_ms").and_then(Value::as_u64).unwrap_or(0).min(10_000);
    let tail_chars = args.get("tail_chars").and_then(Value::as_u64).unwrap_or(8000).clamp(500, 32_000) as usize;
    drop(job.finished.wait_timeout_while(locked(&job.state), Duration::from_millis(wait_ms), |s| s.status == Status::Running));
    let mut report = job.report(sid, tail_chars);
    report.insert("ok".to_string(), json!(true));
    Ok(Value::Object(report))
}

fn list_report() -> Value {
    let jobs: Vec<Value> = all_jobs()
        .iter()
        .map(|job| {
            let mut s = job.summary();
            s.insert("command".to_string(), json!(truncate_utf8_chars(&job.command, 200)));
            Value::Object(s)
        })
        .collect();
    json!({ "ok": true, "count": jobs.len(), "jobs": jobs })
}

fn stop_report(args: &Value) -> Result<Value, String> {
    let job = job_arg(args)?;
    let stopped = job.stop();
    let mut report = json!({ "ok": true, "job_id": job.id, "pid": job.pid, "status": job.summary()["status"] });
    if !stopped {
        report["note"] = json!("İş zaten bitmişti; durdurulacak süreç yok.");
    }
    Ok(report)
}

#[cfg(test)]
pub(super) fn try_exec_bg_job_tool(state: &AppState, name: &str, args: &Value) -> Option<String> {
    run_bg_job_tool(None, state, None, name, args).map(|result| result.unwrap_or_else(|e| e))
}

/// Arka plan işi araçları; ad bunlardan biri değilse `None`. Hata da modele aynı JSON biçiminde gider.
pub(super) fn run_bg_job_tool(state_arc: Option<&Arc<AppState>>, state: &AppState, sid: Option<&str>, name: &str, args: &Value) -> Option<Result<String, String>> {
    let report = match name {
        "run_background_job" => start_report(state_arc, state, sid, args),
        "view_background_job" => view_report(sid, args),
        "list_background_jobs" => Ok(list_report()),
        "stop_background_job" | "kill_background_job" => stop_report(args),
        _ => return None,
    };
    Some(report.map(|v| v.to_string()).map_err(|e| if e.starts_with('{') { e } else { json!({ "ok": false, "error": e }).to_string() }))
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::server::tests::{bg_job_test_lock, make_test_state};

    pub(in crate::server) struct TestDirGuard(pub PathBuf);
    impl Drop for TestDirGuard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// Her isteğe `delay` sonra `answer` diyen sahte modele bağlı uygulama ve modele giden istekler.
    pub(in crate::server) async fn app_with_model(tag: &str, delay: Duration, answer: &'static str) -> (Arc<AppState>, TestDirGuard, Arc<Mutex<Vec<Value>>>) {
        let seen: Arc<Mutex<Vec<Value>>> = Arc::default();
        let requests = seen.clone();
        let model = axum::Router::new().route(
            "/v1/chat/completions",
            axum::routing::post(move |Json(body): Json<Value>| {
                locked(&requests).push(body);
                async move {
                    tokio::time::sleep(delay).await;
                    let text = json!({ "choices": [{ "delta": { "content": answer }, "finish_reason": null }] });
                    let sse = format!("data: {text}\n\ndata: {{\"choices\":[{{\"delta\":{{}},\"finish_reason\":\"stop\"}}]}}\n\ndata: [DONE]\n\n");
                    ([(header::CONTENT_TYPE, "text/event-stream")], sse)
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move { axum::serve(listener, model).await });
        let (base, dir) = make_test_state(tag);
        let mut paths = base.paths.clone();
        paths.strata_port = port;
        let state = Arc::new(AppState {
            paths,
            http: Client::new(),
            metrics_lock: Mutex::new(()),
            supervisor: ProcessSupervisor::new(),
            active_streams: Mutex::new(HashMap::new()),
            live_metrics: Mutex::new(LiveMetrics::default()),
        });
        (state, TestDirGuard(dir), seen)
    }

    async fn new_session(state: &Arc<AppState>) -> String {
        let created = api_create_session(State(state.clone())).await;
        let bytes = axum::body::to_bytes(created.into_body(), 64 * 1024).await.unwrap();
        serde_json::from_slice::<Value>(&bytes).unwrap()["id"].as_str().unwrap().to_string()
    }

    pub(in crate::server) async fn eventually(what: &str, mut check: impl FnMut() -> bool) {
        for _ in 0..200 {
            if check() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("beklenen olmadı: {what}");
    }

    fn saved_text(state: &AppState, sid: &str) -> String {
        let conn = open_sqlite_ro(&state.paths.session_db).unwrap();
        let mut rows = conn.prepare("SELECT message_json FROM session_items WHERE session_id = ?1 ORDER BY position").unwrap();
        let all: Vec<String> = rows.query_map([sid], |r| r.get(0)).unwrap().flatten().collect();
        all.join("\n")
    }

    /// Kabuk kurmadan gerçek bir süreci iş olarak izler.
    fn run_cmd(script: &str) -> Arc<BgJob> {
        let mut child = Command::new("cmd.exe").args(["/d", "/c", script]).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).spawn().unwrap();
        let output = Arc::new(Mutex::new(String::new()));
        let reader = spawn_pipe_reader(child.stdout.take().unwrap(), output.clone(), false);
        BgJob::track(None, None, script, Path::new("."), child, output, vec![reader], now_ms())
    }

    fn wait_done(job: &BgJob) -> Value {
        view_report(None, &json!({ "job_id": job.id, "wait_ms": 10_000 })).unwrap()
    }

    const LONG: &str = "ping -n 60 127.0.0.1 > nul";

    #[test]
    fn the_result_is_complete_and_survives_a_late_stop() {
        let _serial = locked(bg_job_test_lock());
        let job = run_cmd("(for /l %i in (1,1,3000) do @echo satir %i) & exit /b 3");
        let report = wait_done(&job);
        assert_eq!((&report["status"], &report["exit_code"]), (&json!("failed"), &json!(3)));
        assert!(report["output"].as_str().unwrap().ends_with("satir 3000"), "son satır eksik");
        let finished = locked(&job.state).finished_ms;
        assert!(!stop_bg_job_by_id(&job.id), "biten iş durdurulamaz");
        let late = stop_report(&json!({ "job_id": job.id })).unwrap();
        assert_eq!(late["status"], "failed");
        assert_eq!(locked(&job.state).finished_ms, finished);
    }

    #[test]
    fn stopping_ends_the_process_and_releases_the_slot() {
        let _serial = locked(bg_job_test_lock());
        assert!(!stop_bg_job_by_id("") && !stop_bg_job_by_id("yok"));
        kill_all_bg_jobs();
        let jobs: Vec<_> = (0..MAX_CONCURRENT_BG_JOBS).map(|_| run_cmd(LONG)).collect();
        let (state, dir) = make_test_state("bg_slots");
        let _dir = TestDirGuard(dir);
        let refused = run_bg_job_tool(None, &state, None, "run_background_job", &json!({ "command": "echo 1" })).unwrap();
        assert!(refused.unwrap_err().contains("sınırına"), "zaman aşımıyla arka plana alınan işler de sayılır");
        let listed = list_bg_jobs_for_ui();
        assert_eq!((&listed[0]["status"], &listed[0]["source"]), (&json!("running"), &json!("bg_job")));
        for job in &jobs {
            assert!(stop_bg_job_by_id(&job.id));
        }
        assert_eq!(bg_telemetry_snapshot().0, 0);
        assert_eq!(wait_done(&jobs[0])["status"], "killed");
    }

    /// Kabuğun başlattığı asıl süreç (sunucu, izleyici) durdurma sonrası ayakta kalmamalı.
    #[cfg(windows)]
    #[test]
    fn stopping_a_job_kills_the_whole_process_tree() {
        // Ayrı adres: boşalan portu aynı anda koşan başka bir testin sunucusu alamaz.
        let host = "127.0.0.77";
        let port = std::net::TcpListener::bind((host, 0)).unwrap().local_addr().unwrap().port();
        let _serial = crate::server::tests::bg_job_test_lock().lock().unwrap_or_else(|e| e.into_inner());
        kill_all_bg_jobs();
        let (state, _dir) = crate::server::tests::make_test_state("bg_tree");
        let script = format!("python -m http.server {port} --bind {host}");
        let started = try_exec_bg_job_tool(&state, "run_background_job", &json!({ "command": script, "cwd": std::env::temp_dir() })).unwrap();
        let id = serde_json::from_str::<Value>(&started).unwrap()["job_id"].as_str().unwrap_or_else(|| panic!("{started}")).to_string();
        let up = |want: bool| (0..100).any(|_| {
            let ok = std::net::TcpStream::connect((host, port)).is_ok() == want;
            if !ok { std::thread::sleep(Duration::from_millis(100)); }
            ok
        });
        assert!(up(true), "sunucu açılmalı");
        try_exec_bg_job_tool(&state, "stop_background_job", &json!({ "job_id": id })).unwrap();
        assert!(up(false), "sunucu durdurma sonrası kapanmalı");
    }

    #[test]
    fn waiting_on_a_job_returns_as_soon_as_it_ends() {
        let _serial = locked(bg_job_test_lock());
        let job = run_cmd("ping -n 2 127.0.0.1 > nul");
        let started = Instant::now();
        assert_eq!(wait_done(&job)["status"], "done");
        assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
    }

    #[test]
    fn the_start_report_tells_what_happened_first() {
        let _serial = locked(bg_job_test_lock());
        let started = Instant::now();
        let crashed = first_report(&run_cmd("echo port dolu& exit /b 4"), None);
        assert_eq!((&crashed["ok"], &crashed["status"], &crashed["exit_code"]), (&json!(false), &json!("failed"), &json!(4)), "{crashed:?}");
        assert!(crashed["output"].as_str().unwrap().contains("port dolu"));
        assert!(started.elapsed() < Duration::from_secs(2), "biten iş beklenmez: {:?}", started.elapsed());
        let server = run_cmd(&format!("echo http://localhost:5173& {LONG}"));
        let up = first_report(&server, None);
        assert_eq!((&up["ok"], &up["status"]), (&json!(true), &json!("running")));
        assert!(up["output"].as_str().unwrap().contains("localhost:5173"), "adres için ikinci çağrı gerekmesin: {up:?}");
        assert!(started.elapsed() < Duration::from_secs(4), "{:?}", started.elapsed());
        server.stop();
    }

    /// Modelin sonucunu gördüğü iş, tur sonunda aynı çıktıyla bir tur daha açtırmamalı.
    #[allow(clippy::await_holding_lock)]
    #[tokio::test(flavor = "multi_thread")]
    async fn a_result_the_model_has_seen_is_not_sent_again() {
        let _serial = locked(bg_job_test_lock());
        let (state, _dir, requests) = app_with_model("bg_gorulen", Duration::from_secs(3), "tamam").await;
        let sid = new_session(&state).await;
        let track = |script: &str| {
            let child = Command::new("cmd.exe").args(["/d", "/c", script]).stdin(std::process::Stdio::null()).spawn().unwrap();
            BgJob::track(Some(&state), Some(&sid), script, Path::new("."), child, Arc::default(), Vec::new(), now_ms())
        };
        // Sohbette yanıt sürüyor: haber tur sonunu bekler.
        let _turn = start_turn(&state, &sid, &json!({ "content": "soru" }), TurnStart::ReplaceActive).await;
        let (seen, unseen) = (track("ping -n 2 127.0.0.1 > nul"), track("ping -n 2 127.0.0.1 > nul"));
        let id = seen.id.clone();
        let view_sid = sid.clone();
        let report = tokio::task::spawn_blocking(move || view_report(Some(&view_sid), &json!({ "job_id": id, "wait_ms": 10_000 })).unwrap()).await.unwrap();
        assert_eq!(report["status"], "done");
        assert!(report.get("command").is_none(), "modelin kendi komutu geri gönderilmez");
        let told = |job: &BgJob| locked(&requests).iter().any(|r| r["messages"].to_string().contains(&job.recall_title()));
        eventually("görülmeyen işin haberi modele gitti", || told(&unseen)).await;
        assert!(!told(&seen), "aynı sonuç ikinci kez gönderildi");
    }

    #[test]
    fn jobs_are_listed_in_start_order_with_ids_unique_to_this_run() {
        let _serial = locked(bg_job_test_lock());
        let ids: Vec<String> = (0..12).map(|_| run_cmd("exit").id.clone()).collect();
        let listed: Vec<String> = list_report()["jobs"].as_array().unwrap().iter().map(|j| j["job_id"].as_str().unwrap().to_string()).filter(|id| ids.contains(id)).collect();
        assert_eq!(listed, ids);
        assert!(ids[0].matches('_').count() == 2, "yeniden açılışta `job_1` başka işi gösterirdi: {}", ids[0]);
    }

    #[test]
    fn stderr_is_cleaned_by_line_even_when_it_arrives_in_pieces() {
        struct Pieces(Vec<&'static [u8]>);
        impl Read for Pieces {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                if self.0.is_empty() {
                    return Ok(0);
                }
                let piece = self.0.remove(0);
                buf[..piece.len()].copy_from_slice(piece);
                Ok(piece.len())
            }
        }
        let output = Arc::new(Mutex::new(String::new()));
        let text = "Dosya bulunamad\u{131}\r\n    + Category";
        let (a, b) = text.as_bytes().split_at(15);
        let pieces = Pieces(vec![a, b, b"Info          : ObjectNotFound\r\n    + FullyQualified", b"ErrorId : PathNotFound\r\n", b"son"]);
        spawn_pipe_reader(pieces, output.clone(), true).join().unwrap();
        assert_eq!(*locked(&output), "\n[STDERR]\nDosya bulunamadı\nson\n");
    }

    #[test]
    fn long_output_keeps_its_end() {
        assert_eq!(tail_utf8_chars("şğüö", 4), "şğüö");
        assert_eq!(tail_utf8_chars("abcşğ", 2), "...[önceki 3 karakter kırpıldı]...\nşğ");
        let output = Arc::new(Mutex::new(String::new()));
        for _ in 0..3 {
            append_shared_output(&output, &"ğ".repeat(MAX_BG_OUTPUT_BYTES / 4));
        }
        append_shared_output(&output, "son");
        assert!(locked(&output).len() <= MAX_BG_OUTPUT_BYTES && locked(&output).ends_with("ğson"));
    }

    #[test]
    fn pending_recalls_are_capped_per_session() {
        let mut map = HashMap::new();
        for i in 0..25 {
            push_bg_recall_capped(&mut map, "s1", format!("m{i}"));
        }
        assert_eq!((map["s1"].len(), map["s1"][0].as_str()), (MAX_BG_RECALLS_PER_SESSION, "m9"));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_finished_job_wakes_the_chat_without_cutting_the_user_off() {
        let (state, _dir, seen) = app_with_model("bg_recall_busy", Duration::from_millis(900), "tamam").await;
        let sid = new_session(&state).await;
        let user_turn = start_turn(&state, &sid, &json!({ "content": "uzun soru" }), TurnStart::ReplaceActive).await.ok().unwrap();
        let refused = start_turn(&state, &sid, &json!({ "content": "araya giren" }), TurnStart::OnlyIfIdle).await.err().unwrap();
        assert_eq!(refused.status(), StatusCode::CONFLICT);
        eventually("istek modele gitti", || !locked(&seen).is_empty()).await;
        deliver_recall(&state, &tokio::runtime::Handle::current(), &sid, "[Arka Plan İşi Tamamlandı: job_x] derleme bitti".into());
        eventually("haber modele ulaştı", || locked(&seen).iter().any(|r| r["messages"].to_string().contains("derleme bitti"))).await;
        assert!(!locked(&user_turn.inner).cancelled, "kullanıcının turu kesildi");
        eventually("iki yanıt da kaydedildi", || saved_text(&state, &sid).contains("uzun soru") && saved_text(&state, &sid).matches("tamam\"").count() >= 1).await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn news_waits_for_the_next_message_when_there_is_no_model_or_the_user_stopped() {
        let (state, dir) = make_test_state("bg_recall_offline");
        let _dir = TestDirGuard(dir);
        let sid = new_session(&state).await;
        deliver_recall(&state, &tokio::runtime::Handle::current(), &sid, "haber".into());
        tokio::time::sleep(Duration::from_millis(1500)).await;
        assert_eq!(take_pending_bg_recalls(&sid), ["haber"], "model yokken haber kayboldu");

        let (state, _dir, seen) = app_with_model("bg_recall_stopped", Duration::from_secs(5), "tamam").await;
        let sid = new_session(&state).await;
        let turn = start_turn(&state, &sid, &json!({ "content": "soru" }), TurnStart::ReplaceActive).await.ok().unwrap();
        eventually("istek modele gitti", || !locked(&seen).is_empty()).await;
        deliver_recall(&state, &tokio::runtime::Handle::current(), &sid, "haber".into());
        locked(&turn.inner).cancelled = true;
        turn.notify.notify_waiters();
        eventually("tur kapandı", || locked(&turn.inner).done && !locked(&state.active_streams).contains_key(&sid)).await;
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert!(locked(&state.active_streams).is_empty(), "durdurulan sohbet kendiliğinden yeniden başladı");
        assert_eq!(take_pending_bg_recalls(&sid), ["haber"]);
    }

    #[tokio::test]
    async fn news_for_a_deleted_chat_is_dropped() {
        let (state, _dir, seen) = app_with_model("bg_recall_deleted", Duration::ZERO, "tamam").await;
        deliver_recall(&state, &tokio::runtime::Handle::current(), "silinmis", "haber".into());
        eventually("bekleyen silindi", || !locked(&BG_RECALLS).contains_key("silinmis")).await;
        assert!(locked(&seen).is_empty() && !session_exists_in_db(&state.paths.session_db, "silinmis"));
    }
}

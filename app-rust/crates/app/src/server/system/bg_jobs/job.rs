//! Arka plan işi, durumu ve kayıt listesi.

use minus_core::tool_names as tool;
use super::*;

pub(super) const MAX_BG_OUTPUT_BYTES: usize = 1024 * 1024;

pub(super) const MAX_BG_JOBS_RETAINED: usize = 48;

pub(super) const MAX_CONCURRENT_BG_JOBS: usize = 8;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Status {
    Running,
    Done,
    Failed,
    Killed,
}

impl Status {
    pub(super) fn as_str(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Done => "done",
            Self::Failed => "failed",
            Self::Killed => "killed",
        }
    }
}

pub(super) struct JobState {
    pub(super) status: Status,
    pub(super) exit_code: Option<i32>,
    pub(super) finished_ms: Option<i64>,
    /// Bitmiş hâlini model bir araç sonucunda gördü; aynı haber ikinci kez gönderilmez.
    pub(super) reported: bool,
    pub(super) child: Option<Child>,
    /// İşin bütün süreçlerini birlikte durdurmak için.
    pub(super) processes: Option<Job>,
}

pub(super) struct BgJob {
    pub(super) id: String,
    pub(super) command: String,
    pub(super) cwd: String,
    pub(super) pid: u32,
    pub(super) started_ms: i64,
    pub(super) session_id: Option<String>,
    pub(super) output: Arc<Mutex<String>>,
    pub(super) state: Mutex<JobState>,
    pub(super) finished: Condvar,
}

pub(super) static BG_JOBS: LazyLock<Mutex<HashMap<String, Arc<BgJob>>>> = LazyLock::new(Mutex::default);

pub(super) fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.locked()
}

/// Kimlik açılışa özgüdür: eski sohbetteki `job_…` yeniden başlatmadan sonra başka bir işi göstermez.
pub(super) fn next_job_id() -> String {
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
    pub(super) fn track(state: Option<&Arc<AppState>>, sid: Option<&str>, command: &str, cwd: &Path, child: Child, output: Arc<Mutex<String>>, readers: Vec<JoinHandle<()>>, started_ms: i64) -> Arc<Self> {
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
    pub(super) fn wait_exit(&self) -> Option<Option<ExitStatus>> {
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

    pub(super) fn finish(&self, exit: Option<ExitStatus>, exited_ms: i64) -> bool {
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
    pub(super) fn stop(&self) -> bool {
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

    pub(super) fn is_running(&self) -> bool {
        locked(&self.state).status == Status::Running
    }

    pub(super) fn output_tail(&self, max_chars: usize) -> String {
        tail_utf8_chars(locked(&self.output).trim_end(), max_chars)
    }

    /// Her görünümde bulunan alanlar.
    pub(super) fn summary(&self) -> Map<String, Value> {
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

    pub(super) fn recall_title(&self) -> String {
        format!("[Arka Plan İşi Tamamlandı: {}]", self.id)
    }

    pub(super) fn forget_recall(&self) {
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
    pub(super) fn first_look(&self) {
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
    pub(super) fn report(&self, sid: Option<&str>, tail_chars: usize) -> Map<String, Value> {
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

    pub(super) fn recall_message(&self) -> String {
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

pub(super) fn find_job(id: &str) -> Option<Arc<BgJob>> {
    locked(&BG_JOBS).get(id.trim()).cloned()
}

/// Bütün işler, başlama sırasıyla.
pub(super) fn all_jobs() -> Vec<Arc<BgJob>> {
    let mut jobs: Vec<Arc<BgJob>> = locked(&BG_JOBS).values().cloned().collect();
    jobs.sort_by(|a, b| (a.started_ms, a.id.len(), &a.id).cmp(&(b.started_ms, b.id.len(), &b.id)));
    jobs
}

pub(super) fn prune_finished_jobs(jobs: &mut HashMap<String, Arc<BgJob>>) {
    while jobs.len() >= MAX_BG_JOBS_RETAINED {
        let Some(oldest) = jobs.values().filter(|j| !j.is_running()).min_by_key(|j| j.started_ms).map(|j| j.id.clone()) else { return };
        jobs.remove(&oldest);
    }
}

pub(in super::super) fn kill_all_bg_jobs() {
    for job in all_jobs() {
        job.stop();
    }
}

/// Verilen işi süreç ağacıyla birlikte durdurur; böyle çalışan bir iş yoksa `false`.
pub(crate) fn stop_bg_job_by_id(job_id: &str) -> bool {
    find_job(job_id).is_some_and(|job| job.stop())
}

pub(in super::super) fn bg_telemetry_snapshot() -> (usize, u64, Vec<Value>) {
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
                ("tool_name".to_string(), json!(tool::RUN_BACKGROUND_JOB)),
                ("started_at_ms".to_string(), json!(j.started_ms)),
                ("source".to_string(), json!("bg_job")),
            ]);
            Value::Object(s)
        })
        .collect()
}

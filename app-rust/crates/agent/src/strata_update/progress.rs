//! Güncellemenin anlık durumu, başlatma ve iptal.

use minus_core::Locked as _;
use super::*;

/// Süre sınırı toplam süreye değil sessizliğe konur: yavaş hatta indirme uzun sürer ama ilerleme bildirir.
pub(super) const SILENCE_LIMIT: Duration = Duration::from_secs(300);

#[derive(Clone, Default, PartialEq, Debug, Serialize)]
pub struct Progress {
    pub(super) active: bool,
    pub(super) phase: String,
    /// Strata'nın bileşen adı; `check` satırlarındaki `component` ile aynıdır.
    pub(super) component: String,
    pub(super) message: String,
    /// Strata'nın kendi (İngilizce) iletisi.
    pub(super) detail: String,
    pub(super) done_bytes: u64,
    pub(super) total_bytes: u64,
    pub(super) overall_done_bytes: u64,
    pub(super) bytes_per_second: u64,
    pub(super) eta_seconds: Option<u64>,
    pub(super) completed_components: Vec<String>,
    pub(super) can_cancel: bool,
    pub(super) cancelled: bool,
    pub(super) ok: Option<bool>,
    pub(super) error: Option<String>,
    /// İş için durdurulan model yeniden açıldı mı? Model çalışmıyorduysa boştur.
    pub(super) model_restarted: Option<bool>,
}

pub(super) static JOB: Mutex<Option<Progress>> = Mutex::new(None);

pub(super) static CANCEL: AtomicBool = AtomicBool::new(false);

pub(super) const RESTARTING: &str = "restarting";

pub(super) fn with_job<T>(f: impl FnOnce(&mut Progress) -> T) -> T {
    f(JOB.locked().get_or_insert_default())
}

pub fn progress() -> Value {
    with_job(|job| json!(job))
}

/// İş motor dosyalarını değiştirirken model açılamaz.
pub(crate) fn holds_engine() -> bool {
    with_job(|job| job.active && job.phase != RESTARTING)
}

/// İşi başlatıp hemen döner. Süren bir iş varsa yenisi başlamaz.
pub fn start(state: Arc<AppState>) -> Result<(), String> {
    begin()?;
    std::thread::spawn(move || {
        let _end = EndOnDrop;
        let profile = active_strata_profile();
        let was_running = is_strata_managed_by_minus(&state);
        let result = free_engine(&state).and_then(|()| update_components());
        let restarted = (was_running && !port_open(state.paths.strata_port)).then(|| {
            with_job(|p| {
                p.phase = RESTARTING.into();
                p.message = "Model yeniden açılıyor…".into();
                p.can_cancel = false;
            });
            start_strata_server(&state, profile.as_deref().and_then(Path::to_str))["ok"] == true
        });
        finish(result, restarted);
    });
    Ok(())
}

/// İndirmeyi durdurur; inen kısım saklanır ve sonraki güncelleme oradan sürer. Kurulum başladıysa artık durdurulamaz.
pub fn cancel() -> bool {
    with_job(|job| {
        let can = job.active && job.can_cancel;
        CANCEL.store(can, Ordering::Release);
        can
    })
}

pub(super) fn begin() -> Result<(), String> {
    with_job(|job| {
        if job.active {
            return Err("Strata güncellemesi zaten sürüyor.".to_string());
        }
        CANCEL.store(false, Ordering::Release);
        *job = Progress { active: true, phase: "preparing".into(), message: "Hazırlanıyor…".into(), ..Default::default() };
        Ok(())
    })
}

pub(super) enum Failure {
    Cancelled,
    Error { message: String, detail: String },
}

impl Failure {
    pub(super) fn new(message: impl Into<String>, detail: impl Into<String>) -> Self {
        Self::Error { message: message.into(), detail: detail.into() }
    }
}

pub(super) fn finish(result: Result<(), Failure>, model_restarted: Option<bool>) {
    with_job(|job| {
        job.active = false;
        job.can_cancel = false;
        job.model_restarted = model_restarted;
        job.ok = Some(result.is_ok());
        job.phase = if result.is_ok() { "done" } else { "error" }.into();
        match result {
            Ok(()) => {
                job.message = "Strata güncellendi.".into();
                job.detail.clear();
            }
            Err(Failure::Cancelled) => {
                job.cancelled = true;
                job.message = "Güncelleme durduruldu. İnen kısım saklandı; yeniden başlatınca kaldığı yerden sürer.".into();
                job.detail.clear();
            }
            Err(Failure::Error { message, detail }) => {
                job.message = message.clone();
                job.error = Some(message);
                job.detail = detail;
            }
        }
    });
}

/// İş beklenmedik biçimde yarıda kalırsa arayüz sonsuza dek beklemesin.
pub(super) struct EndOnDrop;

impl Drop for EndOnDrop {
    fn drop(&mut self) {
        if with_job(|job| job.active) {
            finish(Err(Failure::new("Güncelleme beklenmedik biçimde yarıda kaldı.", "")), None);
        }
    }
}

impl Progress {
    /// `strata update --output jsonl` akışındaki bir olayı işler.
    pub(super) fn apply(&mut self, event: &Value) {
        let kind = event["event"].as_str().unwrap_or("");
        if !matches!(kind, "progress" | "phase" | "waiting") {
            return;
        }
        let component = event["component"].as_str().unwrap_or("");
        if !component.is_empty() && component != self.component {
            self.complete_current();
            self.component = component.to_string();
        }
        self.phase = event["phase"].as_str().unwrap_or(kind).to_string();
        self.can_cancel = matches!(self.phase.as_str(), "feed" | "download");
        self.detail = event["message"].as_str().unwrap_or("").trim().to_string();
        self.message = message_of(&self.phase, &self.detail).to_string();
        if kind == "progress" {
            let bytes = |key: &str| event[key].as_u64().unwrap_or(0);
            let earlier = self.overall_done_bytes - self.done_bytes;
            (self.done_bytes, self.total_bytes, self.bytes_per_second) = (bytes("done"), bytes("total"), bytes("bytes_per_second"));
            self.overall_done_bytes = earlier + self.done_bytes;
            let left = self.total_bytes.saturating_sub(self.done_bytes);
            self.eta_seconds = (left > 0 && self.bytes_per_second > 0).then(|| left.div_ceil(self.bytes_per_second));
        } else if self.phase == "done" {
            self.complete_current();
        } else if self.phase != "download" {
            (self.bytes_per_second, self.eta_seconds) = (0, None);
        }
    }

    pub(super) fn complete_current(&mut self) {
        if !self.component.is_empty() && !self.completed_components.contains(&self.component) {
            self.completed_components.push(self.component.clone());
        }
        // Biten paketin baytları genel toplamda kalır.
        (self.done_bytes, self.total_bytes, self.bytes_per_second, self.eta_seconds) = (0, 0, 0, None);
    }
}

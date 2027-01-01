//! Strata güncellemesi. İş arka planda yürür: arayüz `progress()` ile izler, kapanıp açılsa da
//! süren işe yeniden bağlanır. Çalışan model iş için durdurulur, iş nasıl biterse bitsin yeniden açılır.

use crate::{
    strata_mgr::{
        active_strata_profile, allowed_strata_profile_roots, canonicalize_script_in_dir, configure_isolated_python_cmd, find_strata_runtime,
        is_strata_managed_by_minus, local_appdata_dir, parse_semver_key, run_command_output_with_timeout, start_strata_server,
        stop_strata_server, strip_utf8_bom,
    },
    AppState,
};
use minus_core::port_open;
use serde::Serialize;
use serde_json::{json, Value};
use std::{
    fs,
    io::{BufRead, BufReader, Read},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, RecvTimeoutError},
        Arc, Mutex, PoisonError,
    },
    time::{Duration, Instant},
};

/// Süre sınırı toplam süreye değil sessizliğe konur: yavaş hatta indirme uzun sürer ama ilerleme bildirir.
const SILENCE_LIMIT: Duration = Duration::from_secs(300);

#[derive(Clone, Default, PartialEq, Debug, Serialize)]
pub struct Progress {
    active: bool,
    phase: String,
    /// Strata'nın bileşen adı; `check` satırlarındaki `component` ile aynıdır.
    component: String,
    message: String,
    /// Strata'nın kendi (İngilizce) iletisi.
    detail: String,
    done_bytes: u64,
    total_bytes: u64,
    overall_done_bytes: u64,
    bytes_per_second: u64,
    eta_seconds: Option<u64>,
    completed_components: Vec<String>,
    can_cancel: bool,
    cancelled: bool,
    ok: Option<bool>,
    error: Option<String>,
    /// İş için durdurulan model yeniden açıldı mı? Model çalışmıyorduysa boştur.
    model_restarted: Option<bool>,
}

static JOB: Mutex<Option<Progress>> = Mutex::new(None);
static CANCEL: AtomicBool = AtomicBool::new(false);
const RESTARTING: &str = "restarting";

fn with_job<T>(f: impl FnOnce(&mut Progress) -> T) -> T {
    f(JOB.lock().unwrap_or_else(PoisonError::into_inner).get_or_insert_default())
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

fn begin() -> Result<(), String> {
    with_job(|job| {
        if job.active {
            return Err("Strata güncellemesi zaten sürüyor.".to_string());
        }
        CANCEL.store(false, Ordering::Release);
        *job = Progress { active: true, phase: "preparing".into(), message: "Hazırlanıyor…".into(), ..Default::default() };
        Ok(())
    })
}

enum Failure {
    Cancelled,
    Error { message: String, detail: String },
}

impl Failure {
    fn new(message: impl Into<String>, detail: impl Into<String>) -> Self {
        Self::Error { message: message.into(), detail: detail.into() }
    }
}

fn finish(result: Result<(), Failure>, model_restarted: Option<bool>) {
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
struct EndOnDrop;

impl Drop for EndOnDrop {
    fn drop(&mut self) {
        if with_job(|job| job.active) {
            finish(Err(Failure::new("Güncelleme beklenmedik biçimde yarıda kaldı.", "")), None);
        }
    }
}

fn free_engine(state: &AppState) -> Result<(), Failure> {
    if !is_strata_managed_by_minus(state) && !port_open(state.paths.strata_port) {
        return Ok(());
    }
    with_job(|job| {
        job.phase = "stopping".into();
        job.message = "Çalışan model durduruluyor…".into();
    });
    let stopped = stop_strata_server(state);
    if stopped["ok"] == true {
        return Ok(());
    }
    Err(Failure::new(stopped["error"].as_str().unwrap_or("Çalışan model durdurulamadı; hiçbir şey değiştirilmedi."), ""))
}

fn update_components() -> Result<(), Failure> {
    let result = run_update();
    if let (Ok(()), Some(local)) = (&result, local_appdata_dir()) {
        let components = local.join("Strata").join("components");
        prune_old_strata_components(&components);
        sync_strata_profile_vision_exe_in_dirs(&components, &allowed_strata_profile_roots());
    }
    result
}

fn strata_command(args: &[&str]) -> Result<Command, Failure> {
    let (python, control) = find_strata_runtime().ok_or_else(|| Failure::new("Strata bu bilgisayarda bulunamadı.", ""))?;
    let script = canonicalize_script_in_dir(&control, "strata.py").map_err(|e| Failure::new("Strata bulunamadı.", e))?;
    let mut cmd = Command::new(python);
    configure_isolated_python_cmd(&mut cmd, &control);
    cmd.arg(script).args(args);
    Ok(cmd)
}

/// Tek yanıtlı bir Strata komutu çalıştırır.
fn strata_json(args: &[&str], timeout: Duration) -> Result<Value, Failure> {
    let mut cmd = strata_command(args)?;
    cmd.args(["--output", "json"]);
    let out = run_command_output_with_timeout(&mut cmd, timeout).map_err(|e| Failure::new("Strata yanıt vermedi.", e))?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let answer = stdout.lines().rev().find_map(|l| serde_json::from_str::<Value>(l.trim()).ok());
    match answer {
        Some(v) if v["ok"] == false => Err(failure_of(&v).unwrap_or_else(|| Failure::new("Strata işlemi tamamlanamadı.", ""))),
        Some(v) if out.status.success() => Ok(v),
        _ => Err(Failure::new("Strata yanıtı okunamadı.", String::from_utf8_lossy(&out.stderr).trim())),
    }
}

/// Strata indirme ve yazma hatalarının hepsini 6 koduyla bildirir; asıl neden metnin içindedir. Windows metni kendi
/// dilinde yazdığı için önce hata numarasına bakılır. Tanınmayan neden tahmin edilmez.
fn download_problem(detail: &str) -> &'static str {
    let low = detail.to_lowercase();
    let has = |marks: &[&str]| marks.iter().any(|m| low.contains(m));
    if has(&["winerror 112]", "winerror 39]", "errno 28]", "no space", "not enough space", "disk full"]) {
        "İndirilemedi, diskte yer kalmamış. Yer açıp yeniden dene; önceki sürüm kullanılıyor."
    } else if has(&["winerror 32]", "winerror 33]", "used by another process"]) {
        "Kurulamadı, bir Strata dosyasını başka bir program kullanıyor. O programı kapatıp yeniden dene; önceki sürüm kullanılıyor."
    } else if has(&["winerror 5]", "errno 13]", "permission denied", "access is denied"]) {
        "Kurulamadı, Windows Strata klasörüne yazmaya izin vermedi. Virüs koruman engelliyor olabilir; önceki sürüm kullanılıyor."
    } else if has(&["http error 5", "http error 403", "http error 404", "http error 429"]) {
        "İndirilemedi, indirme sunucusu dosyayı vermedi. Biraz sonra yeniden dene; önceki sürüm kullanılıyor."
    } else if has(&["getaddrinfo", "timed out", "timeout", "urlopen", "unreachable", "connection", "winerror 100", "winerror 1100", "errno 1100", "name resolution"]) {
        "İndirilemedi, internete ulaşılamadı. Bağlantını denetleyip yeniden dene; önceki sürüm kullanılıyor."
    } else {
        "İndirilemedi ya da diske yazılamadı; önceki sürüm kullanılıyor."
    }
}

fn failure_of(answer: &Value) -> Option<Failure> {
    let failed = answer["results"].as_array().into_iter().flatten().find(|r| r["status"] == "failed");
    let (code, detail) = match failed {
        Some(row) => (&row["exit_code"], &row["error"]),
        None if answer["ok"] == false => (&answer["error"]["code"], &answer["error"]["message"]),
        None => return None,
    };
    let detail = detail.as_str().unwrap_or("").trim();
    Some(match code.as_i64() {
        Some(130) => Failure::Cancelled,
        Some(5) => Failure::new("Paket doğrulamayı geçmedi ya da bu bilgisayara uymuyor; önceki sürüm kullanılıyor.", detail),
        Some(6) => Failure::new(download_problem(detail), detail),
        Some(7) => Failure::new("Motor başka bir program tarafından kullanılıyor; onu kapatıp yeniden dene.", detail),
        _ => Failure::new("Güncelleme tamamlanamadı; önceki sürüm kullanılıyor.", detail),
    })
}

fn run_update() -> Result<(), Failure> {
    let mut child = strata_command(&["update", "--yes", "--stop-model", "--output", "jsonl"])?
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| Failure::new("Güncelleme başlatılamadı.", e.to_string()))?;
    let _ = minus_core::assign_child_to_global_job(&child);
    let (Some(stdout), Some(stderr)) = (child.stdout.take(), child.stderr.take()) else {
        minus_core::kill_process_tree(&mut child);
        return Err(Failure::new("Güncelleme başlatılamadı.", "stdout"));
    };
    let errors = std::thread::spawn(move || {
        let mut text = Vec::new();
        let _ = BufReader::new(stderr).read_to_end(&mut text);
        String::from_utf8_lossy(&text).trim().to_string()
    });
    let (tx, lines) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if tx.send(line).is_err() {
                break;
            }
        }
    });

    let mut failure = None;
    let mut finished = false;
    let mut last_line = Instant::now();
    loop {
        match lines.recv_timeout(Duration::from_millis(300)) {
            Ok(line) => {
                last_line = Instant::now();
                let Ok(event) = serde_json::from_str::<Value>(line.trim()) else { continue };
                with_job(|job| job.apply(&event));
                failure = failure_of(&event).or(failure);
                finished |= event["ok"] == true;
            }
            Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) if last_line.elapsed() > SILENCE_LIMIT => {
                failure = Some(Failure::new("Strata 5 dakika boyunca yanıt vermedi; güncelleme durduruldu.", ""));
                minus_core::kill_process_tree(&mut child);
                break;
            }
            Err(RecvTimeoutError::Timeout) => {}
        }
        // İptal istenirken kurulum başladıysa yarıda kesilmez.
        if CANCEL.swap(false, Ordering::AcqRel) && with_job(|job| job.can_cancel) {
            minus_core::kill_process_tree(&mut child);
            return Err(Failure::Cancelled);
        }
    }
    let exited_well = child.wait().is_ok_and(|status| status.success());
    match failure {
        Some(failure) => Err(failure),
        None if exited_well || finished => Ok(()),
        None => Err(Failure::new("Güncelleme tamamlanamadı.", errors.join().unwrap_or_default())),
    }
}

impl Progress {
    /// `strata update --output jsonl` akışındaki bir olayı işler.
    fn apply(&mut self, event: &Value) {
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

    fn complete_current(&mut self) {
        if !self.component.is_empty() && !self.completed_components.contains(&self.component) {
            self.completed_components.push(self.component.clone());
        }
        // Biten paketin baytları genel toplamda kalır.
        (self.done_bytes, self.total_bytes, self.bytes_per_second, self.eta_seconds) = (0, 0, 0, None);
    }
}

fn message_of(phase: &str, detail: &str) -> &'static str {
    match phase {
        "feed" => "İmzalı güncelleme listesi okunuyor…",
        "download" => "İndiriliyor…",
        "verify" if detail.starts_with("Unpacking") => "Paket açılıyor…",
        "verify" => "İmza ve dosyalar doğrulanıyor…",
        "test" => "Yeni sürüm deneniyor…",
        "switch" => "Yeni sürüme geçiliyor…",
        "repair" => "Bozuk paket yenileniyor…",
        "waiting" => "Çalışan motorun kapanması bekleniyor…",
        "done" => "Bileşen kuruldu.",
        _ => "Güncelleme sürüyor…",
    }
}

/// İmzalı güncelleme listesini okur; hiçbir şey indirmez, değiştirmez.
pub fn check() -> Value {
    match strata_json(&["update", "--check"], Duration::from_secs(60)) {
        Ok(raw) => report(&raw),
        Err(Failure::Error { message, detail }) => json!({ "ok": false, "has_update": false, "error": message, "detail": detail }),
        Err(Failure::Cancelled) => json!({ "ok": false, "has_update": false, "error": "Güncelleme denetimi durduruldu." }),
    }
}

/// Strata raporundan güncellenecek bileşenleri çıkarır. Strata'nın kendi masaüstü uygulaması yer almaz: onu Minus güncellemez.
fn report(raw: &Value) -> Value {
    let version = |v: &Value| v.as_str().or_else(|| v["version"].as_str()).unwrap_or("").to_string();
    let shapes = raw["shape_engines"].as_array().into_iter().flatten().map(|r| {
        let name = r["shape"].as_str().unwrap_or("");
        (r["component"].as_str().unwrap_or(name), r["title"].as_str().unwrap_or(name), r)
    });
    let shared = [("engine", "Genel motor", &raw["engine"]), ("control", "Strata Control", &raw["control"])];
    let items: Vec<Value> = shapes
        .chain(shared)
        .filter(|(_, _, r)| matches!(r["status"].as_str(), Some("available" | "install")))
        .map(|(component, title, r)| {
            json!({
                "component": component,
                "title": title,
                "installed": version(&r["installed"]),
                "offered": version(&r["offered"]),
                "download_bytes": r["download_bytes"].as_u64().unwrap_or(0),
            })
        })
        .collect();
    json!({ "ok": true, "has_update": !items.is_empty(), "items": items })
}

fn read_json(path: &Path) -> Value {
    fs::read_to_string(path).ok().and_then(|s| serde_json::from_str(strip_utf8_bom(&s)).ok()).unwrap_or(Value::Null)
}

/// Bir sürüm dizininde yalnızca aktif/en yeni sürüm ile 1 önceki (rollback) sürümü tutup daha eskilerini siler.
fn prune_version_dir(dir: &Path, keep_names: &[String], max_keep: usize) -> Vec<String> {
    let Ok(rd) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut dirs: Vec<(String, PathBuf)> = rd
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            if !p.is_dir() {
                return None;
            }
            let name = p.file_name()?.to_str()?.to_string();
            if !name.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false) {
                return None;
            }
            Some((name, p))
        })
        .collect();
    if dirs.len() <= max_keep {
        return Vec::new();
    }
    dirs.sort_by(|(a, _), (b, _)| parse_semver_key(b).cmp(&parse_semver_key(a)).then_with(|| b.cmp(a)));

    let mut keep: std::collections::HashSet<String> = std::collections::HashSet::new();
    for k in keep_names {
        let t = k.trim();
        if !t.is_empty() && dirs.iter().any(|(n, _)| n == t) {
            keep.insert(t.to_string());
        }
    }
    for (name, _) in &dirs {
        if keep.len() >= max_keep {
            break;
        }
        keep.insert(name.clone());
    }

    let mut removed = Vec::new();
    for (name, path) in dirs {
        if !keep.contains(&name) && fs::remove_dir_all(&path).is_ok() {
            removed.push(path.to_string_lossy().into_owned());
        }
    }
    removed
}

/// Strata `control`, ana `engine` ve `shapes/*/engine` klasörlerinde yalnızca aktif + 1 önceki sürümü bırakır.
fn prune_old_strata_components(components_dir: &Path) -> Vec<String> {
    let mut removed = Vec::new();
    let state_json = read_json(&components_dir.join(".updates").join("state.json"));

    // 1) control
    let mut ctrl_keep = Vec::new();
    if let Ok(raw) = fs::read_to_string(components_dir.join("control").join("active.json"))
        && let Ok(v) = serde_json::from_str::<Value>(&raw)
            && let Some(f) = v.get("folder").or_else(|| v.get("version")).and_then(|x| x.as_str()) {
                ctrl_keep.push(f.to_string());
            }
    if let Some(prev) = state_json.pointer("/control/previous/folder").and_then(|v| v.as_str()) {
        ctrl_keep.push(prev.to_string());
    }
    removed.extend(prune_version_dir(&components_dir.join("control"), &ctrl_keep, 2));

    // 2) ana engine
    let mut eng_keep = Vec::new();
    if let Some(pin) = state_json.pointer("/engine/pinned").and_then(|v| v.as_str()) {
        eng_keep.push(pin.to_string());
    }
    if let Some(act) = state_json.pointer("/engine/active").and_then(|v| v.as_str()) {
        eng_keep.push(act.to_string());
    }
    if let Some(prev) = state_json.pointer("/engine/previous").and_then(|v| v.as_str()) {
        eng_keep.push(prev.to_string());
    }
    removed.extend(prune_version_dir(&components_dir.join("engine"), &eng_keep, 2));

    // 3) shapes/*/engine
    let shapes_dir = components_dir.join("shapes");
    if let Ok(rd) = fs::read_dir(&shapes_dir) {
        for entry in rd.flatten() {
            let sp = entry.path();
            if !sp.is_dir() {
                continue;
            }
            let mut sh_keep = Vec::new();
            if let Ok(raw) = fs::read_to_string(sp.join(".updates").join("state.json"))
                && let Ok(v) = serde_json::from_str::<Value>(strip_utf8_bom(&raw)) {
                    for ptr in [
                        "/engine/pinned",
                        "/engine/active",
                        "/engine/unproven/folder",
                        "/engine/proven_folder",
                        "/engine/previous",
                    ] {
                        if let Some(folder) = v.pointer(ptr).and_then(|x| x.as_str()) {
                            let s = folder.trim().to_string();
                            if !s.is_empty() && !sh_keep.contains(&s) {
                                sh_keep.push(s);
                            }
                        }
                    }
                }
            removed.extend(prune_version_dir(&sp.join("engine"), &sh_keep, 2));
        }
    }
    removed
}

fn find_active_vision_exe_in_engine_dir(engine_dir: &Path, active_hint: Option<&str>) -> Option<PathBuf> {
    if let Some(hint) = active_hint.map(str::trim).filter(|s| !s.is_empty()) {
        let cand = engine_dir.join(hint).join("strata-vision.exe");
        if cand.is_file() {
            return Some(cand);
        }
    }
    let Ok(rd) = fs::read_dir(engine_dir) else {
        return None;
    };
    let mut dirs: Vec<(String, PathBuf)> = rd
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            if !p.is_dir() {
                return None;
            }
            let name = p.file_name()?.to_str()?.to_string();
            if !name.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false) {
                return None;
            }
            let vis = p.join("strata-vision.exe");
            if vis.is_file() {
                Some((name, vis))
            } else {
                None
            }
        })
        .collect();
    dirs.sort_by(|(a, _), (b, _)| parse_semver_key(b).cmp(&parse_semver_key(a)).then_with(|| b.cmp(a)));
    dirs.into_iter().next().map(|(_, p)| p)
}

/// Güncelleme/budama sonrası Strata profillerindeki eski veya silinmiş `vision.exe` yollarını
/// ilgili şeklin/ana motorun aktif `strata-vision.exe` yoluna senkronize eder.
fn sync_strata_profile_vision_exe_in_dirs(
    components_dir: &Path,
    profile_roots: &[(PathBuf, Option<&str>)],
) -> Vec<String> {
    let mut updated_profiles = Vec::new();
    let state_json = read_json(&components_dir.join(".updates").join("state.json"));
    let main_active = state_json.pointer("/engine/pinned").or_else(|| state_json.pointer("/engine/active")).and_then(|v| v.as_str());
    let main_vision = find_active_vision_exe_in_engine_dir(&components_dir.join("engine"), main_active);

    let mut shape_visions: std::collections::HashMap<String, PathBuf> = std::collections::HashMap::new();
    if let Ok(rd) = fs::read_dir(components_dir.join("shapes")) {
        for entry in rd.flatten() {
            let sp = entry.path();
            if !sp.is_dir() {
                continue;
            }
            let Some(shape_name) = sp.file_name().and_then(|n| n.to_str()).map(|s| s.to_ascii_lowercase()) else {
                continue;
            };
            let st_val: Value = fs::read_to_string(sp.join(".updates").join("state.json"))
                .ok()
                .and_then(|s| serde_json::from_str(strip_utf8_bom(&s)).ok())
                .unwrap_or(Value::Null);
            let sh_active = st_val
                .pointer("/engine/pinned")
                .or_else(|| st_val.pointer("/engine/active"))
                .or_else(|| st_val.pointer("/engine/unproven/folder"))
                .or_else(|| st_val.pointer("/engine/proven_folder"))
                .and_then(|v| v.as_str());
            if let Some(vis) = find_active_vision_exe_in_engine_dir(&sp.join("engine"), sh_active) {
                shape_visions.insert(shape_name, vis);
            }
        }
    }

    for (root, prefix_opt) in profile_roots {
        let Ok(rd) = fs::read_dir(root) else {
            continue;
        };
        for entry in rd.flatten() {
            let path = entry.path();
            if !path.is_file() || path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            if let Some(pref) = prefix_opt {
                let fname = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
                if !fname.starts_with(pref) {
                    continue;
                }
            }
            let _writing = crate::strata_mgr::profile_write_lock();
            let Ok(raw) = fs::read_to_string(&path) else {
                continue;
            };
            let Ok(mut cfg) = serde_json::from_str::<Value>(strip_utf8_bom(&raw)) else {
                continue;
            };
            let Some(cur_exe) = cfg.pointer("/vision/exe").and_then(|v| v.as_str()).map(|s| s.trim().to_string()) else {
                continue;
            };
            if cur_exe.is_empty() {
                continue;
            }
            let cur_norm = cur_exe.replace('/', "\\").to_ascii_lowercase();
            let target_vis: Option<&PathBuf> = if let Some(idx) = cur_norm.find("\\shapes\\") {
                let rest = &cur_norm[idx + "\\shapes\\".len()..];
                let shape = rest.split('\\').next().unwrap_or("");
                shape_visions.get(shape).or(main_vision.as_ref())
            } else if cur_norm.contains("\\components\\engine\\") {
                main_vision.as_ref()
            } else {
                None
            };
            let Some(new_vis) = target_vis else {
                continue;
            };
            let new_exe_str = new_vis.to_string_lossy().into_owned();
            if cur_exe.eq_ignore_ascii_case(&new_exe_str) {
                continue;
            }
            if let Some(vis_obj) = cfg.get_mut("vision").and_then(|v| v.as_object_mut()) {
                vis_obj.insert("exe".to_string(), json!(new_exe_str));
            } else {
                continue;
            }
            if let Ok(formatted) = serde_json::to_string_pretty(&cfg) {
                let tmp = path.with_file_name(format!(".{}.vis.tmp", path.file_name().and_then(|n| n.to_str()).unwrap_or("strata")));
                if fs::write(&tmp, &formatted).is_ok() {
                    if fs::rename(&tmp, &path).is_err() {
                        let _ = fs::write(&path, &formatted);
                        let _ = fs::remove_file(&tmp);
                    }
                    updated_profiles.push(path.to_string_lossy().into_owned());
                }
            }
        }
    }
    updated_profiles
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn report_shows_only_what_minus_can_update() {
        let raw = json!({
            "ok": true,
            "engine": { "status": "current", "installed": { "version": "0.1.97" }, "offered": { "version": "0.1.97" }, "download_bytes": 680 },
            "shape_engines": [{ "shape": "q4_lite", "component": "strata-q4-lite", "title": "Qwen4-35B-A3B", "status": "available",
                "installed": "0.1.99", "offered": "0.1.100", "download_bytes": 708 }],
            "control": { "status": "current", "installed": "0.1.100", "offered": "0.1.100", "download_bytes": 64 },
            "app": { "status": "available", "offered": "0.2.48", "download_bytes": 87 }
        });
        let expected = json!([{ "component": "strata-q4-lite", "title": "Qwen4-35B-A3B", "installed": "0.1.99", "offered": "0.1.100", "download_bytes": 708 }]);
        assert_eq!(report(&raw)["items"], expected);
        assert_eq!(report(&json!({ "app": raw["app"], "engine": raw["engine"] })), json!({ "ok": true, "has_update": false, "items": [] }));
    }

    #[test]
    fn progress_follows_the_strata_event_stream() {
        let mut p = Progress { active: true, ..Default::default() };
        let phase = |phase: &str, component: &str, message: &str| json!({ "event": "phase", "phase": phase, "component": component, "message": message });
        let bytes = |component: &str, done: u64, total: u64| {
            json!({ "event": "progress", "phase": "download", "component": component, "done": done, "total": total, "bytes_per_second": 10 })
        };
        p.apply(&phase("download", "control", "Downloading Control"));
        assert!(p.can_cancel);
        p.apply(&bytes("control", 40, 100));
        assert_eq!((p.done_bytes, p.eta_seconds), (40, Some(6)));
        p.apply(&bytes("control", 100, 100));
        p.apply(&phase("test", "control", "Test-starting Control 0.1.100"));
        assert!(!p.can_cancel && p.message == "Yeni sürüm deneniyor…" && p.detail == "Test-starting Control 0.1.100");
        assert!(p.completed_components.is_empty());

        p.apply(&bytes("strata-q4-lite", 50, 700));
        assert_eq!((p.completed_components.as_slice(), p.overall_done_bytes), (&["control".to_string()][..], 150));
        p.apply(&bytes("strata-q4-lite", 700, 700));
        p.apply(&phase("done", "strata-q4-lite", ""));
        assert_eq!((p.completed_components.len(), p.overall_done_bytes), (2, 800));
        let before = p.clone();
        p.apply(&json!({ "ok": true, "results": [] }));
        assert_eq!(p, before);
    }

    #[test]
    fn a_failed_download_says_why() {
        for (detail, wanted) in [
            ("[WinError 112] Diskte yeterli yer yok: 'C:\\\\strata\\\\x.zip'", "yer kalmamış"),
            ("OSError: [Errno 28] No space left on device", "yer kalmamış"),
            ("[WinError 32] Dosya başka bir işlem tarafından kullanıldığından", "başka bir program"),
            ("[WinError 5] Erişim engellendi", "izin vermedi"),
            ("<urlopen error [Errno 11001] getaddrinfo failed>", "internete ulaşılamadı"),
            ("The read operation timed out", "internete ulaşılamadı"),
            ("HTTP Error 503: Service Unavailable", "sunucusu"),
            ("sha256 mismatch", "ya da diske"),
            ("", "ya da diske"),
        ] {
            assert!(download_problem(detail).contains(wanted), "{detail}");
        }
    }

    #[test]
    fn a_failed_component_is_reported_even_without_a_top_level_error() {
        let partly = json!({ "ok": false, "results": [
            { "component": "control", "status": "updated" },
            { "component": "strata-q4-lite", "status": "failed", "exit_code": 6, "error": "no space" }
        ] });
        let Some(Failure::Error { message, detail }) = failure_of(&partly) else { panic!() };
        assert!(message.starts_with("İndirilemedi") && detail == "no space");
        assert!(matches!(failure_of(&json!({ "ok": false, "error": { "code": 130, "message": "stopped" } })), Some(Failure::Cancelled)));
        assert!(failure_of(&json!({ "ok": true, "results": [{ "status": "updated" }] })).is_none());
        assert!(failure_of(&json!({ "event": "progress" })).is_none());
    }

    #[test]
    fn job_is_exclusive_and_always_ends() {
        begin().unwrap();
        assert!(begin().is_err() && holds_engine());
        assert!(!cancel(), "kurulum hazırlanırken durdurulacak indirme yok");
        drop(EndOnDrop);
        assert!(!holds_engine());
        assert_eq!(progress()["ok"], false);
        begin().unwrap();
        finish(Ok(()), Some(true));
        assert_eq!((&progress()["phase"], &progress()["model_restarted"]), (&json!("done"), &json!(true)));
    }

    #[test]
    fn prunes_strata_versions_keeping_only_active_and_single_previous() {
        let root = std::env::temp_dir().join(format!("minus_strata_prune_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join(".updates")).unwrap();
        fs::create_dir_all(root.join("control").join("0.1.96")).unwrap();
        fs::create_dir_all(root.join("control").join("0.1.98")).unwrap();
        fs::create_dir_all(root.join("control").join("0.1.99")).unwrap();
        fs::write(root.join("control").join("active.json"), r#"{"folder":"0.1.99"}"#).unwrap();

        for v in ["0.1.91-windows-x86_64-cuda-cuda13", "0.1.94-windows-x86_64-cuda-cuda13", "0.1.97-windows-x86_64-cuda-cuda13"] {
            fs::create_dir_all(root.join("engine").join(v)).unwrap();
        }
        fs::write(
            root.join(".updates").join("state.json"),
            r#"{"control":{"previous":{"folder":"0.1.98"}},"engine":{"active":"0.1.97-windows-x86_64-cuda-cuda13","previous":"0.1.94-windows-x86_64-cuda-cuda13"}}"#,
        ).unwrap();

        for v in ["0.1.94-windows-x86_64-cuda-cuda13", "0.1.97-windows-x86_64-cuda-cuda13", "0.1.99-windows-x86_64-cuda-cuda13"] {
            fs::create_dir_all(root.join("shapes").join("dsv41").join("engine").join(v)).unwrap();
        }

        let removed = prune_old_strata_components(&root);
        assert_eq!(removed.len(), 3, "removed: {removed:?}");
        assert!(!root.join("control").join("0.1.96").exists());
        assert!(root.join("control").join("0.1.98").exists());
        assert!(root.join("control").join("0.1.99").exists());
        assert!(root.join("control").join("active.json").is_file());
        assert!(!root.join("engine").join("0.1.91-windows-x86_64-cuda-cuda13").exists());
        assert!(root.join("engine").join("0.1.94-windows-x86_64-cuda-cuda13").exists());
        assert!(root.join("engine").join("0.1.97-windows-x86_64-cuda-cuda13").exists());
        assert!(!root.join("shapes").join("dsv41").join("engine").join("0.1.94-windows-x86_64-cuda-cuda13").exists());
        assert!(root.join("shapes").join("dsv41").join("engine").join("0.1.97-windows-x86_64-cuda-cuda13").exists());
        assert!(root.join("shapes").join("dsv41").join("engine").join("0.1.99-windows-x86_64-cuda-cuda13").exists());

        // İkinci çağrıda hiçbir şey silinmemeli (yalnızca 2 sürüm kaldı)
        assert!(prune_old_strata_components(&root).is_empty());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn sync_strata_profile_vision_exe_rewrites_stale_and_missing_versions() {
        let root = std::env::temp_dir().join(format!("minus_sync_vis_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let comp = root.join("components");
        let q4_eng = comp.join("shapes").join("q4_lite").join("engine");
        let new_ver = q4_eng.join("0.1.99-windows-x86_64-cuda-cuda13");
        let old_ver = q4_eng.join("0.1.97-windows-x86_64-cuda-cuda13");
        fs::create_dir_all(&new_ver).unwrap();
        fs::create_dir_all(&old_ver).unwrap();
        fs::create_dir_all(comp.join("shapes").join("q4_lite").join(".updates")).unwrap();
        let new_vis = new_ver.join("strata-vision.exe");
        fs::write(&new_vis, b"exe").unwrap();
        fs::write(old_ver.join("strata-vision.exe"), b"old").unwrap();
        let state_txt = json!({"engine":{"unproven":{"folder":"0.1.99-windows-x86_64-cuda-cuda13","version":"0.1.99"},"proven_folder":"0.1.97-windows-x86_64-cuda-cuda13","previous":"0.1.97-windows-x86_64-cuda-cuda13"}}).to_string();
        fs::write(comp.join("shapes").join("q4_lite").join(".updates").join("state.json"), state_txt).unwrap();

        let prof_dir = root.join("profiles");
        fs::create_dir_all(&prof_dir).unwrap();
        let p1 = prof_dir.join("strata-test.json");
        let dead_exe = q4_eng.join("0.1.93-windows-x86_64-cuda-cuda13").join("strata-vision.exe");
        let with_bom = format!("\u{FEFF}{}", json!({ "model_name": "qwen4", "vision": { "exe": dead_exe.to_string_lossy() } }));
        fs::write(&p1, with_bom).unwrap();

        let synced = sync_strata_profile_vision_exe_in_dirs(&comp, &[(prof_dir.clone(), Some("strata-"))]);
        assert_eq!(synced.len(), 1);
        let after: Value = serde_json::from_str(&fs::read_to_string(&p1).unwrap()).unwrap();
        assert_eq!(after["vision"]["exe"].as_str(), Some(new_vis.to_string_lossy().as_ref()));
        assert!(sync_strata_profile_vision_exe_in_dirs(&comp, &[(prof_dir.clone(), Some("strata-"))]).is_empty());
        let _ = fs::remove_dir_all(&root);
    }
}

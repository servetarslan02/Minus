//! Uzaktaki cihazın sohbetinde araçların kapısı. Zararsız araçlar dışındaki her çağrı ya reddedilir ya da bilgisayardaki
//! kullanıcıya tek tek sorulur. Karar sohbetin işaretine bakar (bkz. `minus_memory::remote_marks`): telefondan bırakılan bir
//! istek, sonraki turu bilgisayardan başlatmakla izin kazanmaz.

use super::auth_mw::{audit, current_level, Device};
use minus_agent::{AppState, StreamJob};
use minus_auth::{generate_ephemeral_secret, is_deceptive, Level};
use minus_core::now_ms;
use minus_memory::remote_marks;
use serde_json::{json, Value};
use std::{
    cell::RefCell,
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex, MutexGuard, Weak,
    },
    time::{Duration, Instant},
};
use tokio::sync::oneshot;

/// Bilgisayarın başındaki kişiye verilen süre. Yerel model bu sırada başka sohbete bakamadığı için kısa tutulur.
const ANSWER_WITHIN: Duration = if cfg!(test) { Duration::from_millis(1500) } else { Duration::from_secs(120) };
/// Üst üste bu kadar yanıtsız ya da reddedilmiş istekten sonra cihaz bir süre soramaz; bıktırarak onay almayı önler.
const MAX_STRIKES: u32 = 3;
const PAUSE: Duration = Duration::from_secs(15 * 60);
const MAX_RUNNING_TURNS: usize = 2;

/// Telefondan gelen sohbette onaysız çalışan araçlar: bilgisayarda komut çalıştırmaz, dosya okuyup yazmaz, kalıcı iz
/// bırakmaz. Listede olmayan her araç, sonradan eklenenler de, onay ister.
pub fn is_harmless(tool: &str) -> bool {
    matches!(
        tool,
        "web_search" | "web_fetch_content" | "find_tool" | "search_skills" | "read_skill" | "memory_search" | "memory_context" | "memory_status"
            | "memory_graph_query" | "notes_list" | "note_read" | "note_search" | "list_sessions" | "read_session" | "session_search"
            // Yalnızca bu sohbetin kendi görev listesi.
            | "manage_todos"
    )
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Bir sohbet turunu başlatan; `None`: bu bilgisayar.
pub struct Turn {
    device: Option<Device>,
    /// Bu turda bir istek geri çevrildi; kalanlar için yeniden sorulmaz.
    refused: AtomicBool,
}

impl Turn {
    pub fn new(device: Option<Device>) -> Self {
        Self { device, refused: AtomicBool::new(false) }
    }
}

struct Ask {
    id: String,
    sid: String,
    device: Option<Device>,
    tool: String,
    args: Value,
    created_ms: i64,
    expires_ms: i64,
    answer: oneshot::Sender<bool>,
}

static ASKS: Mutex<Vec<Ask>> = Mutex::new(Vec::new());
static STRIKES: Mutex<Option<HashMap<String, (u32, Instant)>>> = Mutex::new(None);
/// Onaylanmış, henüz çalışmamış çağrılar: sohbet, araç ve değişkenler birebir aynıysa bir kez geçer.
static PERMITS: Mutex<Vec<(String, Permit)>> = Mutex::new(Vec::new());
static TURNS: Mutex<Vec<(String, Weak<StreamJob>)>> = Mutex::new(Vec::new());
/// "Hepsini kes" her basılışta artar.
static CUTS: AtomicU64 = AtomicU64::new(0);

/// Sorulan istek yanıtlanmadan bırakılırsa (tur durdu, süre doldu) ekrandan da kalkar.
struct AskGuard(String);

impl Drop for AskGuard {
    fn drop(&mut self) {
        lock(&ASKS).retain(|a| a.id != self.0);
    }
}

/// Çalışmaya başlayan onaylı iş; cihazı iptal edilince ya da her şey kesilince iş de durur.
#[derive(Clone)]
pub struct Permit {
    device: Option<String>,
    cuts: u64,
}

impl Permit {
    pub fn ended(&self) -> bool {
        CUTS.load(Ordering::SeqCst) != self.cuts || self.device.as_ref().is_some_and(|hash| current_level(hash).is_none())
    }
}

thread_local! {
    static WORKING_FOR: RefCell<Option<Permit>> = const { RefCell::new(None) };
}

/// Aracın çalıştığı iş parçacığında izni tutar; araç arka plan işi başlatırsa iş bu izne bağlanır.
pub struct Working(Option<Permit>);

pub fn working_for(permit: Option<Permit>) -> Working {
    Working(WORKING_FOR.replace(permit))
}

impl Drop for Working {
    fn drop(&mut self) {
        WORKING_FOR.set(self.0.take());
    }
}

/// Başlayan arka plan işini, onaylayan izin bitince (kapatma, iptal, süre, kesme) durdurur.
pub fn bind_job(job_id: &str) {
    let Some(permit) = WORKING_FOR.with_borrow(Clone::clone) else { return };
    let id = job_id.to_string();
    std::thread::spawn(move || {
        while crate::server::bg_jobs::is_running(&id) {
            if permit.ended() {
                crate::server::bg_jobs::stop_bg_job_by_id(&id);
                return;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    });
}

/// Adı `_` ile başlayan alanları çalıştırıcı onaydan sonra ekler; modelden gelirse `allow` çağrıyı reddeder.
fn is_internal(name: &str) -> bool {
    name.starts_with('_')
}

fn permit_key(sid: &str, tool: &str, args: &Value) -> String {
    let mut args = args.clone();
    if let Some(fields) = args.as_object_mut() {
        fields.retain(|name, _| !is_internal(name));
    }
    format!("{sid}\n{tool}\n{args}")
}

/// Aracın çalıştığı yerdeki son denetim. İşaretsiz sohbette ve zararsız araçta `Ok(None)`.
pub fn take_permit(state: &AppState, sid: Option<&str>, tool: &str, args: &Value) -> Result<Option<Permit>, String> {
    let Some(sid) = sid.filter(|_| !is_harmless(tool)) else { return Ok(None) };
    let key = permit_key(sid, tool, args);
    let mut permits = lock(&PERMITS);
    if let Some(at) = permits.iter().position(|(k, _)| *k == key) {
        let permit = permits.swap_remove(at).1;
        return if permit.ended() { Err("Telefon bağlantısı kesildiği için çalıştırılmadı.".into()) } else { Ok(Some(permit)) };
    }
    drop(permits);
    if remote_marks::is_marked(&state.paths.session_db, sid) {
        return Err(format!("Güvenlik: '{tool}' telefondan yazılan sohbette bilgisayarda onaylanmadan çalışmaz."));
    }
    Ok(None)
}

/// Çağrıdan önce sorulur; `marked`, sohbetin işareti. `Err`, modele araç sonucu olarak dönen nedendir.
#[allow(clippy::too_many_arguments)]
pub async fn allow(state: &Arc<AppState>, turn: &Turn, marked: bool, job: &StreamJob, sid: &str, call_id: &str, tool: &str, args: &Value, show: impl Fn(Value)) -> Result<(), String> {
    if is_harmless(tool) || (!marked && turn.device.is_none()) {
        return Ok(());
    }
    let who = turn.device.as_ref();
    let refuse = |why: &str| {
        audit(state, "reddedildi", who, &format!("{tool}: {why}"));
        Err(format!("'{tool}' çalıştırılmadı: {why} Başka araçla ya da başka yoldan deneme; kullanıcıya durumu söyle."))
    };
    if let Some(device) = who {
        match current_level(&device.hash) {
            Some(Level::Approve) => {}
            Some(_) => return refuse("bu telefonun izni yalnızca sohbete yetiyor. Komut, dosya ve program işleri bilgisayardan istenmeli."),
            None => return refuse("telefonun erişimi kesildi."),
        }
        if lock(&STRIKES).get_or_insert_default().get(&device.hash).is_some_and(|(n, at)| *n >= MAX_STRIKES && at.elapsed() < PAUSE) {
            return refuse("üst üste onaylanmayan istekler yüzünden bu telefon 15 dakika onay isteyemez.");
        }
    }
    if args.as_object().is_some_and(|fields| fields.keys().any(|name| is_internal(name))) {
        return refuse("adı '_' ile başlayan değişken kabul edilmez.");
    }
    if turn.refused.load(Ordering::SeqCst) {
        return refuse("bu mesajda önceki istek onaylanmadı.");
    }
    let Ok(secret) = generate_ephemeral_secret() else { return refuse("güvenli kimlik üretilemedi.") };
    let (answer, answered) = oneshot::channel();
    let (id, now) = (secret[..32].to_string(), now_ms());
    let expires_ms = now + ANSWER_WITHIN.as_millis() as i64;
    let guard = AskGuard(id.clone());
    lock(&ASKS).push(Ask { id: id.clone(), sid: sid.into(), device: who.cloned(), tool: tool.into(), args: args.clone(), created_ms: now, expires_ms, answer });
    let event = |step: &str| json!({ "type": "remote_approval", "state": step, "id": id, "tool_call_id": call_id, "tool": tool, "expires_ms": expires_ms });
    show(event("waiting"));
    let verdict = tokio::select! {
        biased;
        () = cancelled(job) => None,
        said = answered => said.ok(),
        () = tokio::time::sleep(ANSWER_WITHIN) => None,
    };
    drop(guard);
    let stopped = lock(&job.inner).cancelled;
    if verdict != Some(true) || stopped {
        turn.refused.store(true, Ordering::SeqCst);
        if let Some(device) = who.filter(|_| !stopped) {
            let mut strikes = lock(&STRIKES);
            let entry = strikes.get_or_insert_default().entry(device.hash.clone()).or_insert((0, Instant::now()));
            *entry = (if entry.0 >= MAX_STRIKES { 1 } else { entry.0 + 1 }, Instant::now());
        }
        show(event(if verdict == Some(false) { "denied" } else { "expired" }));
        return refuse(if verdict == Some(false) { "bilgisayardaki kullanıcı reddetti." } else { "bilgisayarda süresinde onaylanmadı." });
    }
    // Soru beklerken telefon iptal edilmiş ya da düzeyi inmiş olabilir.
    if who.is_some_and(|d| current_level(&d.hash) != Some(Level::Approve)) {
        show(event("denied"));
        return refuse("telefonun erişimi kesildi.");
    }
    if let Some(device) = who {
        lock(&STRIKES).get_or_insert_default().remove(&device.hash);
    }
    audit(state, "onaylandı", who, &format!("{tool} {args}"));
    let mut permits = lock(&PERMITS);
    // Çalışmadan kalan izin (tur tam o an durdu) sonradan kullanılmasın; sohbetin yeni izni eskisinin yerine geçer.
    permits.retain(|(key, _)| !key.starts_with(&format!("{sid}\n")));
    permits.push((permit_key(sid, tool, args), Permit { device: who.map(|d| d.hash.clone()), cuts: CUTS.load(Ordering::SeqCst) }));
    drop(permits);
    show(event("approved"));
    Ok(())
}

/// Aracı kendi yolunda çalışanlar (MCP, RAG, alt ajan) izni kullanınca ya da tur bitince kalanı siler.
pub fn forget_permits(sid: &str) {
    lock(&PERMITS).retain(|(key, _)| !key.starts_with(&format!("{sid}\n")));
}

async fn cancelled(job: &StreamJob) {
    loop {
        let notified = job.notify.notified();
        tokio::pin!(notified);
        notified.as_mut().enable();
        if lock(&job.inner).cancelled {
            return;
        }
        notified.await;
    }
}

/// Kullanıcının bilgisayardaki yanıtı. Her soru bir kez yanıtlanır.
pub fn answer(id: &str, allow: bool) -> bool {
    let mut asks = lock(&ASKS);
    let Some(at) = asks.iter().position(|a| a.id == id) else { return false };
    asks.remove(at).answer.send(allow).is_ok()
}

/// Ekranda gösterilecek sorular. Değişkenler kısaltılmaz: görülmeyen bir parça onaylanmış olmasın.
pub fn waiting() -> Vec<Value> {
    let asks = lock(&ASKS);
    asks.iter()
        .map(|a| {
            let hidden = a.args.to_string().chars().any(is_deceptive);
            json!({
                "id": a.id, "session_id": a.sid, "device": a.device.as_ref().map(Device::describe), "tool": a.tool, "args": a.args,
                "has_hidden_chars": hidden, "created_ms": a.created_ms, "expires_ms": a.expires_ms,
            })
        })
        .collect()
}

/// Telefonun başlattığı turu izler; aynı anda en çok iki tur yürür.
pub fn track(device: &Device, job: &Arc<StreamJob>) -> bool {
    let mut turns = lock(&TURNS);
    turns.retain(|(_, job)| job.upgrade().is_some_and(|j| !lock(&j.inner).done));
    let running = |j: &Weak<StreamJob>| j.upgrade().is_some_and(|j| !lock(&j.inner).cancelled);
    if turns.iter().filter(|(hash, job)| *hash == device.hash && running(job)).count() >= MAX_RUNNING_TURNS {
        return false;
    }
    turns.push((device.hash.clone(), Arc::downgrade(job)));
    true
}

/// Erişimi kalmayan cihazların süren turlarını durdurur.
pub fn stop_dead_turns() {
    let turns: Vec<_> = lock(&TURNS).iter().filter(|(hash, _)| current_level(hash).is_none()).filter_map(|(_, job)| job.upgrade()).collect();
    for job in turns {
        lock(&job.inner).cancelled = true;
        job.notify.notify_waiters();
    }
}

/// Acil kesme: bekleyen sorular düşer, onaylı işler durur, telefonların yazdığı sohbetlerde süren her tur biter.
pub fn cut_everything(state: &AppState) {
    CUTS.fetch_add(1, Ordering::SeqCst);
    lock(&ASKS).clear();
    lock(&PERMITS).clear();
    for (_, job) in lock(&TURNS).iter() {
        if let Some(job) = job.upgrade() {
            lock(&job.inner).cancelled = true;
            job.notify.notify_waiters();
        }
    }
    let marked = remote_marks::Hidden::load(&state.paths.session_db);
    let streams: Vec<_> = lock(&state.active_streams).iter().filter(|(sid, _)| marked.contains(sid)).map(|(_, job)| job.clone()).collect();
    for job in streams {
        lock(&job.inner).cancelled = true;
        job.notify.notify_waiters();
    }
}

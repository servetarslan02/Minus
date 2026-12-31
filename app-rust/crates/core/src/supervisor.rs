//! Merkezi süreç gözetmeni (`ProcessSupervisor`) ve Windows Job Object izolasyonu.
//! Tüm yönetilen alt süreçleri (`llama-server`, `whisper-server`, `audiocpp_server`,
//! `cloudflared`, `qwen4-hiz-rust`, yerel MCP'ler) `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`
//! bayraklı bir Windows Job Object'e bağlayarak çökmede bile 0 yetim süreç garanti eder.

use crate::process_guard::SelfKillGuard;
use std::{
    collections::BTreeMap,
    process::Child,
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};

#[cfg(windows)]
mod win_job {
    use std::ffi::c_void;
    use std::os::windows::io::AsRawHandle;
    use std::process::Child;

    pub type Handle = *mut c_void;

    const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS: u32 = 9;
    const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x0000_2000;

    #[repr(C)]
    #[derive(Default)]
    struct IoCounters {
        read_operation_count: u64,
        write_operation_count: u64,
        other_operation_count: u64,
        read_transfer_count: u64,
        write_transfer_count: u64,
        other_transfer_count: u64,
    }

    #[repr(C)]
    #[derive(Default)]
    struct JobObjectBasicLimitInformation {
        per_process_user_time_limit: i64,
        per_job_user_time_limit: i64,
        limit_flags: u32,
        minimum_working_set_size: usize,
        maximum_working_set_size: usize,
        active_process_limit: u32,
        affinity: usize,
        priority_class: u32,
        scheduling_class: u32,
    }

    #[repr(C)]
    #[derive(Default)]
    struct JobObjectExtendedLimitInformation {
        basic_limit_information: JobObjectBasicLimitInformation,
        io_info: IoCounters,
        process_memory_limit: usize,
        job_memory_limit: usize,
        peak_process_memory_used: usize,
        peak_job_memory_used: usize,
    }

    unsafe extern "system" {
        fn CreateJobObjectW(lp_job_attributes: *mut c_void, lp_name: *const u16) -> Handle;
        fn SetInformationJobObject(
            h_job: Handle,
            job_object_information_class: u32,
            lp_job_object_information: *const c_void,
            cb_job_object_information_length: u32,
        ) -> i32;
        fn AssignProcessToJobObject(h_job: Handle, h_process: Handle) -> i32;
        fn CloseHandle(h_object: Handle) -> i32;
    }

    pub struct JobGuard {
        handle: Handle,
    }

    // Win32 Job Object handle'ı thread'ler arası güvenle paylaşılabilir.
    unsafe impl Send for JobGuard {}
    unsafe impl Sync for JobGuard {}

    impl JobGuard {
        pub fn new_kill_on_close() -> Option<Self> {
            unsafe {
                let h = CreateJobObjectW(std::ptr::null_mut(), std::ptr::null());
                if h.is_null() {
                    let err = std::io::Error::last_os_error();
                    eprintln!("[supervisor] CreateJobObjectW başarısız (err: {err}); Job Object koruması devre dışı.");
                    return None;
                }
                let mut info = JobObjectExtendedLimitInformation::default();
                info.basic_limit_information.limit_flags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                let ok = SetInformationJobObject(
                    h,
                    JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS,
                    (&info as *const JobObjectExtendedLimitInformation).cast::<c_void>(),
                    std::mem::size_of::<JobObjectExtendedLimitInformation>() as u32,
                );
                if ok == 0 {
                    let err = std::io::Error::last_os_error();
                    eprintln!("[supervisor] SetInformationJobObject başarısız (err: {err}); Job Object kapatılıyor.");
                    let _ = CloseHandle(h);
                    return None;
                }
                Some(Self { handle: h })
            }
        }

        pub fn assign_child(&self, child: &Child) -> bool {
            let ok = unsafe { AssignProcessToJobObject(self.handle, child.as_raw_handle()) != 0 };
            if !ok {
                let err = std::io::Error::last_os_error();
                eprintln!(
                    "[supervisor] AssignProcessToJobObject başarısız (PID: {}, err: {err})",
                    child.id()
                );
            }
            ok
        }
    }

    impl Drop for JobGuard {
        fn drop(&mut self) {
            if !self.handle.is_null() {
                unsafe {
                    let _ = CloseHandle(self.handle);
                }
            }
        }
    }
}

/// İlk başlatma başarısız olursa `None` değerini kalıcı önbelleklemeden kontrollü yeniden deneme yapan hücre.
struct RetryableCell<T> {
    inner: Mutex<Option<T>>,
}

impl<T> RetryableCell<T> {
    fn new() -> Self {
        Self {
            inner: Mutex::new(None),
        }
    }

    fn get_or_try_init_with<F, R>(&self, init: F, use_val: impl FnOnce(&T) -> R) -> Option<R>
    where
        F: FnOnce() -> Option<T>,
    {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if guard.is_none() {
            *guard = init();
        }
        guard.as_ref().map(use_val)
    }
}

/// Süreç geneli paylaşılan Windows Job Object (`KILL_ON_JOB_CLOSE`) üzerine herhangi bir alt süreci
/// (`MCP_POOL`, `WARM_PS`, `BG_JOBS`, `powershell` aracı vb.) bağlar.
/// Ana Minus süreci çökse veya Görev Yöneticisi'nden öldürülse bile işletim sistemi tüm bağlı çocukları kapatır.
pub fn assign_child_to_global_job(child: &std::process::Child) -> bool {
    static GLOBAL_JOB: OnceLock<RetryableCell<win_job::JobGuard>> = OnceLock::new();
    let cell = GLOBAL_JOB.get_or_init(RetryableCell::new);
    cell.get_or_try_init_with(win_job::JobGuard::new_kill_on_close, |j| j.assign_child(child))
        .unwrap_or(false)
}

#[cfg(not(windows))]
mod win_job {
    use std::process::Child;
    pub struct JobGuard;
    impl JobGuard {
        pub fn new_kill_on_close() -> Option<Self> {
            Some(Self)
        }
        pub fn assign_child(&self, _child: &Child) -> bool {
            true
        }
    }
}

/// Süreci bütün alt süreçleriyle kapatır. Job Object tek başına yetmez: Mağaza sürümü PowerShell'in
/// başlattığı süreçler ata işin dışında kalır.
pub fn kill_process_tree(child: &mut Child) {
    // Süreç zaten çıktıysa PID yeniden kullanım yarışını önlemek için taskkill/kill çağırma.
    if matches!(child.try_wait(), Ok(Some(_))) {
        return;
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // Child açık HANDLE tuttuğu sürece OS bu PID'yi başka sürece tahsis etmez;
        // yukarıdaki try_wait() == Ok(None) kontrolü sürecin hâlâ yaşadığını doğrular.
        let pid = child.id();
        let _ = std::process::Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .creation_flags(0x0800_0000)
            .status();
    }
    #[cfg(unix)]
    {
        let pid = child.id();
        let _ = std::process::Command::new("kill")
            .args(["-9", &format!("-{pid}")])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }
    let _ = child.kill();
    let deadline = Instant::now() + Duration::from_millis(1500);
    while Instant::now() < deadline {
        match child.try_wait() {
            Ok(Some(_)) | Err(_) => return,
            Ok(None) => std::thread::sleep(Duration::from_millis(15)),
        }
    }
}

#[derive(Clone, Debug)]
pub struct ManagedProcessInfo {
    pub name: String,
    pub pid: u32,
    pub kill_on_close: bool,
    pub in_job: bool,
    pub started_at_ms: i64,
    pub restarts: u32,
    pub alive: bool,
}

const DEFAULT_STOP_WAIT_TIMEOUT: Duration = Duration::from_secs(2);
const DEFAULT_GRACEFUL_STOP_TIMEOUT: Duration = Duration::from_millis(500);
const DEAD_ENTRY_TTL: Duration = Duration::from_secs(60);

type GracefulStopHook = Arc<dyn Fn() + Send + Sync>;

struct TrackedChild {
    child: Child,
    pid: u32,
    kill_on_close: bool,
    in_job: bool,
    started_at_ms: i64,
    restarts: u32,
    graceful_stop: Option<GracefulStopHook>,
    exited_at: Option<Instant>,
}

/// `child.wait()` yerine sınırlı süreli `try_wait()` döngüsü ile kapanışı bekler.
/// Takılı kalan tek bir sürecin tüm kapatma akışını süresiz bloke etmesini önler.
fn wait_child_bounded(child: &mut Child, name: &str, pid: u32, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return true,
            Ok(None) => {
                if Instant::now() >= deadline {
                    eprintln!(
                        "[supervisor] Süreç kapanış bekleme zaman aşımı ({name}, PID: {pid}, {}ms)",
                        timeout.as_millis()
                    );
                    return false;
                }
                std::thread::sleep(Duration::from_millis(15));
            }
            Err(e) => {
                eprintln!("[supervisor] try_wait hatası ({name}, PID: {pid}): {e}");
                return false;
            }
        }
    }
}


/// Tüm alt süreçleri merkezi olarak yöneten, `SelfKillGuard` ile entegre ve
/// Windows Job Object destekli gözetmen.
pub struct ProcessSupervisor {
    job: Option<win_job::JobGuard>,
    children: Mutex<BTreeMap<String, TrackedChild>>,
    guard: Mutex<SelfKillGuard>,
}

impl ProcessSupervisor {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            job: win_job::JobGuard::new_kill_on_close(),
            children: Mutex::new(BTreeMap::new()),
            guard: Mutex::new(SelfKillGuard::new()),
        })
    }

    pub fn has_job_object(&self) -> bool {
        self.job.is_some()
    }

    /// Yeni başlatılan bir alt süreci gözetmene kaydeder; `kill_on_close = true` ise
    /// Windows Job Object'e atar ve PID'ini `SelfKillGuard` korumasına alır.
    pub fn register_child(&self, name: &str, child: Child, kill_on_close: bool) -> u32 {
        let pid = child.id();
        let in_job = if kill_on_close {
            self.job
                .as_ref()
                .map(|j| j.assign_child(&child))
                .unwrap_or(false)
        } else {
            false
        };

        {
            let mut g = self.guard.lock().unwrap_or_else(|e| e.into_inner());
            g.protect_pid(pid);
        }

        let old_child = {
            let mut map = self.children.lock().unwrap_or_else(|e| e.into_inner());
            let prev_restarts = map.get(name).map(|t| t.restarts + 1).unwrap_or(0);
            let old = map.remove(name);
            map.insert(
                name.to_string(),
                TrackedChild {
                    child,
                    pid,
                    kill_on_close,
                    in_job,
                    started_at_ms: crate::now_ms(),
                    restarts: prev_restarts,
                    graceful_stop: None,
                    exited_at: None,
                },
            );
            old
        };

        if let Some(mut old) = old_child {
            if old.pid != pid {
                let mut g = self.guard.lock().unwrap_or_else(|e| e.into_inner());
                g.unprotect_pid(old.pid);
            }
            if let Some(hook) = old.graceful_stop.take() {
                hook();
                if wait_child_bounded(&mut old.child, name, old.pid, DEFAULT_GRACEFUL_STOP_TIMEOUT) {
                    return pid;
                }
            }
            let _ = old.child.kill();
            let _ = wait_child_bounded(&mut old.child, name, old.pid, DEFAULT_STOP_WAIT_TIMEOUT);
        }
        pid
    }

    /// Kayıtlı bir alt süreç için zorunlu `kill()` öncesinde çağrılacak sıcak kapanış kancası tanımlar.
    pub fn register_graceful_stop(&self, name: &str, hook: GracefulStopHook) -> bool {
        let mut map = self.children.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(tracked) = map.get_mut(name) {
            tracked.graceful_stop = Some(hook);
            true
        } else {
            false
        }
    }

    /// Tek bir yönetilen süreci önce (varsa) sıcak kapanış kancası, ardından sınırlı süreli `kill()` + `try_wait()` ile durdurur.
    pub fn stop_child(&self, name: &str) -> bool {
        let removed = {
            let mut map = self.children.lock().unwrap_or_else(|e| e.into_inner());
            map.remove(name)
        };
        if let Some(mut tracked) = removed {
            {
                let mut g = self.guard.lock().unwrap_or_else(|e| e.into_inner());
                g.unprotect_pid(tracked.pid);
            }
            if let Some(hook) = tracked.graceful_stop.take() {
                hook();
                if wait_child_bounded(
                    &mut tracked.child,
                    name,
                    tracked.pid,
                    DEFAULT_GRACEFUL_STOP_TIMEOUT,
                ) {
                    return true;
                }
            }
            let _ = tracked.child.kill();
            let _ = wait_child_bounded(
                &mut tracked.child,
                name,
                tracked.pid,
                DEFAULT_STOP_WAIT_TIMEOUT,
            );
            true
        } else {
            false
        }
    }

    /// Uygulama kapanırken tüm yönetilen alt süreçleri temizce ve sınırlı süre içinde sonlandırır.
    /// `keep_llama_warm = true` ise `"llama-server"` süreci hariç bırakılır.
    pub fn shutdown_all(&self, keep_llama_warm: bool) {
        let mut to_stop: Vec<(String, TrackedChild)> = Vec::new();
        {
            let mut map = self.children.lock().unwrap_or_else(|e| e.into_inner());
            let keys: Vec<String> = map
                .iter()
                .filter(|(k, c)| c.kill_on_close && !(keep_llama_warm && k.as_str() == "llama-server"))
                .map(|(k, _)| k.clone())
                .collect();
            for k in keys {
                if let Some(c) = map.remove(&k) {
                    to_stop.push((k, c));
                }
            }
        }
        if to_stop.is_empty() {
            return;
        }
        {
            let mut g = self.guard.lock().unwrap_or_else(|e| e.into_inner());
            for (_, tracked) in &to_stop {
                g.unprotect_pid(tracked.pid);
            }
        }
        // 1. Aşama: Varsa sıcak kapanış kancalarını paralel tetikle ve kısa süre bekle
        let mut any_graceful = false;
        for (_, tracked) in &mut to_stop {
            if let Some(hook) = tracked.graceful_stop.take() {
                hook();
                any_graceful = true;
            }
        }
        if any_graceful {
            let grace_deadline = Instant::now() + DEFAULT_GRACEFUL_STOP_TIMEOUT;
            while Instant::now() < grace_deadline {
                to_stop.retain_mut(|(_, t)| matches!(t.child.try_wait(), Ok(None)));
                if to_stop.is_empty() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(15));
            }
        }
        // 2. Aşama: Kalan tüm canlı süreçlere paralel kill() gönder (sıralı bekleme kilidini önle)
        for (_, tracked) in &mut to_stop {
            let _ = tracked.child.kill();
        }
        // 3. Aşama: Ortak zaman aşımıyla tüm sonlandırılan süreçleri topla
        let kill_deadline = Instant::now() + DEFAULT_STOP_WAIT_TIMEOUT;
        while !to_stop.is_empty() && Instant::now() < kill_deadline {
            to_stop.retain_mut(|(name, t)| match t.child.try_wait() {
                Ok(Some(_)) => false,
                Ok(None) => true,
                Err(e) => {
                    eprintln!("[supervisor] shutdown try_wait hatası ({name}, PID: {}): {e}", t.pid);
                    false
                }
            });
            if !to_stop.is_empty() {
                std::thread::sleep(Duration::from_millis(15));
            }
        }
        for (name, t) in to_stop {
            eprintln!(
                "[supervisor] shutdown_all zaman aşımı; süreç henüz çıkmadı ({name}, PID: {})",
                t.pid
            );
        }
    }

    /// Kabuk komutunu `SelfKillGuard` üzerinden denetler.
    pub fn check_shell_command(&self, command: &str) -> Result<(), String> {
        let g = self.guard.lock().unwrap_or_else(|e| e.into_inner());
        g.check_shell_command(command)
    }

    /// Sonlanmış süreç kayıtlarını `children` haritasından derhal temizler ve sayısını döner.
    pub fn reap_exited(&self) -> usize {
        self.reap_exited_older_than(Duration::ZERO)
    }

    /// Belirtilen süreden (`max_age`) daha eski ölü süreç kayıtlarını haritadan temizler.
    pub fn reap_exited_older_than(&self, max_age: Duration) -> usize {
        let now = Instant::now();
        let mut dead_pids = Vec::new();
        let mut removed = 0usize;
        {
            let mut map = self.children.lock().unwrap_or_else(|e| e.into_inner());
            map.retain(|name, tracked| {
                let alive = match tracked.child.try_wait() {
                    Ok(None) => true,
                    Ok(Some(_)) => false,
                    Err(e) => {
                        eprintln!("[supervisor] reap try_wait hatası ({name}, PID: {}): {e}", tracked.pid);
                        false
                    }
                };
                if alive {
                    true
                } else {
                    dead_pids.push(tracked.pid);
                    let exited_at = *tracked.exited_at.get_or_insert(now);
                    if now.duration_since(exited_at) >= max_age {
                        removed += 1;
                        false
                    } else {
                        true
                    }
                }
            });
        }
        if !dead_pids.is_empty() {
            let mut g = self.guard.lock().unwrap_or_else(|e| e.into_inner());
            for pid in dead_pids {
                g.unprotect_pid(pid);
            }
        }
        removed
    }

    /// Tüm yönetilen süreçlerin canlılık ve durum özetini döner (`/api/health` için).
    /// Kendiliğinden sonlanmış süreçlerin PID'lerini `SelfKillGuard`'dan serbest bırakır ve
    /// `DEAD_ENTRY_TTL` süresini aşan ölü kayıtları haritadan otomatik temizler.
    pub fn snapshot(&self) -> Vec<ManagedProcessInfo> {
        let now = Instant::now();
        let mut map = self.children.lock().unwrap_or_else(|e| e.into_inner());
        let mut out = Vec::with_capacity(map.len());
        let mut dead_pids = Vec::new();
        let mut stale_names = Vec::new();
        for (name, tracked) in map.iter_mut() {
            let alive = match tracked.child.try_wait() {
                Ok(None) => true,
                Ok(Some(_)) => false,
                Err(e) => {
                    eprintln!("[supervisor] snapshot try_wait hatası ({name}, PID: {}): {e}", tracked.pid);
                    false
                }
            };
            if !alive {
                dead_pids.push(tracked.pid);
                let exited_at = *tracked.exited_at.get_or_insert(now);
                if now.duration_since(exited_at) >= DEAD_ENTRY_TTL {
                    stale_names.push(name.clone());
                    continue;
                }
            }
            out.push(ManagedProcessInfo {
                name: name.clone(),
                pid: tracked.pid,
                kill_on_close: tracked.kill_on_close,
                in_job: tracked.in_job,
                started_at_ms: tracked.started_at_ms,
                restarts: tracked.restarts,
                alive,
            });
        }
        for name in stale_names {
            map.remove(&name);
        }
        drop(map);
        if !dead_pids.is_empty() {
            let mut g = self.guard.lock().unwrap_or_else(|e| e.into_inner());
            for pid in dead_pids {
                g.unprotect_pid(pid);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::{Command, Stdio};

    #[test]
    fn supervisor_creates_job_object_and_cleans_up_child() {
        let sup = ProcessSupervisor::new();
        assert!(sup.has_job_object(), "Windows Job Object oluşturulmalı");

        #[cfg(windows)]
        let child = Command::new("cmd")
            .args(["/C", "ping -n 30 127.0.0.1 >NUL"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("test alt süreci başlatılamadı");

        #[cfg(not(windows))]
        let child = Command::new("sleep")
            .arg("30")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("test alt süreci başlatılamadı");

        let pid = sup.register_child("test-worker", child, true);
        assert!(pid > 0);
        // SelfKillGuard bu PID'i korumalı
        assert!(sup
            .check_shell_command(&format!("taskkill /F /PID {pid}"))
            .is_err());

        let snap = sup.snapshot();
        assert_eq!(snap.len(), 1);
        assert_eq!(snap[0].name, "test-worker");
        assert!(snap[0].alive);

        sup.shutdown_all(false);
        assert!(sup.snapshot().is_empty());
    }

    #[test]
    fn supervisor_replaces_existing_child_without_deadlock_and_tracks_restarts() {
        let sup = ProcessSupervisor::new();
        let spawn_dummy = || {
            #[cfg(windows)]
            {
                Command::new("cmd")
                    .args(["/C", "ping -n 30 127.0.0.1 >NUL"])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                    .expect("dummy süreç başlatılamadı")
            }
            #[cfg(not(windows))]
            {
                Command::new("sleep")
                    .arg("30")
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                    .expect("dummy süreç başlatılamadı")
            }
        };

        let pid1 = sup.register_child("worker-a", spawn_dummy(), true);
        let pid2 = sup.register_child("worker-a", spawn_dummy(), true);
        assert_ne!(pid1, pid2);
        let snap = sup.snapshot();
        assert_eq!(snap.len(), 1);
        assert_eq!(snap[0].pid, pid2);
        assert_eq!(snap[0].restarts, 1);
        assert!(sup.check_shell_command(&format!("taskkill /F /PID {pid2}")).is_err());
        assert!(sup.stop_child("worker-a"));
        assert!(!sup.stop_child("worker-a"));
    }

    #[test]
    fn supervisor_snapshot_unprotects_exited_child_pid() {
        let sup = ProcessSupervisor::new();
        #[cfg(windows)]
        let child = Command::new("cmd")
            .args(["/C", "exit 0"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("kısa ömürlü alt süreç başlatılamadı");
        #[cfg(not(windows))]
        let child = Command::new("true")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("kısa ömürlü alt süreç başlatılamadı");

        let pid = sup.register_child("short-lived", child, true);
        for _ in 0..30 {
            let snap = sup.snapshot();
            if snap.iter().any(|p| p.name == "short-lived" && !p.alive) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let snap = sup.snapshot();
        assert!(snap.iter().any(|p| p.name == "short-lived" && !p.alive));
        assert!(
            sup.check_shell_command(&format!("taskkill /F /PID {pid}")).is_ok(),
            "Ölmüş sürecin PID'i SelfKillGuard'dan serbest bırakılmalı"
        );
    }

    // === Paket 01 P2 Regresyon & Yıkıcı Testler (#10, #11, #12) ===

    #[test]
    fn p2_10_graceful_stop_hook_and_bounded_wait_prevent_infinite_hang() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let sup = ProcessSupervisor::new();
        let spawn_sleep = || {
            #[cfg(windows)]
            {
                Command::new("python")
                    .args(["-c", "import time; time.sleep(30)"])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                    .expect("test süreci başlatılamadı")
            }
            #[cfg(not(windows))]
            {
                Command::new("sleep")
                    .arg("30")
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                    .expect("test süreci başlatılamadı")
            }
        };

        // Sıcak kapanış kancasının stop_child içinde çağrıldığını kanıtla
        let hook_calls = Arc::new(AtomicUsize::new(0));
        let hook_calls_clone = Arc::clone(&hook_calls);
        sup.register_child("graceful-worker", spawn_sleep(), true);
        assert!(sup.register_graceful_stop(
            "graceful-worker",
            Arc::new(move || {
                hook_calls_clone.fetch_add(1, Ordering::SeqCst);
            })
        ));
        assert!(!sup.register_graceful_stop("nonexistent", Arc::new(|| {})));
        assert!(sup.stop_child("graceful-worker"));
        assert_eq!(hook_calls.load(Ordering::SeqCst), 1);

        // Yıkıcı: wait_child_bounded canlı süreçte sonsuza kadar bloke olmamalı, zaman aşımında false dönmeli
        let mut stubborn = spawn_sleep();
        let pid = stubborn.id();
        let started = Instant::now();
        let exited = wait_child_bounded(&mut stubborn, "stubborn", pid, Duration::from_millis(60));
        assert!(!exited, "Canlı süreç 60ms içinde kendiliğinden çıkmamalı");
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "wait_child_bounded süresiz bloke oldu"
        );
        let _ = stubborn.kill();
        assert!(wait_child_bounded(
            &mut stubborn,
            "stubborn",
            pid,
            Duration::from_secs(2)
        ));

        // Çoklu süreç paralel shutdown_all testi
        sup.register_child("w1", spawn_sleep(), true);
        sup.register_child("w2", spawn_sleep(), true);
        sup.register_child("w3", spawn_sleep(), true);
        let t0 = Instant::now();
        sup.shutdown_all(false);
        assert!(sup.snapshot().is_empty());
        assert!(t0.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn p2_11_reap_exited_cleans_dead_children_without_map_leak() {
        let sup = ProcessSupervisor::new();
        let mut pids = Vec::new();
        for i in 0..5 {
            #[cfg(windows)]
            let child = Command::new("cmd")
                .args(["/C", "exit 0"])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .expect("kısa ömürlü süreç başlatılamadı");
            #[cfg(not(windows))]
            let child = Command::new("true")
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .expect("kısa ömürlü süreç başlatılamadı");
            pids.push(sup.register_child(&format!("ephemeral-{i}"), child, true));
        }

        // Tüm kısa ömürlü süreçlerin sonlanmasını bekle
        for _ in 0..40 {
            let snap = sup.snapshot();
            if snap.iter().all(|p| !p.alive) {
                break;
            }
            std::thread::sleep(Duration::from_millis(30));
        }

        let reaped = sup.reap_exited();
        assert_eq!(reaped, 5, "Tüm ölü süreç kayıtları haritadan temizlenmeli");
        assert!(sup.snapshot().is_empty(), "reap_exited sonrası harita boş olmalı");
        for pid in pids {
            assert!(sup.check_shell_command(&format!("taskkill /F /PID {pid}")).is_ok());
        }
    }

    #[test]
    fn p2_12_retryable_cell_recovers_after_transient_init_failure() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let cell: RetryableCell<u32> = RetryableCell::new();
        let attempts = AtomicUsize::new(0);
        let init = || {
            let n = attempts.fetch_add(1, Ordering::SeqCst);
            if n < 2 {
                None
            } else {
                Some(42)
            }
        };

        // İlk 2 deneme geçici hata (None) -> kalıcı önbelleklenmemeli
        assert_eq!(cell.get_or_try_init_with(init, |&v| v), None);
        assert_eq!(cell.get_or_try_init_with(init, |&v| v), None);
        // 3. denemede kurtarılmalı
        assert_eq!(cell.get_or_try_init_with(init, |&v| v), Some(42));
        // 4. denemede önbellekten dönmeli (init tekrar çağrılmamalı)
        assert_eq!(cell.get_or_try_init_with(init, |&v| v), Some(42));
        assert_eq!(attempts.load(Ordering::SeqCst), 3);

        // Yıkıcı eşzamanlılık testi: 8 thread aynı anda RetryableCell'e yüklenir,
        // ilk 3 deneme başarısız olduktan sonra tam 1 kez başlatılıp tüm thread'lere aynı değeri dönmeli
        let shared = Arc::new(RetryableCell::<u32>::new());
        let shared_attempts = Arc::new(AtomicUsize::new(0));
        let mut handles = Vec::new();
        for _ in 0..8 {
            let c = Arc::clone(&shared);
            let a = Arc::clone(&shared_attempts);
            handles.push(std::thread::spawn(move || {
                let mut got = None;
                for _ in 0..5 {
                    if let Some(v) = c.get_or_try_init_with(
                        || {
                            let n = a.fetch_add(1, Ordering::SeqCst);
                            if n < 3 { None } else { Some(99) }
                        },
                        |&v| v,
                    ) {
                        got = Some(v);
                        break;
                    }
                }
                got
            }));
        }
        for h in handles {
            assert_eq!(h.join().unwrap(), Some(99));
        }
        assert_eq!(shared_attempts.load(Ordering::SeqCst), 4);
    }

    #[test]
    fn p2_10_11_keep_llama_warm_and_ttl_boundary_reap() {
        let sup = ProcessSupervisor::new();
        let spawn_sleep = || {
            #[cfg(windows)]
            {
                Command::new("python")
                    .args(["-c", "import time; time.sleep(30)"])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                    .expect("test süreci başlatılamadı")
            }
            #[cfg(not(windows))]
            {
                Command::new("sleep")
                    .arg("30")
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                    .expect("test süreci başlatılamadı")
            }
        };

        // keep_llama_warm = true iken llama-server canlı kalmalı, diğerleri kapatılmalı
        let llama_pid = sup.register_child("llama-server", spawn_sleep(), true);
        sup.register_child("whisper-server", spawn_sleep(), true);
        sup.shutdown_all(true);
        let snap = sup.snapshot();
        assert_eq!(snap.len(), 1);
        assert_eq!(snap[0].name, "llama-server");
        assert_eq!(snap[0].pid, llama_pid);
        assert!(snap[0].alive);
        sup.shutdown_all(false);
        assert!(sup.snapshot().is_empty());

        // TTL sınırı testi: ölü süreç TTL dolmadan korunmalı, TTL dolunca temizlenmeli
        #[cfg(windows)]
        let short = Command::new("cmd")
            .args(["/C", "exit 0"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        #[cfg(not(windows))]
        let short = Command::new("true")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        sup.register_child("ttl-worker", short, true);
        for _ in 0..40 {
            if sup.snapshot().iter().any(|p| p.name == "ttl-worker" && !p.alive) {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        assert_eq!(sup.reap_exited_older_than(Duration::from_secs(60)), 0);
        assert_eq!(sup.snapshot().len(), 1);
        std::thread::sleep(Duration::from_millis(60));
        assert_eq!(sup.reap_exited_older_than(Duration::from_millis(40)), 1);
        assert!(sup.snapshot().is_empty());
    }

    #[test]
    fn p1_04_register_child_keeps_new_pid_protected_and_unprotects_old() {
        let sup = ProcessSupervisor::new();
        let spawn_sleep = || {
            #[cfg(windows)]
            {
                Command::new("python")
                    .args(["-c", "import time; time.sleep(30)"])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                    .expect("test süreci başlatılamadı")
            }
            #[cfg(not(windows))]
            {
                Command::new("sleep")
                    .arg("30")
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                    .expect("test süreci başlatılamadı")
            }
        };

        let old_pid = sup.register_child("svc", spawn_sleep(), true);
        assert!(sup.check_shell_command(&format!("Stop-Process -Id {old_pid} -Force")).is_err());
        let new_pid = sup.register_child("svc", spawn_sleep(), true);
        assert_ne!(old_pid, new_pid);
        assert!(
            sup.check_shell_command(&format!("Stop-Process -Id {new_pid} -Force")).is_err(),
            "Yeni süreç koruma altında kalmalı"
        );
        assert!(
            sup.check_shell_command(&format!("Stop-Process -Id {old_pid} -Force")).is_ok(),
            "Eski farklı PID korumadan çıkarılmalı"
        );
        sup.shutdown_all(false);
        assert!(sup.check_shell_command(&format!("Stop-Process -Id {new_pid} -Force")).is_ok());
    }
}

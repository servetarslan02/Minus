//! Merkezi süreç gözetmeni (`ProcessSupervisor`) ve Windows Job Object izolasyonu.
//! Tüm yönetilen alt süreçleri (`llama-server`, `whisper-server`, `audiocpp_server`,
//! `cloudflared`, `qwen4-hiz-rust`, yerel MCP'ler) `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`
//! bayraklı bir Windows Job Object'e bağlayarak çökmede bile 0 yetim süreç garanti eder.

use crate::process_guard::SelfKillGuard;
use std::{
    collections::BTreeMap,
    process::Child,
    sync::{Arc, Mutex},
    time::{SystemTime, UNIX_EPOCH},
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
                    eprintln!("[supervisor] CreateJobObjectW başarısız; Job Object koruması devre dışı.");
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
                    eprintln!("[supervisor] SetInformationJobObject başarısız; Job Object kapatılıyor.");
                    let _ = CloseHandle(h);
                    return None;
                }
                Some(Self { handle: h })
            }
        }

        pub fn assign_child(&self, child: &Child) -> bool {
            let ok = unsafe { AssignProcessToJobObject(self.handle, child.as_raw_handle()) != 0 };
            if !ok {
                eprintln!(
                    "[supervisor] AssignProcessToJobObject başarısız (PID: {})",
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

/// Süreç geneli paylaşılan Windows Job Object (`KILL_ON_JOB_CLOSE`) üzerine herhangi bir alt süreci
/// (`MCP_POOL`, `WARM_PS`, `BG_JOBS`, `powershell` aracı vb.) bağlar.
/// Ana Minus süreci çökse veya Görev Yöneticisi'nden öldürülse bile işletim sistemi tüm bağlı çocukları kapatır.
pub fn assign_child_to_global_job(child: &std::process::Child) -> bool {
    static GLOBAL_JOB: std::sync::OnceLock<Option<win_job::JobGuard>> = std::sync::OnceLock::new();
    let job = GLOBAL_JOB.get_or_init(win_job::JobGuard::new_kill_on_close);
    job.as_ref().map(|j| j.assign_child(child)).unwrap_or(false)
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

struct TrackedChild {
    child: Child,
    pid: u32,
    kill_on_close: bool,
    in_job: bool,
    started_at_ms: i64,
    restarts: u32,
}

fn epoch_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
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
                    started_at_ms: epoch_ms(),
                    restarts: prev_restarts,
                },
            );
            old
        };

        if let Some(mut old) = old_child {
            {
                let mut g = self.guard.lock().unwrap_or_else(|e| e.into_inner());
                g.unprotect_pid(old.pid);
            }
            let _ = old.child.kill();
            let _ = old.child.wait();
        }
        pid
    }

    /// Tek bir yönetilen süreci temizce durdurur.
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
            let _ = tracked.child.kill();
            let _ = tracked.child.wait();
            true
        } else {
            false
        }
    }

    /// Uygulama kapanırken tüm yönetilen alt süreçleri temizce sonlandırır.
    /// `keep_llama_warm = true` ise `"llama-server"` süreci hariç bırakılır.
    pub fn shutdown_all(&self, keep_llama_warm: bool) {
        let mut to_stop: Vec<TrackedChild> = Vec::new();
        {
            let mut map = self.children.lock().unwrap_or_else(|e| e.into_inner());
            let keys: Vec<String> = map
                .keys()
                .filter(|k| !(keep_llama_warm && k.as_str() == "llama-server"))
                .cloned()
                .collect();
            for k in keys {
                if let Some(c) = map.remove(&k) {
                    to_stop.push(c);
                }
            }
        }
        for mut tracked in to_stop {
            {
                let mut g = self.guard.lock().unwrap_or_else(|e| e.into_inner());
                g.unprotect_pid(tracked.pid);
            }
            let _ = tracked.child.kill();
            let _ = tracked.child.wait();
        }
    }

    /// Kabuk komutunu `SelfKillGuard` üzerinden denetler.
    pub fn check_shell_command(&self, command: &str) -> Result<(), String> {
        let g = self.guard.lock().unwrap_or_else(|e| e.into_inner());
        g.check_shell_command(command)
    }

    /// Tüm yönetilen süreçlerin canlılık ve durum özetini döner (`/api/health` için).
    /// Kendiliğinden sonlanmış süreçlerin PID'lerini `SelfKillGuard`'dan serbest bırakır.
    pub fn snapshot(&self) -> Vec<ManagedProcessInfo> {
        let mut map = self.children.lock().unwrap_or_else(|e| e.into_inner());
        let mut out = Vec::with_capacity(map.len());
        let mut dead_pids = Vec::new();
        for (name, tracked) in map.iter_mut() {
            let alive = matches!(tracked.child.try_wait(), Ok(None));
            if !alive {
                dead_pids.push(tracked.pid);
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
}

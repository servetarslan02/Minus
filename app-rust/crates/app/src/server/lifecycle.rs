use super::*;

pub(super) fn supervisor_slot() -> &'static Mutex<Option<Arc<ProcessSupervisor>>> {
    static SUP: std::sync::OnceLock<Mutex<Option<Arc<ProcessSupervisor>>>> =
        std::sync::OnceLock::new();
    SUP.get_or_init(|| Mutex::new(None))
}

pub(super) fn pid_lock_slot() -> &'static Mutex<Option<PidLock>> {
    static LOCK: std::sync::OnceLock<Mutex<Option<PidLock>>> = std::sync::OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(None))
}

pub fn shutdown_all_processes() {
    static SHUTDOWN_DONE: std::sync::atomic::AtomicBool =
        std::sync::atomic::AtomicBool::new(false);
    if SHUTDOWN_DONE.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    let keep_warm = env::var("JARVIS_KEEP_LLAMA_WARM").unwrap_or_default() == "1";
    if let Ok(guard) = supervisor_slot().lock() {
        if let Some(sup) = guard.as_ref() {
            sup.shutdown_all(keep_warm);
        }
    }
    stop_hiz_process();
    if let Ok(mut pl) = pid_lock_slot().lock() {
        *pl = None;
    }
}

pub(super) fn hiz_child_slot() -> &'static Mutex<Option<std::process::Child>> {
    static HIZ_CHILD: std::sync::OnceLock<Mutex<Option<std::process::Child>>> =
        std::sync::OnceLock::new();
    HIZ_CHILD.get_or_init(|| Mutex::new(None))
}

pub fn stop_hiz_process() {
    let mut had_child = false;
    if let Ok(mut guard) = hiz_child_slot().lock() {
        if let Some(mut child) = guard.take() {
            had_child = true;
            let _ = child.kill();
            let _ = child.wait();
        }
    }
    if had_child || env::var("JARVIS_AUTO_HIZ").unwrap_or_default() == "1" {
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            let _ = Command::new("taskkill")
                .args(["/F", "/IM", "qwen4-hiz-rust.exe"])
                .creation_flags(CREATE_NO_WINDOW)
                .output();
        }
    }
}

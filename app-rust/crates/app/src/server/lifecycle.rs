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
    if let Ok(mut guard) = hiz_child_slot().lock() {
        if let Some(mut child) = guard.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        let _ = Command::new("taskkill")
            .args(["/F", "/IM", "qwen4-hiz-rust.exe"])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
    }
}

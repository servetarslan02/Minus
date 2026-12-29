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
    {
        let guard = supervisor_slot().lock().unwrap_or_else(|e| e.into_inner());
        if let Some(sup) = guard.as_ref() {
            sup.shutdown_all(keep_warm);
        }
    }
    stop_hiz_process();
    crate::server::bg_jobs::kill_all_bg_jobs();
    crate::server::ops_api::shutdown_warm_ps();
    crate::server::agent_mcp_bridge::shutdown_sculta_client();
    minus_tools::mcp_client::reset_all_pooled_clients();
    {
        let mut pl = pid_lock_slot().lock().unwrap_or_else(|e| e.into_inner());
        *pl = None;
    }
}

pub(super) fn hiz_child_slot() -> &'static Mutex<Option<std::process::Child>> {
    static HIZ_CHILD: std::sync::OnceLock<Mutex<Option<std::process::Child>>> =
        std::sync::OnceLock::new();
    HIZ_CHILD.get_or_init(|| Mutex::new(None))
}

pub fn stop_hiz_process() {
    // Önce ProcessSupervisor altında kayıtlıysa tam PID üzerinden temizce kapat
    {
        let guard = supervisor_slot().lock().unwrap_or_else(|e| e.into_inner());
        if let Some(sup) = guard.as_ref() {
            let _ = sup.stop_child("qwen4-hiz-rust");
        }
    }
    // Yedek slot (supervisor henüz hazır değilse başlatılmış olabilecek örnek)
    let mut guard = hiz_child_slot().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(mut child) = guard.take() {
        let _ = child.kill();
        let _ = child.wait();
    }
}

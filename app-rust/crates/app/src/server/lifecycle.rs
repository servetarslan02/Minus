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

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

static SHUTDOWN_DONE: AtomicBool = AtomicBool::new(false);
static SHUTDOWN_NOTIFY: OnceLock<tokio::sync::Notify> = OnceLock::new();

fn shutdown_notify() -> &'static tokio::sync::Notify {
    SHUTDOWN_NOTIFY.get_or_init(tokio::sync::Notify::new)
}

pub(super) fn is_shutdown_requested() -> bool {
    SHUTDOWN_DONE.load(Ordering::SeqCst)
}

pub(super) async fn wait_for_shutdown() {
    let notify = shutdown_notify();
    loop {
        let notified = notify.notified();
        tokio::pin!(notified);
        notified.as_mut().enable();
        if is_shutdown_requested() {
            return;
        }
        notified.await;
    }
}

pub fn shutdown_all_processes() {
    if SHUTDOWN_DONE.swap(true, Ordering::SeqCst) {
        return;
    }
    shutdown_notify().notify_waiters();
    crate::sys_stats::stop_hw_telemetry();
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
    crate::server::agent_mcp_bridge::shutdown_term_client();
    crate::server::agent_mcp_bridge::shutdown_pw_client();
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

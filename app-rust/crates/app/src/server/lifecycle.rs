//! Kapanış: açık akışlar bitirilir, Minus'un başlattığı süreçler durdurulur, tek kopya kilidi bırakılır.

use super::*;
use minus_core::InstanceLock;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    PoisonError,
};

static STOPPING: AtomicBool = AtomicBool::new(false);
static STOP: Notify = Notify::const_new();
static OWNED: Mutex<Option<(InstanceLock, Arc<ProcessSupervisor>)>> = Mutex::new(None);

/// Kilidi ve süreç yöneticisini kapanışa kadar elde tutar.
pub(super) fn own(lock: InstanceLock, supervisor: Arc<ProcessSupervisor>) {
    *OWNED.lock().unwrap_or_else(PoisonError::into_inner) = Some((lock, supervisor));
}

pub(super) async fn wait_for_shutdown() {
    let notified = STOP.notified();
    tokio::pin!(notified);
    // Önce kaydol, sonra bayrağa bak: arada gelen kapanış kaçmaz.
    notified.as_mut().enable();
    if !STOPPING.load(Ordering::SeqCst) {
        notified.await;
    }
}

pub fn shutdown_all_processes() {
    if STOPPING.swap(true, Ordering::SeqCst) {
        return;
    }
    STOP.notify_waiters();
    crate::sys_stats::stop_hw_telemetry();
    // Kilit en son bırakılır; yeni kopya eskisinin süreçleriyle çakışmaz.
    let owned = OWNED.lock().unwrap_or_else(PoisonError::into_inner).take();
    if let Some((_, supervisor)) = &owned {
        supervisor.shutdown_all();
    }
    bg_jobs::kill_all_bg_jobs();
    ops_api::shutdown_warm_ps();
    agent_mcp_bridge::shutdown_sculta_client();
    agent_mcp_bridge::shutdown_term_client();
    agent_mcp_bridge::shutdown_pw_client();
    mcp_client::reset_all_pooled_clients();
}

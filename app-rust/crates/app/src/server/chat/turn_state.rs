//! Süren turların durumu: sıra numarası, yerel motor kilidi, olay tamponu.

use super::*;

pub(super) const MAX_STREAM_JOB_EVENT_BYTES: usize = 16 * 1024 * 1024;

pub(super) static STREAM_EVENT_BYTES: std::sync::OnceLock<Mutex<HashMap<usize, usize>>> =
    std::sync::OnceLock::new();

pub(super) static SESSION_TURN_EPOCH: std::sync::OnceLock<Mutex<HashMap<String, u64>>> =
    std::sync::OnceLock::new();

pub(super) static LOCAL_BACKEND_TURN_LOCKS:
    std::sync::OnceLock<Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>> =
    std::sync::OnceLock::new();

pub(super) fn stream_event_bytes_map() -> &'static Mutex<HashMap<usize, usize>> {
    STREAM_EVENT_BYTES.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(in super::super) fn local_backend_turn_lock(backend_base: &str) -> Arc<tokio::sync::Mutex<()>> {
    let key = backend_base.trim().trim_end_matches('/').to_string();
    let mut g = LOCAL_BACKEND_TURN_LOCKS
        .get_or_init(|| Mutex::new(HashMap::new()))
        .locked();
    g.entry(key)
        .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
        .clone()
}

pub(super) fn next_session_turn_epoch(sid: &str) -> u64 {
    let mut g = SESSION_TURN_EPOCH
        .get_or_init(|| Mutex::new(HashMap::new()))
        .locked();
    let next = g.get(sid).copied().unwrap_or(0).wrapping_add(1).max(1);
    g.insert(sid.to_string(), next);
    next
}

pub(super) fn is_current_session_turn_epoch(sid: &str, epoch: u64) -> bool {
    SESSION_TURN_EPOCH
        .get_or_init(|| Mutex::new(HashMap::new()))
        .locked()
        .get(sid)
        .copied()
        == Some(epoch)
}

/// `pipe_job_response` indeks tabanlı okuduğu için `events` uzunluğunu değiştirmeden
/// toplam tampon boyutunu `MAX_STREAM_JOB_EVENT_BYTES` altında tutar (eski olayları boşaltır).
pub(in super::super) fn cap_stream_events_memory_with_total(
    events: &mut [Bytes],
    total: &mut usize,
    max_bytes: usize,
) {
    if *total <= max_bytes {
        return;
    }
    let keep_tail = events.len().saturating_sub(16);
    for ev in events.iter_mut().take(keep_tail) {
        if !ev.is_empty() {
            *total = total.saturating_sub(ev.len());
            *ev = Bytes::new();
            if *total <= max_bytes {
                break;
            }
        }
    }
}

#[cfg(test)]
pub(in super::super) fn cap_stream_events_memory(events: &mut [Bytes], max_bytes: usize) {
    let mut total: usize = events.iter().map(|e| e.len()).sum();
    cap_stream_events_memory_with_total(events, &mut total, max_bytes);
}

/// Kullanıcının durdurduğunu ekrana bildirir.
pub(in super::super) fn push_stopped(job: &Arc<StreamJob>) {
    push_sse_event(job, Bytes::from_static(b"data: {\"type\":\"stream_stopped\",\"reason\":\"user_cancelled\"}\n\n"));
}

pub(in super::super) fn push_sse_event(job: &Arc<StreamJob>, b: Bytes) {
    let key = Arc::as_ptr(job) as usize;
    let added = b.len();
    let mut g = job.inner.locked();
    g.events.push(b);
    let mut bmap = stream_event_bytes_map().locked();
    let total = bmap.entry(key).or_insert(0);
    *total = total.saturating_add(added);
    cap_stream_events_memory_with_total(&mut g.events, total, MAX_STREAM_JOB_EVENT_BYTES);
    drop(bmap);
    drop(g);
    job.notify.notify_waiters();
}

pub(in super::super) fn is_local_model_booting(state: &Arc<AppState>) -> bool {
    if is_strata_managed_by_minus(state) {
        return true;
    }
    state
        .supervisor
        .snapshot()
        .iter()
        .any(|m| m.name == "llama-server" && m.alive)
}

/// Sohbet turu durdurulana kadar bekler.
pub(super) async fn wait_job_cancelled(job: &StreamJob) {
    loop {
        let notified = job.notify.notified();
        tokio::pin!(notified);
        notified.as_mut().enable();
        if job.inner.locked().cancelled {
            return;
        }
        notified.await;
    }
}

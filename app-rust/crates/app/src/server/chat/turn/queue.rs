//! Yerel tek-slotlu motorda turları sıraya sokar.

use super::*;

/// Yerel motorlarda paralel sohbetlerin birbirinin KV-cache önekini silmemesi için motor bazlı tur kilidi.
/// Dönüş: tutulan kilit ve sırada beklerken durdurulup durdurulmadığı.
pub(super) async fn acquire(c: &TurnCtx, s: &mut TurnState) -> (Option<tokio::sync::OwnedMutexGuard<()>>, bool) {
let mut local_turn_guard: Option<tokio::sync::OwnedMutexGuard<()>> = None;
let mut cancelled_while_queued = false;
if c.cloud_provider.is_none() {
    c.job_bg.inner.locked().local = true;
    let turn_lock = local_backend_turn_lock(&c.backend_base);
    match turn_lock.clone().try_lock_owned() {
        Ok(guard) => {
            local_turn_guard = Some(guard);
        }
        Err(_) => {
            let lock_fut = turn_lock.lock_owned();
            tokio::pin!(lock_fut);
            loop {
                if c.job_bg.inner.locked().cancelled {
                    let st_p = c.state_bg.clone();
                    let sid_p = c.sid_bg.clone();
                    let persisted = s.last_persisted_ctx;
                    let _ = tokio::task::spawn_blocking(move || {
                        persist_session_context_len(&st_p, &sid_p, persisted, None);
                    })
                    .await;
                    push_stopped(&c.job_bg);
                    s.sent_stopped = true;
                    cancelled_while_queued = true;
                    break;
                }
                tokio::select! {
                    guard = &mut lock_fut => {
                        local_turn_guard = Some(guard);
                        break;
                    }
                    _ = tokio::time::sleep(Duration::from_millis(200)) => {}
                }
            }
        }
    }
}
    (local_turn_guard, cancelled_while_queued)
}

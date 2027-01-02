//! Turu etkin akışlar arasına yazar; bitince ve yarıda kalınca kaydı kaldırır.

use super::*;

/// Yeni turu sohbetin etkin akışı yapar; kesilen önceki tur döner.
pub(super) fn register(state: &Arc<AppState>, sid: &str, content: &str, start: TurnStart) -> Result<(Arc<StreamJob>, Option<Arc<StreamJob>>), Response> {
    let job = Arc::new(StreamJob {
        inner: Mutex::new(StreamJobInner {
            events: Vec::new(),
            done: false,
            cancelled: false,
            local: false,
            start_ts: now_ms(),
            user_text: content.to_string(),
        }),
        notify: Notify::new(),
    });

    let prev_job: Option<Arc<StreamJob>> = {
        let mut map = state.active_streams.locked();
        // TOCTOU koruması: active_streams kilidi altındayken compaction durumunu yeniden doğrula.
        if is_session_compacting(sid) {
            return Err(crate::server::api_error(StatusCode::CONFLICT, "Oturum bağlamı şu an sıkıştırılıyor; birkaç saniye bekleyin."));
        }
        let prev = map.get(sid).cloned();
        if let Some(ref p) = prev {
            let mut pg = p.inner.locked();
            if !pg.done && start == TurnStart::OnlyIfIdle {
                return Err(crate::server::api_error(StatusCode::CONFLICT, "Sohbette süren bir yanıt var."));
            }
            if !pg.done {
                pg.cancelled = true;
                p.notify.notify_waiters();
            }
        }
        map.insert(sid.to_string(), job.clone());
        prev
    };
    Ok((job, prev_job))
}

pub(super) struct ActiveStreamDropGuard {
    pub state: Arc<AppState>,
    pub sid: String,
    pub job: Arc<StreamJob>,
}
impl Drop for ActiveStreamDropGuard {
    fn drop(&mut self) {
        {
            let mut g = self.job.inner.locked();
            g.done = true;
        }
        self.job.notify.notify_waiters();
        let mut map = self.state.active_streams.locked();
        if map.get(&self.sid).is_some_and(|cur| Arc::ptr_eq(cur, &self.job)) {
            map.remove(&self.sid);
        }
    }
}

pub(super) struct StreamBytesCleanup(pub usize);
impl Drop for StreamBytesCleanup {
    fn drop(&mut self) {
        if let Ok(mut bmap) = stream_event_bytes_map().lock() {
            bmap.remove(&self.0);
        }
    }
}
/// Yönlendirme (steer) yarış koruması: önceki tur canlı KV prefix snapshot + DB kaydını bitirene kadar bekler.
pub(super) async fn wait_previous(prev: Arc<StreamJob>) {
        let _ = tokio::time::timeout(Duration::from_secs(4), async {
            loop {
                let notified = prev.notify.notified();
                tokio::pin!(notified);
                notified.as_mut().enable();
                if prev.inner.locked().done {
                    break;
                }
                notified.await;
            }
        })
        .await;
}

/// Biten turu etkin akışlardan çıkarır ve bekleyen arka plan haberleriyle sohbeti uyandırır.
pub(super) fn release(c: &TurnCtx) {
    {
        let mut lm = c.state_bg.live_metrics.locked();
        lm.active = 0;
        lm.phase = "idle".to_string();
    }

    {
        let mut g = c.job_bg.inner.locked();
        g.done = true;
    }
    c.job_bg.notify.notify_waiters();
    {
        let mut map = c.state_bg.active_streams.locked();
        if let Some(cur) = map.get(&c.sid_bg)
            && Arc::ptr_eq(cur, &c.job_bg)
        {
            map.remove(&c.sid_bg);
        }
    }
    // Kullanıcının durdurduğu tur kendiliğinden yeniden başlamaz; bekleyen haberler sonraki mesajla gider.
    if !c.job_bg.inner.locked().cancelled {
        crate::server::bg_jobs::wake_with_pending_recalls(&c.state_bg, &c.sid_bg);
    }
}

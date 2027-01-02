//! Biten işi sohbete haber verir.

use super::*;

pub(super) const MAX_BG_RECALLS_PER_SESSION: usize = 16;

pub(super) const MAX_BG_RECALL_SESSIONS: usize = 64;

pub(super) const RECALL_OUTPUT_CHARS: usize = 4000;

pub(super) static BG_RECALLS: LazyLock<Mutex<HashMap<String, Vec<String>>>> = LazyLock::new(Mutex::default);

pub(super) static BG_RECALL_SEQ: AtomicU64 = AtomicU64::new(0);

pub(in super::super) fn clear_pending_bg_recalls(sid: &str) {
    locked(&BG_RECALLS).remove(sid);
}

pub(in super::super) fn take_pending_bg_recalls(sid: &str) -> Vec<String> {
    locked(&BG_RECALLS).remove(sid).unwrap_or_default()
}

pub(super) fn push_bg_recall_capped(map: &mut HashMap<String, Vec<String>>, sid: &str, msg: String) {
    if !map.contains_key(sid)
        && map.len() >= MAX_BG_RECALL_SESSIONS
        && let Some(evict_key) = map.keys().next().cloned()
    {
        map.remove(&evict_key);
    }
    let entry = map.entry(sid.to_string()).or_default();
    entry.push(msg);
    let excess = entry.len().saturating_sub(MAX_BG_RECALLS_PER_SESSION);
    entry.drain(..excess);
}

/// Haberi sohbetin bekleyenlerine ekler; sohbette yanıt sürüyorsa `true` döner ve haberi o tur alır.
/// Kilit sırası (açık akışlar, sonra bekleyenler) biten turla yarışta haberin sahipsiz kalmasını önler.
pub(super) fn leave_for_active_turn(state: &AppState, sid: &str, messages: Vec<String>) -> bool {
    let streams = locked(&state.active_streams);
    let mut pending = locked(&BG_RECALLS);
    for message in messages {
        push_bg_recall_capped(&mut pending, sid, message);
    }
    streams.get(sid).is_some_and(|turn| !locked(&turn.inner).done)
}

pub(super) fn deliver_recall(state: &Arc<AppState>, runtime: &tokio::runtime::Handle, sid: &str, message: String) {
    let _runtime = runtime.enter();
    let taken_by_turn = leave_for_active_turn(state, sid, vec![message]);
    BG_RECALL_SEQ.fetch_add(1, Ordering::Relaxed);
    if !taken_by_turn {
        wake_with_pending_recalls(state, sid);
    }
}

/// Bekleyen haberler için sohbette yeni bir tur başlatır. Kullanıcının süren turu kesilmez; çalışan model yoksa
/// haberler bir sonraki mesajla birlikte gider.
pub(in super::super) fn wake_with_pending_recalls(state: &Arc<AppState>, sid: &str) {
    if !locked(&BG_RECALLS).contains_key(sid) {
        return;
    }
    let (state, sid) = (state.clone(), sid.to_string());
    tokio::spawn(async move {
        loop {
            let (db, id) = (state.paths.session_db.clone(), sid.clone());
            if !tokio::task::spawn_blocking(move || session_exists_in_db(&db, &id)).await.unwrap_or(false) {
                clear_pending_bg_recalls(&sid);
                return;
            }
            let messages = take_pending_bg_recalls(&sid);
            if messages.is_empty() {
                return;
            }
            let body = json!({ "content": messages.join("\n\n"), "web_enabled": false, "reasoning_effort": "low" });
            let Err(refused) = start_turn(&state, &sid, &body, TurnStart::OnlyIfIdle).await else { return };
            let taken_by_turn = leave_for_active_turn(&state, &sid, messages);
            if taken_by_turn || refused.status() != StatusCode::CONFLICT {
                return;
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    });
}

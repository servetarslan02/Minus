//! Yerel model açılırken akışı canlı tutarak bekler.

use super::*;

/// Model hazır olunca `true`; kullanıcı beklerken durdurduysa `false`.
pub(super) async fn wait_for_model(state_bg: &Arc<AppState>, job_bg: &Arc<StreamJob>, sid_bg: &str, content_bg: &str, image_data_url_bg: &str) -> bool {
    let push = |b: Bytes| push_sse_event(job_bg, b);
// Model yüklenirken durdurulan ya da kapanan uygulama yazılan mesajı götürmesin.
let (db, sid_w, text) = (state_bg.paths.session_db.clone(), sid_bg.to_string(), content_bg.to_string());
let image = save_user_image(state_bg, sid_bg, image_data_url_bg);
let kept = image.clone();
let _ = tokio::task::spawn_blocking(move || persist_turn_user_message(&db, &sid_w, &text, "", kept.as_deref())).await;
let boot_start = std::time::Instant::now();
let mut last_ka = std::time::Instant::now();
push(Bytes::from_static(b": keepalive\n\n"));
while boot_start.elapsed() < Duration::from_secs(120) {
    if job_bg.inner.locked().cancelled {
        push_stopped(job_bg);
        return false;
    }
    let sp = state_bg.paths.strata_port;
    let lp = state_bg.paths.llama_port;
    let (su, lu) = tokio::task::spawn_blocking(move || (port_open(sp), port_open(lp)))
        .await
        .unwrap_or((false, false));
    if su || lu || !is_local_model_booting(state_bg) {
        break;
    }
    if last_ka.elapsed() >= Duration::from_secs(4) {
        push(Bytes::from_static(b": keepalive\n\n"));
        last_ka = std::time::Instant::now();
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
}
let (db, sid_w, text) = (state_bg.paths.session_db.clone(), sid_bg.to_string(), content_bg.to_string());
let _ = tokio::task::spawn_blocking(move || {
    take_back_user_message(&db, &sid_w, &text);
    image.map(fs::remove_file)
})
.await;
    true
}

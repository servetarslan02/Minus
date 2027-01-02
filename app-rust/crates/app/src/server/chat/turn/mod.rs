//! Bir sohbet turunu aşamaları sırasıyla çağırarak yürütür.

use super::*;

mod answer;
mod boot;
mod budget;
mod checkpoint;
mod model_call;
mod open;
mod queue;
mod register;
mod reply;
mod request;
mod save;
mod state;
mod stats;
mod tools;
mod usage;
mod wrap;

use model_call::{keep_text, stream_model};
use register::{ActiveStreamDropGuard, StreamBytesCleanup};
use reply::Reply;
use request::TurnRequest;
use state::{Flow, TurnCtx, TurnState};
use usage::Usage;

pub(in super::super) async fn api_send_message(
    State(state): State<Arc<AppState>>,
    AxumPath(sid): AxumPath<String>,
    Json(body): Json<Value>,
) -> Response {
    start_turn(&state, &sid, &body, TurnStart::ReplaceActive).await.map_or_else(|refused| refused, pipe_job_response)
}

/// Sohbette süren bir tur varken yeni turun ne yapacağı.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in super::super) enum TurnStart {
    /// Kullanıcının mesajı süren turu keser.
    ReplaceActive,
    /// Kendiliğinden başlayan tur (biten arka plan işi, zamanlanmış görev) kimseyi kesmez; 409 alır.
    OnlyIfIdle,
}

/// Sohbette yeni bir tur başlatır; başlatılamazsa nedeni yanıt olarak döner.
pub(in super::super) async fn start_turn(state: &Arc<AppState>, sid: &str, body: &Value, start: TurnStart) -> Result<Arc<StreamJob>, Response> {
    let (state, sid) = (state.clone(), sid.to_string());
    let req = request::parse(&state, &sid, body).await?;
    let (job, prev_job) = register::register(&state, &sid, &req.content, start)?;
    let job_bg = job.clone();
    let turn_epoch = next_session_turn_epoch(&sid);
    tokio::spawn(run_turn(state, job_bg, sid, req, prev_job, turn_epoch));
    Ok(job)
}

async fn run_turn(state_bg: Arc<AppState>, job_bg: Arc<StreamJob>, sid_bg: String, req: TurnRequest, prev_job: Option<Arc<StreamJob>>, turn_epoch: u64) {
    let _stream_guard = ActiveStreamDropGuard { state: state_bg.clone(), sid: sid_bg.clone(), job: job_bg.clone() };
    let _bytes_cleanup = StreamBytesCleanup(Arc::as_ptr(&job_bg) as usize);
    if let Some(prev) = prev_job {
        register::wait_previous(prev).await;
    }
    let _admit_guard = crate::v4::engine::global_admission().acquire_high().await;
    let turn_start = std::time::Instant::now();
    // Yerel model portu henüz açılmadıysa SSE akışı açıkken periyodik keepalive göndererek bekle (iptal edilebilir).
    if req.booting_local_model && !boot::wait_for_model(&state_bg, &job_bg, &sid_bg, &req.content, &req.image_data_url).await {
        return;
    }
    let (c, mut s) = open::open(state_bg, job_bg, sid_bg, req, turn_start, turn_epoch).await;
    let (local_turn_guard, cancelled_while_queued) = queue::acquire(&c, &mut s).await;
    if !cancelled_while_queued {
        rounds(&c, &mut s).await;
    }
    wrap::finish(&c, &mut s).await;
    let (assistant_to_save, saved_text) = save::settle_text(&c, &mut s).await;
    let usage = usage::report(&c, &mut s, local_turn_guard).await;
    checkpoint::save_final(&c, &s).await;
    save::store(&c, &mut s, usage, assistant_to_save, saved_text).await;
    stats::record(&c, &mut s).await;
    register::release(&c);
}

/// Model araç istedikçe sürer.
async fn rounds(c: &TurnCtx, s: &mut TurnState) {
for round in 0usize..c.max_agent_rounds {
    s.completed_rounds = (round + 1) as u32;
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
    break;
}
    for recall_txt in crate::server::bg_jobs::take_pending_bg_recalls(&c.sid_bg) {
        append_user_message_merged(&mut s.messages, &recall_txt);
    }
    let Some((round_prompt_tok, round_raw_before_call)) = budget::fit_context(c, s).await else { continue };
    checkpoint::save_running(c, s, round, round_prompt_tok).await;
    let can_retry = s.consecutive_overflow_retries < 2;
    let outcome = stream_model(c, s, true, round, round_prompt_tok, can_retry).await;
    let (round_text, calls_to_run, round_live_ctx) = match reply::judge(c, s, outcome, round_prompt_tok, round_raw_before_call).await {
        Reply::Continue => continue,
        Reply::Break => break,
        Reply::Go { text, calls, live_ctx } => (text, calls, live_ctx),
    };
    s.total_tool_calls = s.total_tool_calls.saturating_add(calls_to_run.len() as u32);
    if calls_to_run.is_empty() {
        match answer::deliver(c, s, round, round_text).await {
            Flow::Break => break,
            _ => continue,
        }
    }
    tools::run(c, s, round, round_text, calls_to_run, round_live_ctx).await;
    if s.forced_finish.is_some() {
        break;
    }
}
}

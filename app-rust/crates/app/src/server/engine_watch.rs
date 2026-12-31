//! Boştayken çöken yerel motoru yeniden açar. Yanıt sırasındaki çöküşü sohbet turu kendisi toparlar.

use super::*;
use minus_agent::strata_mgr::restart_lost_engine;
use std::{collections::VecDeque, time::Instant};

const POLL: Duration = Duration::from_millis(500);
/// Her açılışından sonra yine çöken motor ekran kartını boşuna meşgul etmesin.
const MAX_RESTARTS: usize = 3;
const RESTART_WINDOW: Duration = Duration::from_secs(600);
const STRATA: &str = "strata-server";
const LLAMA: &str = "llama-server";

pub(super) async fn run(state: Arc<AppState>) {
    let mut watch = Watch::default();
    loop {
        tokio::select! {
            _ = lifecycle::wait_for_shutdown() => return,
            _ = tokio::time::sleep(POLL) => watch.tick(&state).await,
        }
    }
}

/// Çöken motoru yeniden başlatır; arayüzden gelen başlat/durdur işlemleriyle sıraya girer.
pub(super) fn restart(state: &AppState) -> bool {
    let _lock = models_cfg::lock_engine_lifecycle();
    restart_lost_engine(state)
}

/// Çalışırken çökmüş motor varsa açar. Sıra beklerken başkası açtıysa ona dokunmaz.
pub(super) fn revive(state: &AppState) -> bool {
    let _lock = models_cfg::lock_engine_lifecycle();
    match lost_engine(state) {
        Some(_) => restart_lost_engine(state),
        None => state.supervisor.snapshot().iter().any(|p| p.alive && (p.name == STRATA || p.name == LLAMA)),
    }
}

fn lost_engine(state: &AppState) -> Option<&'static str> {
    [STRATA, LLAMA].into_iter().find(|name| state.supervisor.is_lost(name))
}

fn port_of(state: &AppState, engine: &str) -> u16 {
    if engine == STRATA { state.paths.strata_port } else { state.paths.llama_port }
}

fn mark_ready_engines(state: &AppState) {
    for process in state.supervisor.snapshot() {
        if process.alive && !process.ready && [STRATA, LLAMA].contains(&process.name.as_str()) && port_open(port_of(state, &process.name)) {
            state.supervisor.mark_ready(&process.name);
        }
    }
}

#[derive(Default)]
struct Watch {
    restarts: VecDeque<Instant>,
    gave_up: bool,
}

impl Watch {
    async fn tick(&mut self, state: &Arc<AppState>) {
        let st = state.clone();
        let lost = tokio::task::spawn_blocking(move || {
            mark_ready_engines(&st);
            lost_engine(&st)
        });
        let Some(engine) = lost.await.ok().flatten() else {
            self.gave_up = false;
            return;
        };
        // Süren bir yanıt varsa motoru o yanıt açar; iki taraf birbirinin açtığını kapatmasın.
        let turn = chat::local_backend_turn_lock(&format!("http://127.0.0.1:{}", port_of(state, engine)));
        let Ok(_turn) = turn.try_lock_owned() else { return };
        if self.gave_up {
            return;
        }
        if !self.may_restart(Instant::now()) {
            self.gave_up = true;
            eprintln!("[minus] {engine} {MAX_RESTARTS} kez açıldı, yine çöktü; sonraki mesaja kadar yeniden açılmayacak");
            return;
        }
        eprintln!("[minus] {engine} boştayken çöktü, yeniden açılıyor ({}/{MAX_RESTARTS})", self.restarts.len());
        let st = state.clone();
        if !tokio::task::spawn_blocking(move || revive(&st)).await.unwrap_or(false) {
            eprintln!("[minus] {engine} yeniden açılamadı; logs klasöründeki kaydına bakın");
        } else if engine == STRATA {
            chat::prefix_pin::spawn_warmup(state.clone());
        } else {
            tokio::spawn(background::load_active_llama_model(state.clone()));
        }
    }

    fn may_restart(&mut self, now: Instant) -> bool {
        self.restarts.retain(|at| now.duration_since(*at) < RESTART_WINDOW);
        let allowed = self.restarts.len() < MAX_RESTARTS;
        if allowed {
            self.restarts.push_back(now);
        }
        allowed
    }
}

#[cfg(test)]
#[path = "engine_watch_tests.rs"]
mod tests;

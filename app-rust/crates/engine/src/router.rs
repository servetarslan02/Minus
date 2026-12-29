//! Çoklu motor yönlendirici (`EngineRouter`), görev sınıfları ve öncelikli kabul/preemption.

use minus_core::{port_open, AppPaths};
use serde::{Deserialize, Serialize};
use std::sync::{
    atomic::{AtomicBool, AtomicUsize, Ordering},
    Arc,
};
use tokio::sync::{Notify, Semaphore};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackendKind {
    Strata,
    LlamaCpp,
    OpenAiCompat,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EngineEndpoint {
    pub name: String,
    pub kind: BackendKind,
    pub base_url: String,
    #[serde(skip_serializing)]
    pub api_key: Option<String>,
    pub priority: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskClass {
    Interactive,
    DeepReasoning,
    FastSummary,
    Embedding,
    Vision,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RouteDecision {
    pub endpoint: EngineEndpoint,
    pub model: String,
    pub reasoning_effort: String,
    pub max_tokens: u32,
}

#[derive(Clone)]
pub struct EngineRouter {
    pub endpoints: Vec<EngineEndpoint>,
    pub default_model: String,
    pub fast_model: Option<String>,
    pub embed_model: Option<String>,
}

impl EngineRouter {
    pub fn from_paths(paths: &AppPaths, default_model: String, strata_key: Option<String>) -> Self {
        let mut endpoints = vec![
            EngineEndpoint {
                name: "strata".into(),
                kind: BackendKind::Strata,
                base_url: paths.strata_base(),
                api_key: strata_key,
                priority: 1,
            },
            EngineEndpoint {
                name: "llama.cpp".into(),
                kind: BackendKind::LlamaCpp,
                base_url: paths.llama_base(),
                api_key: None,
                priority: 2,
            },
        ];
        endpoints.sort_by_key(|e| e.priority);
        Self { endpoints, default_model, fast_model: None, embed_model: None }
    }

    pub fn select_active_endpoint(&self, paths: &AppPaths) -> Option<EngineEndpoint> {
        for ep in &self.endpoints {
            let alive = match ep.kind {
                BackendKind::Strata => port_open(paths.strata_port),
                BackendKind::LlamaCpp => port_open(paths.llama_port),
                BackendKind::OpenAiCompat => true,
            };
            if alive {
                return Some(ep.clone());
            }
        }
        None
    }

    pub fn route(&self, paths: &AppPaths, task: TaskClass) -> Option<RouteDecision> {
        let endpoint = self.select_active_endpoint(paths)?;
        let (model, reasoning_effort, max_tokens) = match task {
            TaskClass::Interactive => (self.default_model.clone(), "high".into(), 8192),
            TaskClass::DeepReasoning => (self.default_model.clone(), "xhigh".into(), 16384),
            TaskClass::FastSummary => (
                self.fast_model.clone().unwrap_or_else(|| self.default_model.clone()),
                "off".into(),
                1024,
            ),
            TaskClass::Embedding => (
                self.embed_model.clone().unwrap_or_else(|| self.default_model.clone()),
                "off".into(),
                0,
            ),
            TaskClass::Vision => (self.default_model.clone(), "medium".into(), 4096),
        };
        Some(RouteDecision { endpoint, model, reasoning_effort, max_tokens })
    }
}

pub struct AdmissionController {
    slots: Arc<Semaphore>,
    high_waiting: AtomicUsize,
    preempt_low: AtomicBool,
    high_drained: Notify,
}

struct HighWaitGuard<'a> {
    ctrl: &'a AdmissionController,
}

impl Drop for HighWaitGuard<'_> {
    fn drop(&mut self) {
        if self.ctrl.high_waiting.fetch_sub(1, Ordering::SeqCst) <= 1 {
            self.ctrl.preempt_low.store(false, Ordering::SeqCst);
            self.ctrl.high_drained.notify_waiters();
        }
    }
}

impl AdmissionController {
    pub fn new(max_concurrent: usize) -> Arc<Self> {
        Arc::new(Self {
            slots: Arc::new(Semaphore::new(max_concurrent.max(1))),
            high_waiting: AtomicUsize::new(0),
            preempt_low: AtomicBool::new(false),
            high_drained: Notify::new(),
        })
    }

    pub fn should_preempt_low(&self) -> bool {
        self.preempt_low.load(Ordering::Relaxed)
    }

    pub async fn acquire_high(self: &Arc<Self>) -> AdmissionPermit {
        self.high_waiting.fetch_add(1, Ordering::SeqCst);
        self.preempt_low.store(true, Ordering::SeqCst);
        let _wait_guard = HighWaitGuard { ctrl: self };
        let permit = self.slots.clone().acquire_owned().await.ok();
        AdmissionPermit { _permit: permit }
    }

    pub async fn acquire_low(self: &Arc<Self>) -> AdmissionPermit {
        loop {
            let notified = self.high_drained.notified();
            if self.high_waiting.load(Ordering::SeqCst) > 0 {
                notified.await;
                continue;
            }
            let permit = self.slots.clone().acquire_owned().await.ok();
            if self.high_waiting.load(Ordering::SeqCst) > 0 {
                drop(permit);
                tokio::task::yield_now().await;
                continue;
            }
            return AdmissionPermit { _permit: permit };
        }
    }
}

pub struct AdmissionPermit {
    _permit: Option<tokio::sync::OwnedSemaphorePermit>,
}

#[cfg(test)]
mod tests {
    use super::AdmissionController;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    #[tokio::test]
    async fn acquire_low_yields_to_waiting_high_priority() {
        let ctrl = AdmissionController::new(1);
        let holder = ctrl.acquire_high().await;
        let order: Arc<Mutex<Vec<&'static str>>> = Arc::new(Mutex::new(Vec::new()));

        let c_high = ctrl.clone();
        let o_high = order.clone();
        let high_task = tokio::spawn(async move {
            let _p = c_high.acquire_high().await;
            o_high.lock().unwrap().push("high");
        });

        tokio::time::sleep(Duration::from_millis(20)).await;
        assert!(ctrl.should_preempt_low());

        let c_low = ctrl.clone();
        let o_low = order.clone();
        let low_task = tokio::spawn(async move {
            let _p = c_low.acquire_low().await;
            o_low.lock().unwrap().push("low");
        });

        tokio::time::sleep(Duration::from_millis(20)).await;
        drop(holder);

        high_task.await.unwrap();
        low_task.await.unwrap();
        assert_eq!(*order.lock().unwrap(), vec!["high", "low"]);
    }
}

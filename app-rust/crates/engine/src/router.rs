//! Çoklu motor yönlendirici (`EngineRouter`), görev sınıfları ve öncelikli kabul/preemption.

use minus_core::AppPaths;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Mutex, OnceLock,
    },
    time::{Duration, Instant},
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

fn parse_endpoint_host_port(base_url: &str) -> Option<(String, u16)> {
    let trimmed = base_url.trim();
    let (default_port, rest) = if let Some(r) = trimmed.strip_prefix("https://") {
        (443u16, r)
    } else {
        let r = trimmed.strip_prefix("http://")?;
        (80u16, r)
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    if let Some(after_open) = authority.strip_prefix('[') {
        let close_idx = after_open.find(']')?;
        let host = &after_open[..close_idx];
        let tail = &after_open[close_idx + 1..];
        let port = if tail.is_empty() {
            default_port
        } else {
            tail.strip_prefix(':')?.parse::<u16>().ok()?
        };
        return Some((host.to_string(), port));
    }
    if let Some((h, p)) = authority.split_once(':') {
        if h.is_empty() {
            return None;
        }
        let port = p.parse::<u16>().ok()?;
        Some((h.to_string(), port))
    } else {
        Some((authority.to_string(), default_port))
    }
}

fn health_cache() -> &'static Mutex<HashMap<String, (Instant, bool)>> {
    static CACHE: OnceLock<Mutex<HashMap<String, (Instant, bool)>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

async fn probe_endpoint_health(base_url: &str) -> bool {
    const HEALTH_CACHE_TTL: Duration = Duration::from_secs(2);
    if parse_endpoint_host_port(base_url).is_none() {
        return false;
    }
    let key = base_url.trim_end_matches('/').to_string();
    {
        let cache = health_cache().lock().unwrap_or_else(|e| e.into_inner());
        if let Some((ts, alive)) = cache.get(&key)
            && ts.elapsed() < HEALTH_CACHE_TTL
        {
            return *alive;
        }
    }
    let health_url = format!("{key}/health");
    let client = match reqwest::Client::builder()
        .timeout(Duration::from_millis(300))
        .build()
    {
        Ok(c) => c,
        Err(_) => return false,
    };
    let alive = match client.get(&health_url).send().await {
        Ok(resp) => {
            let code = resp.status().as_u16();
            resp.status().is_success() || code == 401 || code == 403
        }
        Err(_) => false,
    };
    let mut cache = health_cache().lock().unwrap_or_else(|e| e.into_inner());
    cache.insert(key, (Instant::now(), alive));
    alive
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

    pub async fn select_active_endpoint(&self, _paths: &AppPaths) -> Option<EngineEndpoint> {
        for ep in &self.endpoints {
            if probe_endpoint_health(&ep.base_url).await {
                return Some(ep.clone());
            }
        }
        None
    }

    pub async fn route(&self, paths: &AppPaths, task: TaskClass) -> Option<RouteDecision> {
        let endpoint = self.select_active_endpoint(paths).await?;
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
    high_drained: Notify,
}

struct HighWaitGuard<'a> {
    ctrl: &'a AdmissionController,
}

impl Drop for HighWaitGuard<'_> {
    fn drop(&mut self) {
        if self.ctrl.high_waiting.fetch_sub(1, Ordering::AcqRel) <= 1 {
            self.ctrl.high_drained.notify_waiters();
        }
    }
}

impl AdmissionController {
    pub fn new(max_concurrent: usize) -> Arc<Self> {
        Arc::new(Self {
            slots: Arc::new(Semaphore::new(max_concurrent.max(1))),
            high_waiting: AtomicUsize::new(0),
            high_drained: Notify::new(),
        })
    }

    pub fn should_preempt_low(&self) -> bool {
        self.high_waiting.load(Ordering::Acquire) > 0
    }

    pub async fn acquire_high(self: &Arc<Self>) -> Result<AdmissionPermit, &'static str> {
        self.high_waiting.fetch_add(1, Ordering::AcqRel);
        let _wait_guard = HighWaitGuard { ctrl: self };
        let permit = self
            .slots
            .clone()
            .acquire_owned()
            .await
            .map_err(|_| "AdmissionController semaforu kapalı.")?;
        Ok(AdmissionPermit { _permit: permit })
    }

    pub async fn acquire_low(self: &Arc<Self>) -> Result<AdmissionPermit, &'static str> {
        loop {
            let notified = self.high_drained.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if self.high_waiting.load(Ordering::Acquire) > 0 {
                notified.await;
                continue;
            }
            let permit = self
                .slots
                .clone()
                .acquire_owned()
                .await
                .map_err(|_| "AdmissionController semaforu kapalı.")?;
            if self.high_waiting.load(Ordering::Acquire) > 0 {
                drop(permit);
                tokio::task::yield_now().await;
                continue;
            }
            return Ok(AdmissionPermit { _permit: permit });
        }
    }
}

pub struct AdmissionPermit {
    _permit: tokio::sync::OwnedSemaphorePermit,
}

#[cfg(test)]
mod tests {
    use super::{parse_endpoint_host_port, AdmissionController, BackendKind, EngineEndpoint, EngineRouter};
    use minus_core::AppPaths;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    #[tokio::test]
    async fn acquire_low_yields_to_waiting_high_priority() {
        let ctrl = AdmissionController::new(1);
        let holder = ctrl.acquire_high().await.unwrap();
        let order: Arc<Mutex<Vec<&'static str>>> = Arc::new(Mutex::new(Vec::new()));

        let c_high = ctrl.clone();
        let o_high = order.clone();
        let high_task = tokio::spawn(async move {
            let _p = c_high.acquire_high().await.unwrap();
            o_high.lock().unwrap().push("high");
        });

        tokio::time::sleep(Duration::from_millis(20)).await;
        assert!(ctrl.should_preempt_low());

        let c_low = ctrl.clone();
        let o_low = order.clone();
        let low_task = tokio::spawn(async move {
            let _p = c_low.acquire_low().await.unwrap();
            o_low.lock().unwrap().push("low");
        });

        tokio::time::sleep(Duration::from_millis(20)).await;
        drop(holder);

        high_task.await.unwrap();
        low_task.await.unwrap();
        assert_eq!(*order.lock().unwrap(), vec!["high", "low"]);
    }

    #[tokio::test]
    async fn closed_semaphore_returns_err_and_openai_compat_is_probed() {
        let ctrl = AdmissionController::new(1);
        ctrl.slots.close();
        assert!(ctrl.acquire_high().await.is_err());
        assert!(ctrl.acquire_low().await.is_err());

        assert_eq!(
            parse_endpoint_host_port("http://127.0.0.1:47831/v1"),
            Some(("127.0.0.1".into(), 47831))
        );
        assert_eq!(
            parse_endpoint_host_port("https://[::1]:8443"),
            Some(("::1".into(), 8443))
        );
        assert_eq!(parse_endpoint_host_port("ftp://invalid"), None);

        // Unreachable OpenAiCompat endpoint must NOT be blindly treated as alive
        let router = EngineRouter {
            endpoints: vec![EngineEndpoint {
                name: "dead-compat".into(),
                kind: BackendKind::OpenAiCompat,
                base_url: "http://127.0.0.1:1".into(),
                api_key: None,
                priority: 1,
            }],
            default_model: "m".into(),
            fast_model: None,
            embed_model: None,
        };
        let paths = AppPaths::from_env();
        assert!(router.select_active_endpoint(&paths).await.is_none());
    }
}

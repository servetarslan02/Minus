//! Canlı API trafik müfettişi (`ApiMonitor`) ve Replay deposu.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ApiTraceEntry {
    pub id: String,
    pub ts_ms: i64,
    pub protocol: String,
    pub endpoint: String,
    pub client: String,
    pub model: String,
    pub status: u16,
    pub prompt_tokens: u64,
    pub cached_tokens: u64,
    pub completion_tokens: u64,
    pub cache_hit_pct: f64,
    pub ttft_ms: f64,
    pub duration_ms: u64,
    pub healed_tools: u32,
    pub error: Option<String>,
    pub replay_payload: Option<Value>,
}

pub struct ApiMonitor {
    entries: Mutex<VecDeque<ApiTraceEntry>>,
    max_entries: usize,
}

impl ApiMonitor {
    pub fn new(max_entries: usize) -> Arc<Self> {
        Arc::new(Self {
            entries: Mutex::new(VecDeque::with_capacity(max_entries)),
            max_entries: max_entries.max(16),
        })
    }

    pub fn record(&self, entry: ApiTraceEntry) {
        let mut q = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        if q.len() >= self.max_entries {
            q.pop_front();
        }
        q.push_back(entry);
    }

    pub fn list(&self, limit: usize) -> Vec<ApiTraceEntry> {
        let q = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        q.iter().rev().take(limit).cloned().collect()
    }

    pub fn get_replay(&self, id: &str) -> Option<Value> {
        let q = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        q.iter()
            .rev()
            .find(|e| e.id == id)
            .and_then(|e| e.replay_payload.clone())
    }
}

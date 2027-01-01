//! Sohbet turlarında çalışan araçların listesi ve tek aracın iptali.

use minus_core::now_ms;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

/// Arka plan araç iş kuyruğu (`tool_tasks`) — sohbeti kilitlemeden canlı çıktı ve iptal.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ToolTaskState {
    pub id: String,
    pub tool_name: String,
    pub status: String,
    pub output: String,
    pub cancelled: bool,
    pub started_at_ms: i64,
    pub finished_at_ms: Option<i64>,
}

pub struct ToolTaskQueue {
    tasks: Mutex<HashMap<String, ToolTaskState>>,
}

const TOOL_TASK_MAX_ENTRIES: usize = 100;
const TOOL_TASK_MAX_OUTPUT_BYTES: usize = 16_384;

impl ToolTaskQueue {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            tasks: Mutex::new(HashMap::new()),
        })
    }

    pub fn start_task(&self, id: &str, tool_name: &str) -> Result<(), String> {
        let mut map = self.tasks.lock().unwrap_or_else(|e| e.into_inner());
        if !map.contains_key(id) {
            while map.len() >= TOOL_TASK_MAX_ENTRIES {
                let evict = map
                    .iter()
                    .filter(|(_, t)| t.status != "running")
                    .min_by_key(|(_, t)| t.finished_at_ms.unwrap_or(t.started_at_ms))
                    .map(|(k, _)| k.clone());
                if let Some(k) = evict {
                    map.remove(&k);
                } else {
                    return Err(format!(
                        "Eşzamanlı çalışan araç görev sınırı ({TOOL_TASK_MAX_ENTRIES}) dolu."
                    ));
                }
            }
        }
        map.insert(
            id.to_string(),
            ToolTaskState {
                id: id.to_string(),
                tool_name: tool_name.to_string(),
                status: "running".into(),
                output: String::new(),
                cancelled: false,
                started_at_ms: now_ms(),
                finished_at_ms: None,
            },
        );
        Ok(())
    }

    pub fn append_output(&self, id: &str, chunk: &str) {
        const TRUNC_MARKER: &str = "\n...[truncated]";
        let mut map = self.tasks.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(t) = map.get_mut(id) {
            if t.output.ends_with(TRUNC_MARKER) {
                return;
            }
            if t.output.len() + chunk.len() <= TOOL_TASK_MAX_OUTPUT_BYTES {
                t.output.push_str(chunk);
            } else {
                let budget = TOOL_TASK_MAX_OUTPUT_BYTES.saturating_sub(TRUNC_MARKER.len());
                let remain = budget.saturating_sub(t.output.len());
                let mut take = remain.min(chunk.len());
                while take > 0 && !chunk.is_char_boundary(take) {
                    take -= 1;
                }
                t.output.push_str(&chunk[..take]);
                if t.output.len() > budget {
                    let mut cut = budget;
                    while cut > 0 && !t.output.is_char_boundary(cut) {
                        cut -= 1;
                    }
                    t.output.truncate(cut);
                }
                t.output.push_str(TRUNC_MARKER);
            }
        }
    }

    pub fn finish(&self, id: &str, ok: bool) {
        let mut map = self.tasks.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(t) = map.get_mut(id) {
            t.status = if t.cancelled {
                "cancelled".into()
            } else if ok {
                "completed".into()
            } else {
                "failed".into()
            };
            t.finished_at_ms = Some(now_ms());
        }
    }

    pub fn cancel(&self, id: &str) -> bool {
        let mut map = self.tasks.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(t) = map.get_mut(id)
            && t.status == "running"
        {
            t.cancelled = true;
            t.status = "cancelled".into();
            t.finished_at_ms = Some(now_ms());
            return true;
        }
        false
    }

    pub fn is_cancelled(&self, id: &str) -> bool {
        let map = self.tasks.lock().unwrap_or_else(|e| e.into_inner());
        map.get(id).map(|t| t.cancelled).unwrap_or(false)
    }

    pub fn list(&self) -> Value {
        let map = self.tasks.lock().unwrap_or_else(|e| e.into_inner());
        let mut list: Vec<&ToolTaskState> = map.values().collect();
        list.sort_by(|a, b| {
            b.started_at_ms
                .cmp(&a.started_at_ms)
                .then_with(|| a.id.cmp(&b.id))
        });
        json!(list)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tool_task_queue_lifecycle_and_cancel() {
        let q = ToolTaskQueue::new();
        q.start_task("t1", "powershell").unwrap();
        q.append_output("t1", "satir 1\n");
        assert!(q.cancel("t1"));
        assert!(!q.cancel("t1"), "İptal edilmiş görev tekrar iptal edilememeli");
        q.finish("t1", false);
        let arr = q.list();
        assert_eq!(arr[0]["status"], json!("cancelled"));
        assert!(arr[0]["finished_at_ms"].as_i64().is_some());

        q.start_task("t2", "powershell").unwrap();
        q.finish("t2", true);
        assert!(!q.cancel("t2"), "Tamamlanmış görev iptal edilememeli");
    }

    #[test]
    fn tool_task_queue_caps_entries_and_output() {
        let q = ToolTaskQueue::new();
        for i in 0..125 {
            let id = format!("t_{i}");
            q.start_task(&id, "powershell").unwrap();
            q.append_output(&id, &"x".repeat(20_000));
            q.finish(&id, true);
        }
        let arr = q.list();
        let list = arr.as_array().unwrap();
        assert_eq!(list.len(), TOOL_TASK_MAX_ENTRIES);
        assert!(list.iter().all(|v| v["output"].as_str().unwrap().len() <= TOOL_TASK_MAX_OUTPUT_BYTES));
    }

    #[test]
    fn tool_task_queue_rejects_new_task_when_all_slots_running() {
        let q = ToolTaskQueue::new();
        for i in 0..TOOL_TASK_MAX_ENTRIES {
            q.start_task(&format!("run_{i}"), "powershell").unwrap();
        }
        assert!(
            q.start_task("overflow", "powershell").is_err(),
            "100 çalışan görev doluyken yeni görev reddedilmeli"
        );
    }

    #[test]
    fn p09_tool_task_queue_truncation_marker_and_deterministic_list_order() {
        let q = ToolTaskQueue::new();
        q.start_task("b_task", "shell").unwrap();
        q.start_task("a_task", "shell").unwrap();
        q.append_output("a_task", &"A".repeat(TOOL_TASK_MAX_OUTPUT_BYTES + 1024));
        q.append_output("a_task", "ekstra");

        let list1 = q.list();
        let list2 = q.list();
        assert_eq!(list1, list2, "list() deterministik sıralı olmalı");
        let arr = list1.as_array().unwrap();
        let a_item = arr.iter().find(|v| v["id"] == json!("a_task")).unwrap();
        let out = a_item["output"].as_str().unwrap();
        assert!(out.len() <= TOOL_TASK_MAX_OUTPUT_BYTES);
        assert!(out.ends_with("\n...[truncated]"), "kesme işareti eksik: tail={}", &out[out.len().saturating_sub(32)..]);
    }
}

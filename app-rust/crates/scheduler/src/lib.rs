//! Zamanlanmış görev deposu (`scheduled_tasks.db`) ve arka plan araç iş kuyruğu (`tool_tasks`).

pub mod runner;
pub use runner::{cron_matches_utc, tick_due_tasks};

use minus_core::now_ms;
use minus_memory::{open_sqlite_ro, with_db_write};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ScheduledTask {
    pub id: i64,
    pub name: String,
    pub schedule: String,
    pub action_kind: String,
    pub payload_json: String,
    pub enabled: bool,
    pub last_run_ms: i64,
    pub last_status: String,
}

#[derive(Clone, Debug)]
pub struct ScheduledTaskStore {
    db_path: PathBuf,
}

impl ScheduledTaskStore {
    pub fn new(data_dir: &Path) -> Self {
        let db_path = data_dir.join("veri").join("scheduled_tasks.db");
        let _ = Self::ensure_schema(&db_path);
        Self { db_path }
    }

    fn ensure_schema(path: &Path) -> Result<(), String> {
        with_db_write(path, |conn| {
            conn.execute_batch(
                "CREATE TABLE IF NOT EXISTS scheduled_tasks (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    name TEXT NOT NULL,
                    schedule TEXT NOT NULL,
                    action_kind TEXT NOT NULL,
                    payload_json TEXT NOT NULL DEFAULT '{}',
                    enabled INTEGER NOT NULL DEFAULT 1,
                    last_run_ms INTEGER NOT NULL DEFAULT 0,
                    last_status TEXT NOT NULL DEFAULT 'idle'
                );
                CREATE TABLE IF NOT EXISTS task_runs (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    task_id INTEGER NOT NULL,
                    started_at_ms INTEGER NOT NULL,
                    finished_at_ms INTEGER NOT NULL,
                    ok INTEGER NOT NULL,
                    output TEXT NOT NULL
                );",
            )
        })
    }

    pub fn create(
        &self,
        name: &str,
        schedule: &str,
        action_kind: &str,
        payload: &Value,
    ) -> Result<i64, String> {
        let _ = Self::ensure_schema(&self.db_path);
        let payload_str = serde_json::to_string(payload).unwrap_or_else(|_| "{}".into());
        with_db_write(&self.db_path, |conn| {
            conn.execute(
                "INSERT INTO scheduled_tasks (name, schedule, action_kind, payload_json, enabled)
                 VALUES (?1, ?2, ?3, ?4, 1)",
                params![name, schedule, action_kind, payload_str],
            )?;
            Ok(conn.last_insert_rowid())
        })
    }

    pub fn list(&self) -> Vec<ScheduledTask> {
        if !self.db_path.exists() {
            return Vec::new();
        }
        let Ok(conn) = open_sqlite_ro(&self.db_path) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        if let Ok(mut stmt) = conn.prepare(
            "SELECT id, name, schedule, action_kind, payload_json, enabled, last_run_ms, last_status
             FROM scheduled_tasks ORDER BY id DESC",
        ) {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok(ScheduledTask {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    schedule: r.get(2)?,
                    action_kind: r.get(3)?,
                    payload_json: r.get(4)?,
                    enabled: r.get::<_, i64>(5)? != 0,
                    last_run_ms: r.get(6)?,
                    last_status: r.get(7)?,
                })
            }) {
                for row in rows.flatten() {
                    out.push(row);
                }
            }
        }
        out
    }

    pub fn set_enabled(&self, id: i64, enabled: bool) -> Result<(), String> {
        with_db_write(&self.db_path, |conn| {
            conn.execute(
                "UPDATE scheduled_tasks SET enabled = ?1 WHERE id = ?2",
                params![if enabled { 1 } else { 0 }, id],
            )?;
            Ok(())
        })
    }

    pub fn delete(&self, id: i64) -> Result<(), String> {
        with_db_write(&self.db_path, |conn| {
            conn.execute("DELETE FROM task_runs WHERE task_id = ?1", params![id])?;
            conn.execute("DELETE FROM scheduled_tasks WHERE id = ?1", params![id])?;
            Ok(())
        })
    }

    pub fn record_run(&self, task_id: i64, ok: bool, output: &str) -> Result<(), String> {
        let ts = now_ms();
        let status = if ok { "ok" } else { "error" };
        with_db_write(&self.db_path, |conn| {
            conn.execute(
                "INSERT INTO task_runs (task_id, started_at_ms, finished_at_ms, ok, output)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![task_id, ts, ts, if ok { 1 } else { 0 }, output],
            )?;
            conn.execute(
                "UPDATE scheduled_tasks SET last_run_ms = ?1, last_status = ?2 WHERE id = ?3",
                params![ts, status, task_id],
            )?;
            Ok(())
        })
    }
}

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

    pub fn start_task(&self, id: &str, tool_name: &str) {
        let mut map = self.tasks.lock().unwrap_or_else(|e| e.into_inner());
        while map.len() >= TOOL_TASK_MAX_ENTRIES {
            let evict = map
                .iter()
                .filter(|(_, t)| t.status != "running")
                .min_by_key(|(_, t)| t.finished_at_ms.unwrap_or(t.started_at_ms))
                .map(|(k, _)| k.clone())
                .or_else(|| {
                    map.iter()
                        .min_by_key(|(_, t)| t.started_at_ms)
                        .map(|(k, _)| k.clone())
                });
            if let Some(k) = evict {
                map.remove(&k);
            } else {
                break;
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
    }

    pub fn append_output(&self, id: &str, chunk: &str) {
        let mut map = self.tasks.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(t) = map.get_mut(id) {
            if t.output.len() < TOOL_TASK_MAX_OUTPUT_BYTES {
                let remain = TOOL_TASK_MAX_OUTPUT_BYTES - t.output.len();
                let mut take = remain.min(chunk.len());
                while take > 0 && !chunk.is_char_boundary(take) {
                    take -= 1;
                }
                t.output.push_str(&chunk[..take]);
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
        if let Some(t) = map.get_mut(id) {
            t.cancelled = true;
            t.status = "cancelled".into();
            return true;
        }
        false
    }

    pub fn list(&self) -> Value {
        let map = self.tasks.lock().unwrap_or_else(|e| e.into_inner());
        let list: Vec<&ToolTaskState> = map.values().collect();
        json!(list)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scheduled_tasks_crud_and_run_history() {
        let tmp = std::env::temp_dir().join(format!("jarvis_sched_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let store = ScheduledTaskStore::new(&tmp);
        let id = store
            .create("Günlük RAG Sync", "0 9 * * *", "rag_sync", &json!({"root": "data"}))
            .unwrap();
        assert_eq!(store.list().len(), 1);
        store.record_run(id, true, "12 dosya güncellendi").unwrap();
        store.set_enabled(id, false).unwrap();
        assert!(!store.list()[0].enabled);
        store.delete(id).unwrap();
        assert!(store.list().is_empty());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn tool_task_queue_lifecycle_and_cancel() {
        let q = ToolTaskQueue::new();
        q.start_task("t1", "powershell");
        q.append_output("t1", "satir 1\n");
        assert!(q.cancel("t1"));
        q.finish("t1", false);
        let arr = q.list();
        assert_eq!(arr[0]["status"], json!("cancelled"));
    }

    #[test]
    fn tool_task_queue_caps_entries_and_output() {
        let q = ToolTaskQueue::new();
        for i in 0..125 {
            let id = format!("t_{i}");
            q.start_task(&id, "powershell");
            q.append_output(&id, &"x".repeat(20_000));
            q.finish(&id, true);
        }
        let arr = q.list();
        let list = arr.as_array().unwrap();
        assert_eq!(list.len(), TOOL_TASK_MAX_ENTRIES);
        assert!(list.iter().all(|v| v["output"].as_str().unwrap().len() <= TOOL_TASK_MAX_OUTPUT_BYTES));
    }

    #[test]
    fn tool_task_queue_truncates_multibyte_utf8_cleanly_at_cap() {
        let q = ToolTaskQueue::new();
        q.start_task("utf8_job", "powershell");
        let chunk = "Türkçe karakter testi: ğüşöçıİ — ".repeat(700);
        assert!(chunk.len() > TOOL_TASK_MAX_OUTPUT_BYTES);
        q.append_output("utf8_job", &chunk);
        q.append_output("utf8_job", "ekstra veri");
        q.finish("utf8_job", true);

        let arr = q.list();
        let item = arr.as_array().unwrap().iter().find(|v| v["id"] == "utf8_job").unwrap();
        let out = item["output"].as_str().unwrap();
        assert!(out.len() <= TOOL_TASK_MAX_OUTPUT_BYTES);
        assert!(out.starts_with("Türkçe karakter testi"));
        assert_eq!(item["status"], json!("completed"));
    }

    #[test]
    fn tool_task_queue_prefers_evicting_finished_tasks_over_running() {
        let q = ToolTaskQueue::new();
        q.start_task("active_long_job", "build");
        for i in 0..110 {
            let id = format!("done_{i}");
            q.start_task(&id, "quick");
            q.finish(&id, true);
        }
        let arr = q.list();
        let list = arr.as_array().unwrap();
        assert_eq!(list.len(), TOOL_TASK_MAX_ENTRIES);
        assert!(
            list.iter().any(|v| v["id"] == "active_long_job" && v["status"] == "running"),
            "Aktif çalışan görev bitmiş görevler varken kuyruktan atılmamalı"
        );
    }

    #[test]
    fn scheduled_task_store_records_failure_status_and_disabled_skip() {
        let tmp = std::env::temp_dir().join(format!("minus_sched_fail_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let store = ScheduledTaskStore::new(&tmp);
        let id = store
            .create("HataTesti", "* * * * *", "noop", &json!({}))
            .unwrap();
        store.record_run(id, false, "bağlantı zaman aşımı").unwrap();
        let tasks = store.list();
        assert_eq!(tasks[0].last_status, "error");

        store.set_enabled(id, false).unwrap();
        let ran = tick_due_tasks(&tmp, |_| Ok("çalışmamalı".into()));
        assert_eq!(ran, 0, "Devre dışı bırakılmış görev tetiklenmemeli");

        store.delete(id).unwrap();
        let _ = std::fs::remove_dir_all(&tmp);
    }
}

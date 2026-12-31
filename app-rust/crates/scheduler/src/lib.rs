//! Zamanlanmış görev deposu (`scheduled_tasks.db`) ve arka plan araç iş kuyruğu (`tool_tasks`).

pub mod runner;
pub use runner::{cron_matches_utc, is_valid_cron, local_time_parts, tick_due_tasks};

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

const MAX_TASK_RUNS_PER_TASK: i64 = 200;
const MAX_TASK_RUN_OUTPUT_BYTES: usize = 8192;

fn truncate_utf8_bytes(s: &str, max_bytes: usize) -> &str {
    if s.len() <= max_bytes {
        return s;
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

impl ScheduledTaskStore {
    pub fn new(data_dir: &Path) -> Self {
        let db_path = data_dir.join("veri").join("scheduled_tasks.db");
        if !db_path.exists() {
            let _ = Self::ensure_schema(&db_path);
        } else {
            Self::ensure_schema_once(&db_path);
        }
        Self { db_path }
    }

    fn ensure_schema_once(path: &Path) {
        use std::collections::HashSet;
        use std::sync::OnceLock;
        static INIT_DBS: OnceLock<Mutex<HashSet<PathBuf>>> = OnceLock::new();
        let set = INIT_DBS.get_or_init(|| Mutex::new(HashSet::new()));
        let key = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        if set.lock().unwrap_or_else(|e| e.into_inner()).contains(&key) {
            return;
        }
        if Self::ensure_schema(path).is_ok() {
            set.lock().unwrap_or_else(|e| e.into_inner()).insert(key);
        }
    }

    fn ensure_schema(path: &Path) -> Result<(), String> {
        with_db_write(path, |conn| {
            conn.execute_batch(
                "PRAGMA foreign_keys = ON;
                CREATE TABLE IF NOT EXISTS scheduled_tasks (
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
                    task_id INTEGER NOT NULL REFERENCES scheduled_tasks(id) ON DELETE CASCADE,
                    started_at_ms INTEGER NOT NULL,
                    finished_at_ms INTEGER NOT NULL,
                    ok INTEGER NOT NULL,
                    output TEXT NOT NULL
                );
                CREATE INDEX IF NOT EXISTS idx_task_runs_task_id_id
                    ON task_runs(task_id, id DESC);",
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
        if !is_valid_cron(schedule) {
            return Err(format!("Geçersiz cron ifadesi: {schedule}"));
        }
        Self::ensure_schema(&self.db_path)?;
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
        let conn = match open_sqlite_ro(&self.db_path) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("[minus-scheduler] scheduled_tasks.db açılamadı: {e}");
                return Vec::new();
            }
        };
        let mut stmt = match conn.prepare(
            "SELECT id, name, schedule, action_kind, payload_json, enabled, last_run_ms, last_status
             FROM scheduled_tasks ORDER BY id DESC",
        ) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("[minus-scheduler] scheduled_tasks sorgusu hazırlanamadı: {e}");
                return Vec::new();
            }
        };
        let rows = match stmt.query_map([], |r| {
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
            Ok(r) => r,
            Err(e) => {
                eprintln!("[minus-scheduler] scheduled_tasks satırları okunamadı: {e}");
                return Vec::new();
            }
        };
        let mut out = Vec::new();
        for row in rows {
            match row {
                Ok(task) => out.push(task),
                Err(e) => eprintln!("[minus-scheduler] scheduled_tasks satır hatası: {e}"),
            }
        }
        out
    }

    pub fn set_enabled(&self, id: i64, enabled: bool) -> Result<bool, String> {
        with_db_write(&self.db_path, |conn| {
            let changed = conn.execute(
                "UPDATE scheduled_tasks SET enabled = ?1 WHERE id = ?2",
                params![if enabled { 1 } else { 0 }, id],
            )?;
            Ok(changed > 0)
        })
    }

    pub fn delete(&self, id: i64) -> Result<bool, String> {
        with_db_write(&self.db_path, |conn| {
            let tx = conn.transaction()?;
            tx.execute("DELETE FROM task_runs WHERE task_id = ?1", params![id])?;
            let deleted = tx.execute("DELETE FROM scheduled_tasks WHERE id = ?1", params![id])?;
            tx.commit()?;
            Ok(deleted > 0)
        })
    }

    pub fn record_run(&self, task_id: i64, ok: bool, output: &str) -> Result<(), String> {
        let ts = now_ms();
        self.record_run_with_start(task_id, ts, ok, output)
    }

    pub fn record_run_with_start(
        &self,
        task_id: i64,
        started_at_ms: i64,
        ok: bool,
        output: &str,
    ) -> Result<(), String> {
        let finished_at_ms = now_ms();
        let status = if ok { "ok" } else { "error" };
        let clipped_output = truncate_utf8_bytes(output, MAX_TASK_RUN_OUTPUT_BYTES);
        with_db_write(&self.db_path, |conn| {
            let tx = conn.transaction()?;
            tx.execute(
                "INSERT INTO task_runs (task_id, started_at_ms, finished_at_ms, ok, output)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![task_id, started_at_ms, finished_at_ms, if ok { 1 } else { 0 }, clipped_output],
            )?;
            // Aynı dakikada çift tetiklemeyi önlemek için last_run_ms olarak started_at_ms kaydedilir.
            tx.execute(
                "UPDATE scheduled_tasks SET last_run_ms = ?1, last_status = ?2 WHERE id = ?3",
                params![started_at_ms, status, task_id],
            )?;
            // Sınırsız disk büyümesini önlemek için görev başına en yeni 200 koşuyu tut.
            tx.execute(
                "DELETE FROM task_runs WHERE task_id = ?1 AND id NOT IN (
                    SELECT id FROM task_runs WHERE task_id = ?1 ORDER BY id DESC LIMIT ?2
                )",
                params![task_id, MAX_TASK_RUNS_PER_TASK],
            )?;
            tx.commit()?;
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
    fn scheduled_tasks_crud_and_run_history() {
        let tmp = std::env::temp_dir().join(format!("jarvis_sched_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let store = ScheduledTaskStore::new(&tmp);
        assert!(
            store
                .create("Bozuk Cron", "99 99 * * *", "noop", &json!({}))
                .is_err(),
            "Geçersiz cron ifadesi reddedilmeli"
        );
        let id = store
            .create("Günlük RAG Sync", "0 9 * * *", "rag_sync", &json!({"root": "data"}))
            .unwrap();
        assert_eq!(store.list().len(), 1);
        store.record_run(id, true, "12 dosya güncellendi").unwrap();
        assert!(store.set_enabled(id, false).unwrap());
        assert!(!store.set_enabled(id + 9999, true).unwrap());
        assert!(!store.list()[0].enabled);
        store.delete(id).unwrap();
        assert!(store.list().is_empty());
        let _ = std::fs::remove_dir_all(&tmp);
    }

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
    fn task_runs_prunes_history_to_cap_and_truncates_large_turkish_output() {
        let tmp = std::env::temp_dir().join(format!("jarvis_sched_cap_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let store = ScheduledTaskStore::new(&tmp);
        let id = store.create("Yoğun Görev", "* * * * *", "noop", &json!({})).unwrap();
        let big_tr = "İstanbul şğüöçı ".repeat(1200);
        for _ in 0..215 {
            store.record_run(id, true, &big_tr).unwrap();
        }
        let conn = open_sqlite_ro(&tmp.join("veri").join("scheduled_tasks.db")).unwrap();
        let cnt: i64 = conn
            .query_row("SELECT COUNT(*) FROM task_runs WHERE task_id = ?1", params![id], |r| r.get(0))
            .unwrap();
        assert_eq!(cnt, MAX_TASK_RUNS_PER_TASK);
        let out_len: i64 = conn
            .query_row("SELECT LENGTH(CAST(output AS BLOB)) FROM task_runs WHERE task_id = ?1 LIMIT 1", params![id], |r| r.get(0))
            .unwrap();
        assert!((out_len as usize) <= MAX_TASK_RUN_OUTPUT_BYTES);

        // P09-7: idx_task_runs_task_id_id indeksi oluşturulmuş olmalı
        let idx_cnt: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='index' AND name='idx_task_runs_task_id_id'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(idx_cnt, 1, "task_runs (task_id, id DESC) indeksi mevcut olmalı");
        let _ = std::fs::remove_dir_all(&tmp);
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

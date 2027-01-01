//! Zamanlanmış görev deposu. Her görevin sıradaki zamanı veritabanında durur: uygulama kapalıyken, uykudayken ya da
//! meşgulken gelen zaman atlanmaz, ilk fırsatta bir kez çalışır.

use crate::cron::Schedule;
use minus_core::now_ms;
use minus_memory::{open_sqlite_ro, with_db_write};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock, PoisonError},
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
    /// Sıradaki çalışma; duraklatılmış görevde 0.
    pub next_run_ms: i64,
    /// Komut görevinin yazdığı sohbet.
    pub session_id: String,
}

/// Bitmiş bir çalışma.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TaskRun {
    pub started_at_ms: i64,
    pub finished_at_ms: i64,
    pub ok: bool,
    pub output: String,
}

#[derive(Clone, Debug)]
pub struct ScheduledTaskStore {
    db_path: PathBuf,
}

const MAX_TASK_RUNS_PER_TASK: i64 = 200;
const MAX_TASK_RUN_OUTPUT_BYTES: usize = 8192;
const MAX_NAME_CHARS: usize = 120;
const COLUMNS: &str = "id, name, schedule, action_kind, payload_json, enabled, last_run_ms, last_status, next_run_ms, session_id";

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

fn task_of(r: &rusqlite::Row) -> rusqlite::Result<ScheduledTask> {
    Ok(ScheduledTask {
        id: r.get(0)?,
        name: r.get(1)?,
        schedule: r.get(2)?,
        action_kind: r.get(3)?,
        payload_json: r.get(4)?,
        enabled: r.get::<_, i64>(5)? != 0,
        last_run_ms: r.get(6)?,
        last_status: r.get(7)?,
        next_run_ms: r.get(8)?,
        session_id: r.get(9)?,
    })
}

fn all_tasks(conn: &Connection, filter: &str) -> rusqlite::Result<Vec<ScheduledTask>> {
    conn.prepare(&format!("SELECT {COLUMNS} FROM scheduled_tasks {filter} ORDER BY id DESC"))?.query_map([], task_of)?.collect()
}

/// Başlayan çalışmayı bitişi boş bir satırla kaydeder.
fn open_run(conn: &Connection, task: &mut ScheduledTask, now: i64) -> rusqlite::Result<i64> {
    task.last_run_ms = now;
    conn.execute("UPDATE scheduled_tasks SET last_run_ms = ?1 WHERE id = ?2", params![now, task.id])?;
    conn.execute("INSERT INTO task_runs (task_id, started_at_ms, finished_at_ms, ok, output) VALUES (?1, ?2, 0, 0, '')", params![task.id, now])?;
    Ok(conn.last_insert_rowid())
}

impl ScheduledTaskStore {
    pub fn new(data_dir: &Path) -> Self {
        Self { db_path: data_dir.join("veri").join("scheduled_tasks.db") }
    }

    /// Tabloları kurar; eski dosyaya yeni sütunları ekler. Dosya başına bir kez iş yapar.
    fn prepare(&self) -> Result<(), String> {
        static READY: OnceLock<Mutex<HashSet<PathBuf>>> = OnceLock::new();
        let ready = READY.get_or_init(Default::default);
        if self.db_path.exists() && ready.lock().unwrap_or_else(PoisonError::into_inner).contains(&self.db_path) {
            return Ok(());
        }
        with_db_write(&self.db_path, |conn| {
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
                    task_id INTEGER NOT NULL REFERENCES scheduled_tasks(id) ON DELETE CASCADE,
                    started_at_ms INTEGER NOT NULL,
                    finished_at_ms INTEGER NOT NULL,
                    ok INTEGER NOT NULL,
                    output TEXT NOT NULL
                );
                CREATE INDEX IF NOT EXISTS idx_task_runs_task_id_id
                    ON task_runs(task_id, id DESC);",
            )?;
            for (column, kind) in [("next_run_ms", "INTEGER NOT NULL DEFAULT 0"), ("session_id", "TEXT NOT NULL DEFAULT ''")] {
                let has: bool = conn.query_row("SELECT count(*) > 0 FROM pragma_table_info('scheduled_tasks') WHERE name = ?1", [column], |r| r.get(0))?;
                if !has {
                    conn.execute_batch(&format!("ALTER TABLE scheduled_tasks ADD COLUMN {column} {kind};"))?;
                }
            }
            Ok(())
        })?;
        ready.lock().unwrap_or_else(PoisonError::into_inner).insert(self.db_path.clone());
        Ok(())
    }

    fn write<T>(&self, work: impl FnMut(&mut Connection) -> rusqlite::Result<T>) -> Result<T, String> {
        self.prepare()?;
        with_db_write(&self.db_path, work)
    }

    pub fn create(&self, name: &str, schedule: &str, action_kind: &str, payload: &Value) -> Result<i64, String> {
        let Some(times) = Schedule::parse(schedule) else {
            return Err(format!("Geçersiz cron ifadesi: {schedule}"));
        };
        let name: String = name.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(MAX_NAME_CHARS).collect();
        let next = times.next_at_or_after(now_ms()).ok_or("Bu zaman geçti; ileri bir tarih ve saat gerekli.")?;
        self.write(|conn| {
            conn.execute(
                "INSERT INTO scheduled_tasks (name, schedule, action_kind, payload_json, enabled, next_run_ms)
                 VALUES (?1, ?2, ?3, ?4, 1, ?5)",
                params![name, schedule, action_kind, payload.to_string(), next],
            )?;
            Ok(conn.last_insert_rowid())
        })
    }

    /// Bütün görevler, en yenisi başta. Dosya okunamıyorsa hata döner; boş liste görevler silinmiş gibi görünürdü.
    pub fn tasks(&self) -> Result<Vec<ScheduledTask>, String> {
        if !self.db_path.exists() {
            return Ok(Vec::new());
        }
        self.prepare()?;
        open_sqlite_ro(&self.db_path).and_then(|conn| all_tasks(&conn, "")).map_err(|e| format!("Zamanlanmış görevler okunamadı: {e}"))
    }

    /// Duraklatılan görev beklerken geçen zamanları biriktirmez; açılınca sıradaki zamanından sürer.
    pub fn set_enabled(&self, id: i64, enabled: bool) -> Result<bool, String> {
        self.write(|conn| {
            let schedule: Option<String> = rusqlite::OptionalExtension::optional(conn.query_row("SELECT schedule FROM scheduled_tasks WHERE id = ?1", [id], |r| r.get(0)))?;
            let Some(schedule) = schedule else { return Ok(false) };
            let next = if enabled { Schedule::parse(&schedule).and_then(|s| s.next_after(now_ms())).unwrap_or(i64::MAX) } else { 0 };
            conn.execute("UPDATE scheduled_tasks SET enabled = ?1, next_run_ms = ?2 WHERE id = ?3", params![i64::from(enabled), next, id])?;
            Ok(true)
        })
    }

    pub fn set_session(&self, id: i64, session_id: &str) -> Result<(), String> {
        self.write(|conn| conn.execute("UPDATE scheduled_tasks SET session_id = ?1 WHERE id = ?2", params![session_id, id]).map(|_| ()))
    }

    pub fn delete(&self, id: i64) -> Result<bool, String> {
        self.write(|conn| {
            let tx = conn.transaction()?;
            tx.execute("DELETE FROM task_runs WHERE task_id = ?1", params![id])?;
            let deleted = tx.execute("DELETE FROM scheduled_tasks WHERE id = ?1", params![id])?;
            tx.commit()?;
            Ok(deleted > 0)
        })
    }

    /// Bitmiş çalışmalar, en yenisi başta.
    pub fn runs(&self, task_id: i64, limit: usize) -> Result<Vec<TaskRun>, String> {
        if !self.db_path.exists() {
            return Ok(Vec::new());
        }
        let read = || -> rusqlite::Result<Vec<TaskRun>> {
            let conn = open_sqlite_ro(&self.db_path)?;
            conn.prepare("SELECT started_at_ms, finished_at_ms, ok, output FROM task_runs WHERE task_id = ?1 AND finished_at_ms > 0 ORDER BY id DESC LIMIT ?2")?
                .query_map(params![task_id, limit as i64], |r| Ok(TaskRun { started_at_ms: r.get(0)?, finished_at_ms: r.get(1)?, ok: r.get::<_, i64>(2)? != 0, output: r.get(3)? }))?
                .collect()
        };
        read().map_err(|e| format!("Görev geçmişi okunamadı: {e}"))
    }

    /// Önceki oturumda uygulama kapanınca yarıda kalan çalışmaları kapatır. Açılışta bir kez çağrılır.
    pub fn close_interrupted(&self) -> Result<usize, String> {
        if !self.db_path.exists() {
            return Ok(0);
        }
        self.write(|conn| {
            let tx = conn.transaction()?;
            tx.execute("UPDATE scheduled_tasks SET last_status = 'error' WHERE id IN (SELECT task_id FROM task_runs WHERE finished_at_ms = 0)", [])?;
            let closed = tx.execute(
                "UPDATE task_runs SET finished_at_ms = MAX(started_at_ms, 1), ok = 0, output = 'Uygulama kapandığı için yarıda kaldı.' WHERE finished_at_ms = 0",
                [],
            )?;
            tx.commit()?;
            Ok(closed)
        })
    }

    /// Zamanı gelmiş görevleri alır ve sıradaki zamanlarını ileri yazar: aynı zaman iki kez çalışmaz, birikmiş
    /// zamanlar tek çalışmaya iner. Önceki çalışması süren görev bu turu atlar.
    pub fn take_due(&self, now: i64) -> Result<Vec<DueTask>, String> {
        if !self.db_path.exists() {
            return Ok(Vec::new());
        }
        let check_clock = self.clock_may_have_moved(now);
        // İş yoksa (bakışların çoğu) yazma kilidi alınmaz.
        let any_due = || open_sqlite_ro(&self.db_path)?.query_row("SELECT EXISTS(SELECT 1 FROM scheduled_tasks WHERE enabled = 1 AND next_run_ms <= ?1)", [now], |r| r.get::<_, bool>(0));
        if !check_clock && any_due().is_ok_and(|due| !due) {
            return Ok(Vec::new());
        }
        let due = self.write(|conn| {
            let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            let mut due = Vec::new();
            for mut task in all_tasks(&tx, "WHERE enabled = 1")? {
                let Some(times) = Schedule::parse(&task.schedule) else {
                    tx.execute("UPDATE scheduled_tasks SET enabled = 0, last_status = 'error' WHERE id = ?1", [task.id])?;
                    continue;
                };
                // 0: önceki sürümden gelen görev. Kapalıyken geçen zamanı bilinmez, içinde bulunulan dakikadan başlar.
                if task.next_run_ms == 0 {
                    let ran_this_minute = task.last_run_ms / crate::cron::MINUTE_MS == now / crate::cron::MINUTE_MS;
                    task.next_run_ms = if ran_this_minute { times.next_after(now) } else { times.next_at_or_after(now) }.unwrap_or(i64::MAX);
                }
                let is_due = task.next_run_ms <= now;
                if is_due || check_clock {
                    let next = times.next_after(now).unwrap_or(i64::MAX);
                    // Saat geri alındıysa kayıtlı zaman gereğinden uzaktadır; görev aylarca çalışmazdı.
                    task.next_run_ms = if is_due { next } else { task.next_run_ms.min(next) };
                }
                tx.execute("UPDATE scheduled_tasks SET next_run_ms = ?1 WHERE id = ?2", params![task.next_run_ms, task.id])?;
                if is_due && let Some(running) = Running::start(&self.db_path, task.id) {
                    let run_id = open_run(&tx, &mut task, now)?;
                    due.push((task, run_id, running));
                }
            }
            tx.commit()?;
            Ok(due)
        })?;
        Ok(due.into_iter().rev().map(|(task, run_id, running)| DueTask { task, run_id, store: self.clone(), running, closed: false }).collect())
    }

    /// Görevi zamanını beklemeden alır. Sıradaki zamanı değişmez; duraklatılmış görev duraklatılmış kalır.
    pub fn take_now(&self, id: i64) -> Result<DueTask, String> {
        if !self.db_path.exists() {
            return Err("Görev bulunamadı.".into());
        }
        let running = Running::start(&self.db_path, id).ok_or("Görev zaten çalışıyor.")?;
        let taken = self.write(|conn| {
            let tx = conn.transaction()?;
            let Some(mut task) = all_tasks(&tx, &format!("WHERE id = {id}"))?.pop() else { return Ok(None) };
            let run_id = open_run(&tx, &mut task, now_ms())?;
            tx.commit()?;
            Ok(Some((task, run_id)))
        })?;
        let (task, run_id) = taken.ok_or("Görev bulunamadı.")?;
        Ok(DueTask { task, run_id, store: self.clone(), running, closed: false })
    }

    pub fn is_running(&self, id: i64) -> bool {
        running().lock().unwrap_or_else(PoisonError::into_inner).contains(&(self.db_path.clone(), id))
    }

    /// Uygulamanın ilk bakışında ve saat geri gittiğinde `true`.
    fn clock_may_have_moved(&self, now: i64) -> bool {
        static LAST_LOOK: OnceLock<Mutex<HashMap<PathBuf, i64>>> = OnceLock::new();
        let previous = LAST_LOOK.get_or_init(Default::default).lock().unwrap_or_else(PoisonError::into_inner).insert(self.db_path.clone(), now);
        previous.is_none_or(|last| now < last)
    }

    fn finish_run(&self, task_id: i64, run_id: i64, result: &Result<String, String>) -> Result<(), String> {
        let (ok, output) = match result {
            Ok(text) => (true, text),
            Err(text) => (false, text),
        };
        self.write(|conn| {
            let tx = conn.transaction()?;
            tx.execute(
                "UPDATE task_runs SET finished_at_ms = ?1, ok = ?2, output = ?3 WHERE id = ?4",
                params![now_ms(), i64::from(ok), truncate_utf8_bytes(output, MAX_TASK_RUN_OUTPUT_BYTES), run_id],
            )?;
            tx.execute("UPDATE scheduled_tasks SET last_status = ?1 WHERE id = ?2", params![if ok { "ok" } else { "error" }, task_id])?;
            // Disk sınırsız büyümesin diye görev başına en yeni çalışmalar tutulur.
            tx.execute(
                "DELETE FROM task_runs WHERE task_id = ?1 AND id NOT IN (SELECT id FROM task_runs WHERE task_id = ?1 ORDER BY id DESC LIMIT ?2)",
                params![task_id, MAX_TASK_RUNS_PER_TASK],
            )?;
            tx.commit()
        })
    }
}

/// Görev çalışırken ikinci kez başlatılmasını önler.
#[derive(Debug)]
struct Running(PathBuf, i64);

fn running() -> &'static Mutex<HashSet<(PathBuf, i64)>> {
    static RUNNING: OnceLock<Mutex<HashSet<(PathBuf, i64)>>> = OnceLock::new();
    RUNNING.get_or_init(Default::default)
}

impl Running {
    fn start(db_path: &Path, id: i64) -> Option<Self> {
        let key = (db_path.to_path_buf(), id);
        running().lock().unwrap_or_else(PoisonError::into_inner).insert(key.clone()).then(|| Self(key.0, key.1))
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        running().lock().unwrap_or_else(PoisonError::into_inner).remove(&(std::mem::take(&mut self.0), self.1));
    }
}

/// Zamanı gelmiş, çalıştırılmayı bekleyen görev. `finish` çağrılmadan düşerse çalışma hatalı kapanır.
#[derive(Debug)]
pub struct DueTask {
    pub task: ScheduledTask,
    run_id: i64,
    store: ScheduledTaskStore,
    #[allow(dead_code, reason = "düşünce kilidi bırakır")]
    running: Running,
    closed: bool,
}

impl DueTask {
    pub fn finish(mut self, result: Result<String, String>) {
        self.close(&result);
    }

    fn close(&mut self, result: &Result<String, String>) {
        self.closed = true;
        if let Err(e) = self.store.finish_run(self.task.id, self.run_id, result) {
            eprintln!("[minus-scheduler] '{}' görevinin sonucu yazılamadı: {e}", self.task.name);
        }
    }
}

impl Drop for DueTask {
    fn drop(&mut self) {
        if !self.closed {
            self.close(&Err("Görev beklenmedik biçimde yarıda kaldı.".to_string()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    struct Dir(PathBuf);
    impl Dir {
        fn new(tag: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("minus_sched_{tag}_{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
        fn store(&self) -> ScheduledTaskStore {
            ScheduledTaskStore::new(&self.0)
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const MINUTE: i64 = 60_000;
    const HOUR: i64 = 60 * MINUTE;

    fn names(due: &[DueTask]) -> Vec<&str> {
        due.iter().map(|d| d.task.name.as_str()).collect()
    }

    #[test]
    fn create_list_pause_and_delete() {
        let d = Dir::new("crud");
        let store = d.store();
        assert!(store.tasks().unwrap().is_empty());
        assert!(store.create("Bozuk", "99 99 * * *", "health", &json!({})).is_err());
        let id = store.create(" Günlük \n eşitleme ", "0 9 * * *", "rag_sync", &json!({"root": "data"})).unwrap();
        let task = store.tasks().unwrap().remove(0);
        assert_eq!((task.name.as_str(), task.enabled, task.last_status.as_str()), ("Günlük eşitleme", true, "idle"));
        assert!(task.next_run_ms > now_ms() - MINUTE);
        assert!(store.set_enabled(id, false).unwrap() && !store.set_enabled(id + 1, true).unwrap());
        assert_eq!(store.tasks().unwrap()[0].next_run_ms, 0);
        assert!(store.delete(id).unwrap() && !store.delete(id).unwrap());
        assert!(store.tasks().unwrap().is_empty());
    }

    #[test]
    fn a_time_runs_once_and_is_never_skipped() {
        let d = Dir::new("once");
        let store = d.store();
        store.create("Her dakika", "* * * * *", "health", &json!({})).unwrap();
        let start = now_ms();
        let mut due = store.take_due(start).unwrap();
        assert_eq!(names(&due), ["Her dakika"], "içinde bulunulan dakika sayılır");
        due.remove(0).finish(Ok("tamam".into()));
        assert!(store.take_due(start).unwrap().is_empty(), "aynı dakika iki kez çalışmaz");
        // Bakışlar 61 saniyede bir kaysa da hiçbir dakika atlanmaz.
        let mut runs = 0;
        for i in 1..=60 {
            for task in store.take_due(start + i * 61_000).unwrap() {
                runs += 1;
                task.finish(Ok(String::new()));
            }
        }
        assert_eq!(runs, 60);
    }

    #[test]
    fn times_missed_while_closed_run_once_on_return() {
        let d = Dir::new("missed");
        let store = d.store();
        store.create("Saatlik", "0 * * * *", "health", &json!({})).unwrap();
        for task in store.take_due(now_ms()).unwrap() {
            task.finish(Ok(String::new()));
        }
        let later = now_ms() + 5 * HOUR;
        let due = store.take_due(later).unwrap();
        assert_eq!(names(&due), ["Saatlik"]);
        assert!(due[0].task.next_run_ms > later && due[0].task.next_run_ms <= later + HOUR);
        drop(due);
        assert!(store.take_due(later).unwrap().is_empty(), "beş kaçan zaman tek çalışmadır");
        // Duraklatılan görev geçen zamanları biriktirmez.
        let id = store.tasks().unwrap()[0].id;
        store.set_enabled(id, false).unwrap();
        assert!(store.take_due(later + 5 * HOUR).unwrap().is_empty());
        store.set_enabled(id, true).unwrap();
        assert!(store.take_due(now_ms()).unwrap().is_empty());
    }

    #[test]
    fn a_running_task_is_not_started_again_and_others_are_not_held_back() {
        let d = Dir::new("running");
        let store = d.store();
        store.create("Uzun", "* * * * *", "health", &json!({})).unwrap();
        let long = store.take_due(now_ms()).unwrap();
        store.create("Kısa", "* * * * *", "health", &json!({})).unwrap();
        let next = store.take_due(now_ms() + 2 * MINUTE).unwrap();
        assert_eq!(names(&next), ["Kısa"]);
        drop((long, next));
        assert_eq!(store.take_due(now_ms() + 4 * MINUTE).unwrap().len(), 2);
    }

    #[test]
    fn a_task_can_be_run_now_without_moving_its_schedule() {
        let d = Dir::new("now");
        let store = d.store();
        assert!(store.take_now(1).unwrap_err().contains("bulunamadı"));
        let id = store.create("Aylık", "0 9 1 * *", "health", &json!({})).unwrap();
        store.set_enabled(id, false).unwrap();
        let run = store.take_now(id).unwrap();
        assert!(store.is_running(id) && run.task.last_run_ms > 0);
        assert!(store.take_now(id).unwrap_err().contains("zaten çalışıyor"));
        run.finish(Ok("tamam".into()));
        let paused = store.tasks().unwrap().remove(0);
        assert_eq!((paused.enabled, paused.next_run_ms, paused.last_status.as_str(), store.is_running(id)), (false, 0, "ok", false));
        store.set_enabled(id, true).unwrap();
        let next = store.tasks().unwrap()[0].next_run_ms;
        drop(store.take_now(id).unwrap());
        assert_eq!(store.tasks().unwrap()[0].next_run_ms, next);
        assert_eq!(store.runs(id, 9).unwrap().len(), 2);
        assert!(store.take_now(id + 1).is_err() && !store.is_running(id + 1));
    }

    #[test]
    fn outcomes_are_recorded_even_when_the_app_dies() {
        let d = Dir::new("outcome");
        let store = d.store();
        let id = store.create("Görev", "* * * * *", "health", &json!({})).unwrap();
        store.take_due(now_ms()).unwrap().remove(0).finish(Err("klasör yok".into()));
        let task = store.tasks().unwrap().remove(0);
        assert_eq!((task.last_status.as_str(), store.runs(id, 5).unwrap()[0].output.as_str()), ("error", "klasör yok"));
        drop(store.take_due(now_ms() + 2 * MINUTE).unwrap());
        assert!(store.runs(id, 5).unwrap()[0].output.contains("yarıda kaldı"));
        // Süreç öldü: kayıt açık kalır.
        std::mem::forget(store.take_due(now_ms() + 4 * MINUTE).unwrap());
        assert_eq!(store.runs(id, 9).unwrap().len(), 2);
        assert_eq!(store.close_interrupted().unwrap(), 1);
        assert!(store.runs(id, 9).unwrap()[0].output.contains("Uygulama kapandığı"));
    }

    #[test]
    fn a_clock_set_back_does_not_freeze_the_task() {
        let d = Dir::new("clock");
        let store = d.store();
        store.create("Günlük", "0 9 * * *", "health", &json!({})).unwrap();
        let year_ahead = now_ms() + 365 * 24 * HOUR;
        drop(store.take_due(year_ahead).unwrap());
        assert!(store.take_due(now_ms()).unwrap().is_empty());
        assert!(store.tasks().unwrap()[0].next_run_ms <= now_ms() + 25 * HOUR);
    }

    #[test]
    fn a_database_from_the_previous_version_opens_with_its_tasks() {
        let d = Dir::new("legacy");
        std::fs::create_dir_all(d.0.join("veri")).unwrap();
        let conn = Connection::open(d.0.join("veri").join("scheduled_tasks.db")).unwrap();
        conn.execute_batch(
            "CREATE TABLE scheduled_tasks (id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL, schedule TEXT NOT NULL, action_kind TEXT NOT NULL,
                payload_json TEXT NOT NULL DEFAULT '{}', enabled INTEGER NOT NULL DEFAULT 1, last_run_ms INTEGER NOT NULL DEFAULT 0, last_status TEXT NOT NULL DEFAULT 'idle');
             CREATE TABLE task_runs (id INTEGER PRIMARY KEY AUTOINCREMENT, task_id INTEGER NOT NULL REFERENCES scheduled_tasks(id) ON DELETE CASCADE,
                started_at_ms INTEGER NOT NULL, finished_at_ms INTEGER NOT NULL, ok INTEGER NOT NULL, output TEXT NOT NULL);
             INSERT INTO scheduled_tasks (name, schedule, action_kind, payload_json, last_run_ms, last_status) VALUES ('Eski', '* * * * *', 'prompt', '{\"prompt\":\"selam\"}', 5, 'ok');
             INSERT INTO task_runs (task_id, started_at_ms, finished_at_ms, ok, output) VALUES (1, 4, 5, 1, 'eski çıktı');",
        )
        .unwrap();
        drop(conn);
        let store = d.store();
        let task = store.tasks().unwrap().remove(0);
        assert_eq!((task.name.as_str(), task.last_run_ms, task.next_run_ms), ("Eski", 5, 0));
        assert_eq!(store.runs(1, 5).unwrap()[0].output, "eski çıktı");
        assert_eq!(names(&store.take_due(now_ms()).unwrap()), ["Eski"]);
    }

    #[test]
    fn a_damaged_database_is_an_error_not_an_empty_list() {
        let d = Dir::new("damaged");
        std::fs::create_dir_all(d.0.join("veri")).unwrap();
        std::fs::write(d.0.join("veri").join("scheduled_tasks.db"), "bozuk ".repeat(2000)).unwrap();
        assert!(d.store().tasks().is_err() && d.store().take_due(now_ms()).is_err());
    }

    #[test]
    fn history_is_capped_and_long_turkish_output_is_cut_cleanly() {
        let d = Dir::new("cap");
        let store = d.store();
        let id = store.create("Yoğun", "* * * * *", "health", &json!({})).unwrap();
        let text = "İstanbul şğüöçı ".repeat(1200);
        store
            .write(|conn| {
                let fill = "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 230) INSERT INTO task_runs (task_id, started_at_ms, finished_at_ms, ok, output) SELECT ?1, i, i, 1, '' FROM n";
                conn.execute(fill, [id])
            })
            .unwrap();
        store.take_due(now_ms()).unwrap().remove(0).finish(Ok(text.clone()));
        let runs = store.runs(id, 1000).unwrap();
        assert_eq!(runs.len() as i64, MAX_TASK_RUNS_PER_TASK);
        assert!(runs[0].output.len() <= MAX_TASK_RUN_OUTPUT_BYTES && text.starts_with(&runs[0].output));
    }

    #[test]
    fn a_one_time_task_runs_once_and_a_past_time_is_refused() {
        let dir = Dir::new("bir_kez");
        let store = dir.store();
        let past = Schedule::once_at(now_ms() - 3_600_000).unwrap();
        assert!(store.create("geç", &past, "prompt", &json!({ "prompt": "x" })).unwrap_err().contains("geçti"));
        let at = now_ms() + 120_000;
        store.create("bir kez", &Schedule::once_at(at).unwrap(), "prompt", &json!({ "prompt": "x" })).unwrap();
        assert!(store.take_due(now_ms()).unwrap().is_empty());
        let mut due = store.take_due(at).unwrap();
        assert_eq!(due.len(), 1);
        due.pop().unwrap().finish(Ok("tamam".into()));
        assert!(store.take_due(at + 86_400_000).unwrap().is_empty());
        assert_eq!(store.tasks().unwrap()[0].next_run_ms, i64::MAX);
    }
}

//! Üretim turları ve istem kuyruğu kayıtları.

use super::*;

/// `chat_generation_runs.db` — Prompt Queue + ajan turu Checkpoint/Resume deposu.
#[derive(Clone, Debug)]
pub struct GenerationRunStore {
    pub(super) db_path: PathBuf,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct QueuedPrompt {
    pub id: i64,
    pub session_id: String,
    pub content: String,
    pub status: String,
    pub created_at_ms: i64,
}

impl GenerationRunStore {
    pub fn new(data_dir: &Path) -> Self {
        let db_path = data_dir.join("veri").join("chat_generation_runs.db");
        let _ = Self::ensure_schema(&db_path);
        Self { db_path }
    }

    pub(super) fn ensure_schema(path: &Path) -> Result<(), String> {
        with_db_write(path, |conn| {
            conn.execute_batch(
                "CREATE TABLE IF NOT EXISTS prompt_queue (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    session_id TEXT NOT NULL,
                    content TEXT NOT NULL,
                    status TEXT NOT NULL DEFAULT 'queued',
                    created_at_ms INTEGER NOT NULL
                );
                CREATE TABLE IF NOT EXISTS run_checkpoints (
                    run_id TEXT PRIMARY KEY,
                    session_id TEXT NOT NULL,
                    round INTEGER NOT NULL,
                    status TEXT NOT NULL,
                    state_json TEXT NOT NULL,
                    updated_at_ms INTEGER NOT NULL
                );",
            )
        })
    }

    pub fn enqueue_prompt(&self, session_id: &str, content: &str) -> Result<i64, String> {
        let _ = Self::ensure_schema(&self.db_path);
        with_db_write(&self.db_path, |conn| {
            conn.execute(
                "INSERT INTO prompt_queue (session_id, content, status, created_at_ms) VALUES (?1, ?2, 'queued', ?3)",
                params![session_id, content, now_ms()],
            )?;
            Ok(conn.last_insert_rowid())
        })
    }

    pub fn list_queued(&self, session_id: &str) -> Vec<QueuedPrompt> {
        if !self.db_path.exists() {
            return Vec::new();
        }
        let Ok(conn) = open_sqlite_ro(&self.db_path) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        if let Ok(mut stmt) = conn.prepare(
            "SELECT id, session_id, content, status, created_at_ms FROM prompt_queue WHERE session_id = ?1 AND status = 'queued' ORDER BY id ASC",
        ) && let Ok(rows) = stmt.query_map(params![session_id], |r| {
            Ok(QueuedPrompt {
                id: r.get(0)?,
                session_id: r.get(1)?,
                content: r.get(2)?,
                status: r.get(3)?,
                created_at_ms: r.get(4)?,
            })
        }) {
            for row in rows.flatten() {
                out.push(row);
            }
        }
        out
    }

    /// Oturum kimliğini doğrulayarak yalnızca ilgili oturuma ait kuyruk öğesini günceller (IDOR koruması).
    pub fn mark_prompt_status_for_session(
        &self,
        session_id: &str,
        id: i64,
        status: &str,
    ) -> Result<bool, String> {
        if !self.db_path.exists() {
            return Ok(false);
        }
        with_db_write(&self.db_path, |conn| {
            let changed = conn.execute(
                "UPDATE prompt_queue SET status = ?1 WHERE id = ?2 AND session_id = ?3",
                params![status, id, session_id],
            )?;
            Ok(changed > 0)
        })
    }

    /// Kuyruğun en eski `'queued'` öğesini `BEGIN IMMEDIATE` işlemiyle atomik olarak alır ve `'done'` yapar.
    pub fn pop_prompt(&self, session_id: &str) -> Result<Option<QueuedPrompt>, String> {
        if !self.db_path.exists() {
            return Ok(None);
        }
        with_db_write(&self.db_path, |conn| {
            let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            let item_opt = {
                let mut stmt = tx.prepare(
                    "SELECT id, session_id, content, status, created_at_ms
                     FROM prompt_queue
                     WHERE session_id = ?1 AND status = 'queued'
                     ORDER BY id ASC
                     LIMIT 1",
                )?;
                let mut rows = stmt.query_map(params![session_id], |r| {
                    Ok(QueuedPrompt {
                        id: r.get(0)?,
                        session_id: r.get(1)?,
                        content: r.get(2)?,
                        status: r.get(3)?,
                        created_at_ms: r.get(4)?,
                    })
                })?;
                match rows.next() {
                    Some(res) => Some(res?),
                    None => None,
                }
            };
            let Some(mut item) = item_opt else {
                tx.commit()?;
                return Ok(None);
            };
            let changed = tx.execute(
                "UPDATE prompt_queue SET status = 'done' WHERE id = ?1 AND session_id = ?2 AND status = 'queued'",
                params![item.id, session_id],
            )?;
            tx.commit()?;
            if changed == 0 {
                return Ok(None);
            }
            item.status = "done".to_string();
            Ok(Some(item))
        })
    }

    pub fn clear_checkpoints_for_session(&self, session_id: &str) -> Result<usize, String> {
        if !self.db_path.exists() {
            return Ok(0);
        }
        with_db_write(&self.db_path, |conn| {
            conn.execute(
                "DELETE FROM run_checkpoints WHERE session_id = ?1",
                params![session_id],
            )
        })
    }

    pub fn save_checkpoint(
        &self,
        run_id: &str,
        session_id: &str,
        round: u32,
        status: &str,
        state: &Value,
    ) -> Result<(), String> {
        Self::ensure_schema(&self.db_path)?;
        let state_json = serde_json::to_string(state)
            .map_err(|e| format!("Checkpoint serileştirme hatası: {e}"))?;
        with_db_write(&self.db_path, |conn| {
            conn.execute(
                "INSERT INTO run_checkpoints (run_id, session_id, round, status, state_json, updated_at_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(run_id) DO UPDATE SET round = excluded.round, status = excluded.status,
                 state_json = excluded.state_json, updated_at_ms = excluded.updated_at_ms",
                params![run_id, session_id, round as i64, status, state_json, now_ms()],
            )?;
            conn.execute(
                "DELETE FROM run_checkpoints WHERE run_id NOT IN (
                    SELECT run_id FROM run_checkpoints ORDER BY updated_at_ms DESC, rowid DESC LIMIT 500
                )",
                [],
            )?;
            Ok(())
        })
    }

    pub fn load_latest_checkpoint(&self, session_id: &str) -> Option<Value> {
        if !self.db_path.exists() {
            return None;
        }
        let conn = open_sqlite_ro(&self.db_path).ok()?;
        conn.query_row(
            "SELECT run_id, round, status, state_json, updated_at_ms FROM run_checkpoints
             WHERE session_id = ?1 ORDER BY updated_at_ms DESC, rowid DESC LIMIT 1",
            params![session_id],
            |r| {
                let raw: String = r.get(3)?;
                let st = serde_json::from_str::<Value>(&raw).unwrap_or(json!({}));
                Ok(json!({
                    "run_id": r.get::<_, String>(0)?,
                    "round": r.get::<_, i64>(1)?,
                    "status": r.get::<_, String>(2)?,
                    "state": st,
                    "updated_at_ms": r.get::<_, i64>(4)?,
                }))
            },
        )
        .ok()
    }

}

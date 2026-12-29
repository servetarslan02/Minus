//! Gerçek `usage` & `timings` telemetrisi ve `profile_stats.db` deposu.

use minus_core::now_ms;
use minus_memory::{open_sqlite_ro, with_db_write};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct UsageTelemetry {
    pub prompt_tokens: u64,
    pub cached_tokens: u64,
    pub completion_tokens: u64,
    pub ttft_ms: f64,
    pub prompt_ms: f64,
    pub decode_ms: f64,
    pub prompt_tps: f64,
    pub decode_tps: f64,
    pub source: String,
}

impl UsageTelemetry {
    pub fn cache_hit_pct(&self) -> f64 {
        if self.prompt_tokens == 0 {
            return 0.0;
        }
        ((self.cached_tokens as f64 / self.prompt_tokens as f64) * 100.0).clamp(0.0, 100.0)
    }

    pub fn ingest_chunk(&mut self, v: &Value) {
        if let Some(u) = v.get("usage") {
            if let Some(pt) = u.get("prompt_tokens").and_then(|x| x.as_u64()) {
                self.prompt_tokens = pt;
                self.source = "usage".to_string();
            }
            if let Some(ct) = u.get("completion_tokens").and_then(|x| x.as_u64()) {
                self.completion_tokens = ct;
            }
            if let Some(cached) = u
                .pointer("/prompt_tokens_details/cached_tokens")
                .or_else(|| u.get("cache_read_input_tokens"))
                .or_else(|| u.get("cached_tokens"))
                .and_then(|x| x.as_u64())
            {
                self.cached_tokens = cached;
            }
        }
        if let Some(t) = v.get("timings") {
            self.source = "timings".to_string();
            if let Some(cn) = t.get("cache_n").and_then(|x| x.as_u64()) {
                self.cached_tokens = self.cached_tokens.max(cn);
            }
            if let Some(pn) = t.get("prompt_n").and_then(|x| x.as_u64()) {
                let total = pn.saturating_add(self.cached_tokens);
                if total > self.prompt_tokens {
                    self.prompt_tokens = total;
                }
            }
            if let Some(gn) = t.get("predicted_n").and_then(|x| x.as_u64()) {
                self.completion_tokens = gn;
            }
            if let Some(pms) = t.get("prompt_ms").and_then(|x| x.as_f64()) {
                self.prompt_ms = pms;
                if self.ttft_ms <= 0.0 {
                    self.ttft_ms = pms;
                }
            }
            if let Some(dms) = t.get("predicted_ms").and_then(|x| x.as_f64()) {
                self.decode_ms = dms;
            }
            if let Some(ptps) = t.get("prompt_per_second").and_then(|x| x.as_f64()) {
                self.prompt_tps = ptps;
            }
            if let Some(dtps) = t.get("predicted_per_second").and_then(|x| x.as_f64()) {
                self.decode_tps = dtps;
            }
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TurnStatRecord {
    pub session_id: String,
    pub model: String,
    pub backend: String,
    pub prompt_tokens: u64,
    pub cached_tokens: u64,
    pub completion_tokens: u64,
    pub ttft_ms: f64,
    pub decode_tps: f64,
    pub cache_hit_pct: f64,
    pub tool_calls: u32,
    pub tool_healed: u32,
    pub tool_errors: u32,
    pub client: String,
}

#[derive(Clone, Debug)]
pub struct ProfileStatsStore {
    db_path: PathBuf,
}

impl ProfileStatsStore {
    pub fn new(data_dir: &Path) -> Self {
        let db_path = data_dir.join("veri").join("profile_stats.db");
        let _ = Self::ensure_schema(&db_path);
        Self { db_path }
    }

    pub fn db_path(&self) -> &Path {
        &self.db_path
    }

    fn ensure_schema(path: &Path) -> Result<(), String> {
        with_db_write(path, |conn| {
            conn.execute_batch(
                "CREATE TABLE IF NOT EXISTS turn_stats (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    ts_ms INTEGER NOT NULL,
                    session_id TEXT NOT NULL,
                    model TEXT NOT NULL,
                    backend TEXT NOT NULL,
                    prompt_tokens INTEGER NOT NULL,
                    cached_tokens INTEGER NOT NULL,
                    completion_tokens INTEGER NOT NULL,
                    ttft_ms REAL NOT NULL,
                    decode_tps REAL NOT NULL,
                    cache_hit_pct REAL NOT NULL,
                    tool_calls INTEGER NOT NULL DEFAULT 0,
                    tool_healed INTEGER NOT NULL DEFAULT 0,
                    tool_errors INTEGER NOT NULL DEFAULT 0,
                    client TEXT NOT NULL DEFAULT 'jarvis-ui'
                );
                CREATE INDEX IF NOT EXISTS idx_turn_stats_ts ON turn_stats(ts_ms DESC);
                CREATE INDEX IF NOT EXISTS idx_turn_stats_model ON turn_stats(model);",
            )
        })
    }

    pub fn record(&self, rec: &TurnStatRecord) -> Result<(), String> {
        let _ = Self::ensure_schema(&self.db_path);
        with_db_write(&self.db_path, |conn| {
            conn.execute(
                "INSERT INTO turn_stats
                 (ts_ms, session_id, model, backend, prompt_tokens, cached_tokens, completion_tokens,
                  ttft_ms, decode_tps, cache_hit_pct, tool_calls, tool_healed, tool_errors, client)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
                params![
                    now_ms(),
                    rec.session_id,
                    rec.model,
                    rec.backend,
                    rec.prompt_tokens as i64,
                    rec.cached_tokens as i64,
                    rec.completion_tokens as i64,
                    rec.ttft_ms,
                    rec.decode_tps,
                    rec.cache_hit_pct,
                    rec.tool_calls as i64,
                    rec.tool_healed as i64,
                    rec.tool_errors as i64,
                    rec.client,
                ],
            )?;
            Ok(())
        })
    }

    pub fn summary(&self, limit: usize) -> Value {
        if !self.db_path.exists() {
            return json!({ "by_model": [], "recent": [] });
        }
        let Ok(conn) = open_sqlite_ro(&self.db_path) else {
            return json!({ "by_model": [], "recent": [] });
        };

        let mut by_model = Vec::new();
        if let Ok(mut stmt) = conn.prepare(
            "SELECT model, backend, COUNT(*) AS runs,
                    AVG(decode_tps), AVG(ttft_ms), AVG(cache_hit_pct),
                    SUM(prompt_tokens), SUM(completion_tokens),
                    SUM(tool_calls), SUM(tool_healed), SUM(tool_errors)
             FROM turn_stats GROUP BY model, backend ORDER BY runs DESC",
        ) {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok(json!({
                    "model": r.get::<_, String>(0)?,
                    "backend": r.get::<_, String>(1)?,
                    "runs": r.get::<_, i64>(2)?,
                    "avg_decode_tps": r.get::<_, f64>(3).unwrap_or(0.0),
                    "avg_ttft_ms": r.get::<_, f64>(4).unwrap_or(0.0),
                    "avg_cache_hit_pct": r.get::<_, f64>(5).unwrap_or(0.0),
                    "total_prompt_tokens": r.get::<_, i64>(6).unwrap_or(0),
                    "total_completion_tokens": r.get::<_, i64>(7).unwrap_or(0),
                    "total_tool_calls": r.get::<_, i64>(8).unwrap_or(0),
                    "total_tool_healed": r.get::<_, i64>(9).unwrap_or(0),
                    "total_tool_errors": r.get::<_, i64>(10).unwrap_or(0),
                }))
            }) {
                for row in rows.flatten() {
                    by_model.push(row);
                }
            }
        }

        let mut recent = Vec::new();
        if let Ok(mut stmt) = conn.prepare(
            "SELECT ts_ms, session_id, model, backend, prompt_tokens, cached_tokens,
                    completion_tokens, ttft_ms, decode_tps, cache_hit_pct, client
             FROM turn_stats ORDER BY id DESC LIMIT ?1",
        ) {
            if let Ok(rows) = stmt.query_map(params![limit as i64], |r| {
                Ok(json!({
                    "ts_ms": r.get::<_, i64>(0)?,
                    "session_id": r.get::<_, String>(1)?,
                    "model": r.get::<_, String>(2)?,
                    "backend": r.get::<_, String>(3)?,
                    "prompt_tokens": r.get::<_, i64>(4)?,
                    "cached_tokens": r.get::<_, i64>(5)?,
                    "completion_tokens": r.get::<_, i64>(6)?,
                    "ttft_ms": r.get::<_, f64>(7)?,
                    "decode_tps": r.get::<_, f64>(8)?,
                    "cache_hit_pct": r.get::<_, f64>(9)?,
                    "client": r.get::<_, String>(10)?,
                }))
            }) {
                for row in rows.flatten() {
                    recent.push(row);
                }
            }
        }
        json!({ "by_model": by_model, "recent": recent })
    }
}

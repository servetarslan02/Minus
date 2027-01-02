//! Gerçek `usage` & `timings` telemetrisi ve `profile_stats.db` deposu.

use minus_core::Locked as _;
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

fn finite_non_neg(v: f64) -> Option<f64> {
    if v.is_finite() && v >= 0.0 {
        Some(v)
    } else {
        None
    }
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
            if let Some(pt) = u
                .get("prompt_tokens")
                .or_else(|| u.get("input_tokens"))
                .and_then(|x| x.as_u64())
                && (pt > 0 || self.prompt_tokens == 0)
            {
                self.prompt_tokens = pt;
                self.source = "usage".to_string();
            }
            if let Some(ct) = u
                .get("completion_tokens")
                .or_else(|| u.get("output_tokens"))
                .and_then(|x| x.as_u64())
            {
                self.completion_tokens = ct;
            }
            if let Some(cached) = u
                .pointer("/prompt_tokens_details/cached_tokens")
                .or_else(|| u.get("cache_read_input_tokens"))
                .or_else(|| u.get("cached_tokens"))
                .and_then(|x| x.as_u64())
            {
                self.cached_tokens = if self.prompt_tokens > 0 {
                    cached.min(self.prompt_tokens)
                } else {
                    cached
                };
            }
        }
        if let Some(t) = v.get("timings") {
            self.source = "timings".to_string();
            let timing_cache = t.get("cache_n").and_then(|x| x.as_u64());
            if let Some(cn) = timing_cache {
                self.cached_tokens = self.cached_tokens.max(cn);
            }
            if let Some(pn) = t.get("prompt_n").and_then(|x| x.as_u64()) {
                // Yalnızca `timings.cache_n` ile topla; önceki `usage.cached_tokens` ile çift sayımı önle.
                let total = pn.saturating_add(timing_cache.unwrap_or(0));
                if total > self.prompt_tokens {
                    self.prompt_tokens = total;
                }
            }
            if let Some(gn) = t.get("predicted_n").and_then(|x| x.as_u64()) {
                self.completion_tokens = gn;
            }
            if let Some(pms) = t.get("prompt_ms").and_then(|x| x.as_f64()).and_then(finite_non_neg) {
                self.prompt_ms = pms;
                if self.ttft_ms <= 0.0 {
                    self.ttft_ms = pms;
                }
            }
            if let Some(dms) = t.get("predicted_ms").and_then(|x| x.as_f64()).and_then(finite_non_neg) {
                self.decode_ms = dms;
            }
            if let Some(ptps) = t.get("prompt_per_second").and_then(|x| x.as_f64()).and_then(finite_non_neg) {
                self.prompt_tps = ptps;
            }
            if let Some(dtps) = t.get("predicted_per_second").and_then(|x| x.as_f64()).and_then(finite_non_neg) {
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
        Self { db_path }
    }

    pub fn db_path(&self) -> &Path {
        &self.db_path
    }

    fn ensure_schema_once(path: &Path) -> Result<(), String> {
        use std::collections::HashSet;
        use std::sync::{Mutex, OnceLock};
        static INIT_DBS: OnceLock<Mutex<HashSet<PathBuf>>> = OnceLock::new();
        let set = INIT_DBS.get_or_init(|| Mutex::new(HashSet::new()));
        let key = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let non_empty = std::fs::metadata(path).map(|m| m.len() > 0).unwrap_or(false);
        if non_empty && set.locked().contains(&key) {
            return Ok(());
        }
        Self::ensure_schema(path)?;
        let final_key = std::fs::canonicalize(path).unwrap_or(key);
        set.locked().insert(final_key);
        Ok(())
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
                    client TEXT NOT NULL DEFAULT 'minus-ui'
                );
                CREATE INDEX IF NOT EXISTS idx_turn_stats_ts ON turn_stats(ts_ms DESC);
                CREATE INDEX IF NOT EXISTS idx_turn_stats_model ON turn_stats(model);",
            )
        })
    }

    pub fn record(&self, rec: &TurnStatRecord) -> Result<(), String> {
        // Yanıt üretmeden durdurulan tur ölçüm değildir; sıfırları ortalamaları düşürür.
        if rec.prompt_tokens + rec.completion_tokens == 0 {
            return Ok(());
        }
        Self::ensure_schema_once(&self.db_path)?;
        let ttft_ms = finite_non_neg(rec.ttft_ms).unwrap_or(0.0);
        let decode_tps = finite_non_neg(rec.decode_tps).unwrap_or(0.0);
        let cache_hit_pct = finite_non_neg(rec.cache_hit_pct)
            .unwrap_or(0.0)
            .clamp(0.0, 100.0);
        let prompt_tokens = i64::try_from(rec.prompt_tokens).unwrap_or(i64::MAX);
        let cached_tokens = i64::try_from(rec.cached_tokens).unwrap_or(i64::MAX);
        let completion_tokens = i64::try_from(rec.completion_tokens).unwrap_or(i64::MAX);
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
                    prompt_tokens,
                    cached_tokens,
                    completion_tokens,
                    ttft_ms,
                    decode_tps,
                    cache_hit_pct,
                    i64::from(rec.tool_calls),
                    i64::from(rec.tool_healed),
                    i64::from(rec.tool_errors),
                    rec.client,
                ],
            )?;
            Ok(())
        })?;
        static RECORD_COUNT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        if RECORD_COUNT
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            .is_multiple_of(100)
        {
            let _ = self.prune_old_records(90, 50_000);
        }
        Ok(())
    }

    /// Eski veya tavan satır sayısını aşan telemetri kayıtlarını budar.
    pub fn prune_old_records(&self, max_age_days: i64, max_rows: usize) -> Result<usize, String> {
        if !self.db_path.exists() {
            return Ok(0);
        }
        Self::ensure_schema_once(&self.db_path)?;
        let cutoff_ms = now_ms().saturating_sub(max_age_days.max(1).saturating_mul(86_400 * 1000));
        let cap = i64::try_from(max_rows.max(1)).unwrap_or(50_000);
        with_db_write(&self.db_path, |conn| {
            let tx = conn.transaction()?;
            let mut removed = tx.execute(
                "DELETE FROM turn_stats WHERE ts_ms < ?1",
                params![cutoff_ms],
            )?;
            removed += tx.execute(
                "DELETE FROM turn_stats WHERE id NOT IN (SELECT id FROM turn_stats ORDER BY id DESC LIMIT ?1)",
                params![cap],
            )?;
            tx.commit()?;
            let _ = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
            Ok(removed)
        })
    }

    pub fn summary(&self, limit: usize) -> Value {
        let safe_limit = limit.clamp(1, 500) as i64;
        if !self.db_path.exists() {
            return json!({ "by_model": [], "recent": [] });
        }
        let conn = match open_sqlite_ro(&self.db_path) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("[minus-engine] profile_stats.db açılamadı: {e}");
                return json!({ "by_model": [], "recent": [] });
            }
        };

        let mut by_model = Vec::new();
        match conn.prepare(
            "SELECT model, backend, COUNT(*) AS runs,
                    AVG(NULLIF(decode_tps, 0)), AVG(NULLIF(ttft_ms, 0)), AVG(cache_hit_pct),
                    SUM(prompt_tokens), SUM(completion_tokens),
                    SUM(tool_calls), SUM(tool_healed), SUM(tool_errors)
             FROM turn_stats GROUP BY model, backend ORDER BY runs DESC",
        ) {
            Ok(mut stmt) => match stmt.query_map([], |r| {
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
                Ok(rows) => {
                    for row in rows {
                        match row {
                            Ok(v) => by_model.push(v),
                            Err(e) => eprintln!("[minus-engine] by_model satır hatası: {e}"),
                        }
                    }
                }
                Err(e) => eprintln!("[minus-engine] by_model sorgu hatası: {e}"),
            },
            Err(e) => eprintln!("[minus-engine] by_model prepare hatası: {e}"),
        }

        let mut recent = Vec::new();
        match conn.prepare(
            "SELECT ts_ms, session_id, model, backend, prompt_tokens, cached_tokens,
                    completion_tokens, ttft_ms, decode_tps, cache_hit_pct,
                    tool_calls, tool_healed, tool_errors, client
             FROM turn_stats ORDER BY id DESC LIMIT ?1",
        ) {
            Ok(mut stmt) => match stmt.query_map(params![safe_limit], |r| {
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
                    "tool_calls": r.get::<_, i64>(10).unwrap_or(0),
                    "tool_healed": r.get::<_, i64>(11).unwrap_or(0),
                    "tool_errors": r.get::<_, i64>(12).unwrap_or(0),
                    "client": r.get::<_, String>(13)?,
                }))
            }) {
                Ok(rows) => {
                    for row in rows {
                        match row {
                            Ok(v) => recent.push(v),
                            Err(e) => eprintln!("[minus-engine] recent satır hatası: {e}"),
                        }
                    }
                }
                Err(e) => eprintln!("[minus-engine] recent sorgu hatası: {e}"),
            },
            Err(e) => eprintln!("[minus-engine] recent prepare hatası: {e}"),
        }
        json!({ "by_model": by_model, "recent": recent })
    }
}

/// Akışlı isteğe token sayımını ekletir; istemci kendi seçimini yazdıysa dokunulmaz.
pub fn attach_stream_usage_option(payload: &mut Value) {
    if payload.get("stream").and_then(|v| v.as_bool()) == Some(true)
        && let Some(obj) = payload.as_object_mut() {
            obj.entry("stream_options")
                .or_insert_with(|| json!({ "include_usage": true }));
        }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn telemetry_rejects_nan_and_avoids_double_counting_cached_tokens() {
        let mut t = UsageTelemetry::default();
        t.ingest_chunk(&json!({
            "usage": {
                "prompt_tokens": 1000,
                "completion_tokens": 50,
                "prompt_tokens_details": { "cached_tokens": 800 }
            }
        }));
        t.ingest_chunk(&json!({
            "timings": {
                "prompt_n": 1000,
                "cache_n": 0,
                "predicted_n": 55,
                "prompt_ms": -5.0,
                "predicted_per_second": 42.5
            }
        }));
        assert_eq!(t.prompt_tokens, 1000, "usage.cached_tokens + timings.prompt_n çift sayılmamalı");
        assert_eq!(t.completion_tokens, 55);
        assert_eq!(t.prompt_ms, 0.0, "negatif prompt_ms yoksayılmalı");
        assert_eq!(t.decode_tps, 42.5);
        t.ingest_chunk(&json!({
            "usage": { "prompt_tokens": 100, "cached_tokens": 500 }
        }));
        assert_eq!(t.cached_tokens, 100, "cached_tokens prompt_tokens değerini aşmamalı");
        // Geçerli prompt_tokens sonrasında gelen prompt_tokens == 0 chunk'ı üzerine yazmamalı
        t.ingest_chunk(&json!({
            "usage": { "prompt_tokens": 0, "completion_tokens": 60 }
        }));
        assert_eq!(t.prompt_tokens, 100);
        assert_eq!(t.completion_tokens, 60);
    }

    #[test]
    fn profile_stats_sanitizes_non_finite_and_caps_summary_limit() {
        let tmp = std::env::temp_dir().join(format!("minus-telem-test-{}", now_ms()));
        let _ = std::fs::remove_dir_all(&tmp);
        let store = ProfileStatsStore::new(&tmp);
        store
            .record(&TurnStatRecord {
                session_id: "s1".into(),
                model: "m1".into(),
                backend: "strata".into(),
                prompt_tokens: 100,
                cached_tokens: 50,
                completion_tokens: 20,
                ttft_ms: f64::NAN,
                decode_tps: f64::INFINITY,
                cache_hit_pct: 180.0,
                tool_calls: 2,
                tool_healed: 1,
                tool_errors: 0,
                client: "test".into(),
            })
            .unwrap();
        let sum = store.summary(0);
        let rec = &sum["recent"][0];
        assert_eq!(rec["ttft_ms"].as_f64(), Some(0.0));
        assert_eq!(rec["decode_tps"].as_f64(), Some(0.0));
        assert_eq!(rec["cache_hit_pct"].as_f64(), Some(100.0));
        assert_eq!(rec["tool_calls"].as_i64(), Some(2));
        assert_eq!(rec["tool_healed"].as_i64(), Some(1));
        assert_eq!(rec["tool_errors"].as_i64(), Some(0));
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn an_empty_turn_is_not_counted_and_an_unmeasured_speed_does_not_lower_the_average() {
        let tmp = std::env::temp_dir().join(format!("minus-telem-empty-{}", now_ms()));
        let store = ProfileStatsStore::new(&tmp);
        let turn = |tokens: u64, tps: f64| TurnStatRecord {
            session_id: "s".into(), model: "m".into(), backend: "strata".into(), prompt_tokens: tokens, cached_tokens: 0,
            completion_tokens: tokens, ttft_ms: 10.0, decode_tps: tps, cache_hit_pct: 0.0, tool_calls: 0, tool_healed: 0,
            tool_errors: 0, client: "test".into(),
        };
        for rec in [turn(0, 0.0), turn(5, 0.0), turn(5, 40.0)] {
            store.record(&rec).unwrap();
        }
        let sum = store.summary(10);
        assert_eq!(sum["by_model"][0]["runs"], 2);
        assert_eq!(sum["by_model"][0]["avg_decode_tps"].as_f64(), Some(40.0));
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn telemetry_ingests_anthropic_tokens_and_prunes_excess_rows() {
        let mut t = UsageTelemetry::default();
        t.ingest_chunk(&json!({
            "usage": {
                "input_tokens": 320,
                "output_tokens": 80,
                "cache_read_input_tokens": 160
            }
        }));
        assert_eq!(t.prompt_tokens, 320);
        assert_eq!(t.completion_tokens, 80);
        assert_eq!(t.cached_tokens, 160);
        assert!((t.cache_hit_pct() - 50.0).abs() < 0.01);

        let tmp = std::env::temp_dir().join(format!("minus-telem-prune-{}", now_ms()));
        let _ = std::fs::remove_dir_all(&tmp);
        let store = ProfileStatsStore::new(&tmp);
        for i in 0..5 {
            store
                .record(&TurnStatRecord {
                    session_id: format!("s{i}"),
                    model: "m1".into(),
                    backend: "strata".into(),
                    prompt_tokens: 10,
                    cached_tokens: 5,
                    completion_tokens: 4,
                    ttft_ms: 12.0,
                    decode_tps: 30.0,
                    cache_hit_pct: 50.0,
                    tool_calls: 0,
                    tool_healed: 0,
                    tool_errors: 0,
                    client: "test".into(),
                })
                .unwrap();
        }
        let deleted = store.prune_old_records(90, 2).unwrap();
        assert_eq!(deleted, 3);
        let sum = store.summary(10);
        assert_eq!(sum["recent"].as_array().map(|a| a.len()), Some(2));
        let _ = std::fs::remove_dir_all(&tmp);
    }
}

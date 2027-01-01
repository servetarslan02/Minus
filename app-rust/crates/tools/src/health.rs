//! Tool Health Monitor & Performance Scoring (Salt Gözlem — Engelleme / Devre Kesici YOK).
//!
//! Her araç veya MCP çağrısının başarı oranını, ardışık hata sayısını, ortalama gecikmesini
//! ve son hata özetini `data/veri/profile_stats.db` (`tool_health_metrics`) içinde kaydeder.
//! Hiçbir aracı, beceriyi veya MCP sunucusunu engellemez; yalnızca görünürlük ve sıralama puanı sağlar.

use minus_memory::{open_sqlite_ro, with_db_write};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolHealthMetric {
    pub tool_name: String,
    pub total_calls: i64,
    pub success_calls: i64,
    pub error_calls: i64,
    pub consecutive_errors: i64,
    pub success_rate: f64,
    pub avg_ms: f64,
    pub score: f64,
    /// Yalnızca görsel/bilgi durumu: "healthy" | "warning" | "degraded" (asla bloklamaz).
    pub status: String,
    pub last_error: String,
    pub last_called_ms: i64,
}

#[derive(Debug, Clone)]
pub struct ToolHealthStore {
    db_path: PathBuf,
}

fn now_unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn compute_perf_score(success_rate: f64, avg_ms: f64) -> f64 {
    let sr = if success_rate.is_finite() {
        success_rate.clamp(0.0, 1.0)
    } else {
        1.0
    };
    let lat = if avg_ms.is_finite() && avg_ms >= 0.0 {
        1.0 / (1.0 + avg_ms / 1500.0)
    } else {
        0.5
    };
    ((sr * 0.70 + lat * 0.30).clamp(0.0, 1.0) * 100.0).round() / 100.0
}

fn classify_health_status(consecutive_errors: i64) -> String {
    if consecutive_errors >= 3 {
        "degraded".to_string()
    } else if consecutive_errors >= 1 {
        "warning".to_string()
    } else {
        "healthy".to_string()
    }
}

impl ToolHealthStore {
    pub fn new(db_path: impl Into<PathBuf>) -> Self {
        Self {
            db_path: db_path.into(),
        }
    }

    pub fn for_data_dir(data_dir: &Path) -> Self {
        Self::new(data_dir.join("veri").join("profile_stats.db"))
    }

    fn ensure_schema(conn: &rusqlite::Connection) -> rusqlite::Result<()> {
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS tool_health_metrics (
                tool_name TEXT PRIMARY KEY,
                total_calls INTEGER NOT NULL DEFAULT 0,
                success_calls INTEGER NOT NULL DEFAULT 0,
                error_calls INTEGER NOT NULL DEFAULT 0,
                consecutive_errors INTEGER NOT NULL DEFAULT 0,
                avg_ms REAL NOT NULL DEFAULT 0.0,
                last_error TEXT NOT NULL DEFAULT '',
                last_called_ms INTEGER NOT NULL DEFAULT 0
            );",
        )
    }

    /// Salt gözlem kaydı — asla hata fırlatıp araç çalışmasını engellemez.
    pub fn record(&self, tool_name: &str, ok: bool, duration_ms: u64, last_error: Option<&str>) {
        let name = tool_name.trim();
        if name.is_empty() {
            return;
        }
        let err_snippet: String = last_error
            .unwrap_or("")
            .trim()
            .chars()
            .take(240)
            .collect();
        let dur_f = duration_ms as f64;
        let ts = now_unix_ms();
        let _ = with_db_write(&self.db_path, |conn| {
            Self::ensure_schema(conn)?;
            let existing: Option<(i64, i64, i64, i64, f64, String)> = conn
                .query_row(
                    "SELECT total_calls, success_calls, error_calls, consecutive_errors, avg_ms, last_error
                     FROM tool_health_metrics WHERE tool_name = ?1",
                    params![name],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
                )
                .ok();
            let (tot, suc, err_c, cons_err, avg_ms, prev_err) = existing.unwrap_or((0, 0, 0, 0, 0.0, String::new()));
            let next_tot = tot.saturating_add(1);
            let next_suc = if ok { suc.saturating_add(1) } else { suc };
            let next_err = if ok { err_c } else { err_c.saturating_add(1) };
            let next_cons = if ok { 0 } else { cons_err.saturating_add(1) };
            let next_avg = if tot <= 0 {
                dur_f
            } else {
                // Yakın geçmişe duyarlı üstel hareketli ortalama (EMA, alpha = 0.25)
                (avg_ms * 0.75) + (dur_f * 0.25)
            };
            let next_last_err = if ok {
                prev_err
            } else if !err_snippet.is_empty() {
                err_snippet.clone()
            } else {
                "Araç hata döndürdü".to_string()
            };
            conn.execute(
                "INSERT INTO tool_health_metrics
                 (tool_name, total_calls, success_calls, error_calls, consecutive_errors, avg_ms, last_error, last_called_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                 ON CONFLICT(tool_name) DO UPDATE SET
                   total_calls = excluded.total_calls,
                   success_calls = excluded.success_calls,
                   error_calls = excluded.error_calls,
                   consecutive_errors = excluded.consecutive_errors,
                   avg_ms = excluded.avg_ms,
                   last_error = excluded.last_error,
                   last_called_ms = excluded.last_called_ms",
                params![name, next_tot, next_suc, next_err, next_cons, next_avg, next_last_err, ts],
            )?;
            Ok(())
        });
    }

    pub fn list_all(&self) -> Vec<ToolHealthMetric> {
        if !self.db_path.exists() {
            return Vec::new();
        }
        let Ok(conn) = open_sqlite_ro(&self.db_path) else {
            return Vec::new();
        };
        let Ok(mut st) = conn.prepare(
            "SELECT tool_name, total_calls, success_calls, error_calls, consecutive_errors, avg_ms, last_error, last_called_ms
             FROM tool_health_metrics
             ORDER BY total_calls DESC, tool_name ASC
             LIMIT 300",
        ) else {
            return Vec::new();
        };
        let Ok(rows) = st.query_map([], |r| {
            let tool_name: String = r.get(0)?;
            let total_calls: i64 = r.get(1)?;
            let success_calls: i64 = r.get(2)?;
            let error_calls: i64 = r.get(3)?;
            let consecutive_errors: i64 = r.get(4)?;
            let avg_ms: f64 = r.get(5)?;
            let last_error: String = r.get(6)?;
            let last_called_ms: i64 = r.get(7)?;
            let sr = if total_calls > 0 {
                (success_calls as f64) / (total_calls as f64)
            } else {
                1.0
            };
            let score = compute_perf_score(sr, avg_ms);
            Ok(ToolHealthMetric {
                tool_name,
                total_calls,
                success_calls,
                error_calls,
                consecutive_errors,
                success_rate: (sr * 1000.0).round() / 1000.0,
                avg_ms: (avg_ms * 10.0).round() / 10.0,
                score,
                status: classify_health_status(consecutive_errors),
                last_error,
                last_called_ms,
            })
        }) else {
            return Vec::new();
        };
        rows.flatten().collect()
    }

    /// Yeterince denenmiş araçların başarı oranı (0-1). Süre katılmaz: derleme yapan araç yavaş diye kötü değildir.
    pub fn success_rates(&self) -> HashMap<String, f64> {
        const ENOUGH_CALLS: i64 = 3;
        self.list_all().into_iter().filter(|m| m.total_calls >= ENOUGH_CALLS).map(|m| (m.tool_name.to_lowercase(), m.success_rate)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn health_observational_records_and_never_blocks() {
        let dir = std::env::temp_dir().join(format!(
            "minus_tool_health_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let store = ToolHealthStore::for_data_dir(&dir);

        // Sağlıklı hızlı araç
        store.record("read_file", true, 12, None);
        store.record("read_file", true, 18, None);

        // 3 ardışık hata alan araç -> yalnızca 'degraded' olarak raporlanır, asla bloklanmaz
        store.record("mcp_weather", false, 800, Some("timeout 1"));
        store.record("mcp_weather", false, 900, Some("timeout 2"));
        store.record("mcp_weather", false, 1000, Some("timeout 3"));

        let list = store.list_all();
        let rf = list.iter().find(|m| m.tool_name == "read_file").unwrap();
        assert_eq!(rf.status, "healthy");
        assert_eq!(rf.success_rate, 1.0);
        assert!(rf.score > 0.9);

        let mw = list.iter().find(|m| m.tool_name == "mcp_weather").unwrap();
        assert_eq!(mw.status, "degraded");
        assert_eq!(mw.consecutive_errors, 3);
        assert_eq!(mw.last_error, "timeout 3");
        assert!(rf.score > mw.score);

        // 4. çağrıda başarı gelirse anında 'healthy' durumuna döner
        store.record("mcp_weather", true, 120, None);
        let list2 = store.list_all();
        let mw2 = list2.iter().find(|m| m.tool_name == "mcp_weather").unwrap();
        assert_eq!(mw2.status, "healthy");
        assert_eq!(mw2.consecutive_errors, 0);

        let _ = std::fs::remove_dir_all(&dir);
    }
}

pub mod tool_cache {
    use crate::bridge;
    use rusqlite::{params, Connection};
    use std::path::Path;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn now_secs() -> f64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.0)
    }

    pub fn open_cache_db(db_path: &Path) -> Result<Connection, String> {
        if let Some(parent) = db_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let conn = Connection::open(db_path).map_err(|e| e.to_string())?;
        let _ = conn.execute_batch(
            "PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL; PRAGMA busy_timeout = 5000;",
        );
        conn.execute(
            "CREATE TABLE IF NOT EXISTS tool_onbellek (
                anahtar TEXT PRIMARY KEY,
                tool TEXT NOT NULL DEFAULT '',
                sonuc TEXT NOT NULL,
                zaman REAL NOT NULL,
                sorgu TEXT NOT NULL DEFAULT '',
                ns TEXT NOT NULL DEFAULT ''
            )",
            [],
        )
        .map_err(|e| e.to_string())?;
        conn.execute(
            "CREATE TABLE IF NOT EXISTS onbellek_istatistik (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                zaman REAL NOT NULL,
                tool TEXT NOT NULL,
                olay TEXT NOT NULL
            )",
            [],
        )
        .map_err(|e| e.to_string())?;
        Ok(conn)
    }

    pub fn record_stat(conn: &Connection, tool: &str, event: &str) {
        let now = now_secs();
        let _ = conn.execute(
            "INSERT INTO onbellek_istatistik(zaman, tool, olay) VALUES (?1, ?2, ?3)",
            params![now, tool, event],
        );
        let cutoff = now - 30.0 * 86400.0;
        let _ = conn.execute(
            "DELETE FROM onbellek_istatistik WHERE zaman < ?1",
            params![cutoff],
        );
    }

    pub fn put_cached(
        db_path: &Path,
        key: &str,
        tool: &str,
        ns: &str,
        query: &str,
        result: &str,
    ) -> Result<(), String> {
        let conn = open_cache_db(db_path)?;
        conn.execute(
            "INSERT OR REPLACE INTO tool_onbellek(anahtar, tool, sonuc, zaman, sorgu, ns)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![key, tool, result, now_secs(), query, ns],
        )
        .map_err(|e| e.to_string())?;
        record_stat(&conn, tool, "yaz");
        Ok(())
    }

    pub fn get_cached(db_path: &Path, key: &str, tool: &str, ttl_secs: f64) -> Option<String> {
        let conn = open_cache_db(db_path).ok()?;
        let min_time = now_secs() - ttl_secs;
        let res: Option<String> = conn
            .query_row(
                "SELECT sonuc FROM tool_onbellek WHERE anahtar = ?1 AND zaman > ?2",
                params![key, min_time],
                |r| r.get(0),
            )
            .ok();
        record_stat(&conn, tool, if res.is_some() { "hit" } else { "miss" });
        res
    }

    /// Semantik L2 önbellek: tam eşleşme kaçarsa aynı araçta token Jaccard >= 0.40 olan taze kaydı döner.
    pub fn get_semantic_cached(
        db_path: &Path,
        tool: &str,
        query: &str,
        ttl_secs: f64,
    ) -> Option<String> {
        let conn = open_cache_db(db_path).ok()?;
        let min_time = now_secs() - ttl_secs;
        let mut stmt = conn
            .prepare("SELECT sorgu, sonuc FROM tool_onbellek WHERE tool = ?1 AND zaman > ?2 ORDER BY zaman DESC LIMIT 50")
            .ok()?;
        let rows = stmt
            .query_map(params![tool, min_time], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })
            .ok()?;
        let mut best: Option<(f64, String)> = None;
        for row in rows.flatten() {
            let sim = bridge::semantic_token_similarity(query, &row.0);
            if sim >= bridge::SEMANTIC_CACHE_THRESHOLD {
                if best.as_ref().map(|b| sim > b.0).unwrap_or(true) {
                    best = Some((sim, row.1));
                }
            }
        }
        let out = best.map(|b| b.1);
        record_stat(&conn, tool, if out.is_some() { "semantic_hit" } else { "miss" });
        out
    }

    pub fn invalidate_ns(db_path: &Path, ns: &str) -> Result<usize, String> {
        let conn = open_cache_db(db_path)?;
        conn.execute("DELETE FROM tool_onbellek WHERE ns = ?1", params![ns])
            .map_err(|e| e.to_string())
    }

    /// Salt-okunur güvenli inceleme shell komutlarını ayırt eder (yalnızca önbellek için).
    pub fn is_readonly_shell_command(cmd: &str) -> bool {
        let lower = cmd.trim().to_ascii_lowercase();
        if lower.is_empty() || lower.contains('\n') || lower.contains('\r') {
            return false;
        }
        const BLOCKED: &[&str] = &[
            ">",
            ">>",
            "|",
            ";",
            "&&",
            "||",
            "`",
            "$(",
            "rm ",
            "del ",
            "remove-item",
            "set-content",
            "add-content",
            "out-file",
            "new-item",
            "move-item",
            "copy-item",
            "rename-item",
            "mkdir",
            "md ",
            "rmdir",
            "kill",
            "stop-process",
            "start-process",
            "invoke-expression",
            "iex ",
            "npm install",
            "cargo build",
            "cargo run",
            "git commit",
            "git push",
            "git pull",
            "git checkout",
            "git reset",
            "git add",
            "git rm",
        ];
        if BLOCKED.iter().any(|tok| lower.contains(tok)) {
            return false;
        }
        const ALLOWED_PREFIXES: &[&str] = &[
            "git status",
            "git log",
            "git diff",
            "git branch",
            "git show",
            "dir",
            "ls",
            "get-childitem",
            "get-content",
            "select-string",
            "type ",
            "cat ",
            "rg ",
            "where.exe",
            "cargo --version",
            "rustc --version",
            "node -v",
            "python --version",
            "pwd",
            "get-location",
        ];
        ALLOWED_PREFIXES.iter().any(|p| {
            lower == p.trim()
                || (p.ends_with(' ') && lower.starts_with(p))
                || (lower.starts_with(p)
                    && lower
                        .as_bytes()
                        .get(p.len())
                        .map(|b| b.is_ascii_whitespace())
                        .unwrap_or(false))
        })
    }

    pub fn stats(db_path: &Path) -> serde_json::Value {
        if !db_path.exists() {
            return serde_json::json!({
                "entries": 0,
                "hits": 0,
                "semantic_hits": 0,
                "misses": 0,
                "writes": 0,
                "hit_rate_pct": 0.0,
                "by_tool": []
            });
        }
        let Ok(conn) = open_cache_db(db_path) else {
            return serde_json::json!({
                "entries": 0,
                "hits": 0,
                "semantic_hits": 0,
                "misses": 0,
                "writes": 0,
                "hit_rate_pct": 0.0,
                "by_tool": []
            });
        };
        let entries: i64 = conn
            .query_row("SELECT COUNT(*) FROM tool_onbellek", [], |r| r.get(0))
            .unwrap_or(0);
        let mut hits: i64 = 0;
        let mut semantic_hits: i64 = 0;
        let mut misses: i64 = 0;
        let mut writes: i64 = 0;
        if let Ok(mut stmt) = conn.prepare(
            "SELECT olay, COUNT(*) FROM onbellek_istatistik GROUP BY olay",
        ) {
            if let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))) {
                for (olay, cnt) in rows.flatten() {
                    match olay.as_str() {
                        "hit" => hits = cnt,
                        "semantic_hit" => semantic_hits = cnt,
                        "miss" => misses = cnt,
                        "yaz" => writes = cnt,
                        _ => {}
                    }
                }
            }
        }
        let total_lookups = hits + semantic_hits + misses;
        let hit_rate_pct = if total_lookups > 0 {
            (((hits + semantic_hits) as f64 / total_lookups as f64) * 1000.0).round() / 10.0
        } else {
            0.0
        };
        let mut by_tool: Vec<serde_json::Value> = Vec::new();
        if let Ok(mut stmt) = conn.prepare(
            "SELECT tool,
                    SUM(CASE WHEN olay = 'hit' THEN 1 ELSE 0 END) AS hits,
                    SUM(CASE WHEN olay = 'semantic_hit' THEN 1 ELSE 0 END) AS sem_hits,
                    SUM(CASE WHEN olay = 'miss' THEN 1 ELSE 0 END) AS misses,
                    SUM(CASE WHEN olay = 'yaz' THEN 1 ELSE 0 END) AS writes
             FROM onbellek_istatistik
             GROUP BY tool
             ORDER BY (hits + sem_hits + misses) DESC
             LIMIT 15",
        ) {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok(serde_json::json!({
                    "tool": r.get::<_, String>(0)?,
                    "hits": r.get::<_, i64>(1)?,
                    "semantic_hits": r.get::<_, i64>(2)?,
                    "misses": r.get::<_, i64>(3)?,
                    "writes": r.get::<_, i64>(4)?
                }))
            }) {
                for item in rows.flatten() {
                    by_tool.push(item);
                }
            }
        }
        serde_json::json!({
            "entries": entries,
            "hits": hits,
            "semantic_hits": semantic_hits,
            "misses": misses,
            "writes": writes,
            "hit_rate_pct": hit_rate_pct,
            "by_tool": by_tool
        })
    }

    pub fn prune_expired(db_path: &Path, max_age_secs: f64) -> Result<usize, String> {
        if !db_path.exists() {
            return Ok(0);
        }
        let conn = open_cache_db(db_path)?;
        let cutoff = now_secs() - max_age_secs;
        conn.execute("DELETE FROM tool_onbellek WHERE zaman < ?1", params![cutoff])
            .map_err(|e| e.to_string())
    }

    pub fn clear_all(db_path: &Path) -> Result<usize, String> {
        if !db_path.exists() {
            return Ok(0);
        }
        let conn = open_cache_db(db_path)?;
        conn.execute("DELETE FROM tool_onbellek", [])
            .map_err(|e| e.to_string())
    }
}


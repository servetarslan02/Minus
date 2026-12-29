pub mod tool_cache {
    use crate::bridge;
    use rusqlite::{params, Connection, OpenFlags};
    use std::path::Path;
    use std::sync::{Mutex, OnceLock};
    use std::time::{SystemTime, UNIX_EPOCH};

    /// Tek bir önbellek değeri için maksimum boyut (512 KB; üstü diski şişirmemek için önbelleğe alınmaz).
    pub const MAX_CACHE_VALUE_BYTES: usize = 512 * 1024;
    /// `tool_onbellek` tablosunda tutulacak azami kayıt sayısı (en eski kayıtlar otomatik budanır).
    pub const MAX_CACHE_ENTRIES: i64 = 1000;
    /// `onbellek_istatistik` tablosunda tutulacak azami satır sayısı (süresiz büyümeyi önler).
    pub const MAX_STAT_ROWS: i64 = 10_000;

    static CACHE_WRITE_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

    fn cache_lock() -> &'static Mutex<()> {
        CACHE_WRITE_LOCK.get_or_init(|| Mutex::new(()))
    }

    fn now_secs() -> f64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.0)
    }

    fn ensure_schema_locked(conn: &Connection) -> Result<(), String> {
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA busy_timeout = 5000;
             CREATE TABLE IF NOT EXISTS tool_onbellek (
                 anahtar TEXT PRIMARY KEY,
                 tool TEXT NOT NULL DEFAULT '',
                 sonuc TEXT NOT NULL,
                 zaman REAL NOT NULL,
                 sorgu TEXT NOT NULL DEFAULT '',
                 ns TEXT NOT NULL DEFAULT ''
             );
             CREATE INDEX IF NOT EXISTS idx_tool_onbellek_tool_zaman ON tool_onbellek(tool, zaman DESC);
             CREATE INDEX IF NOT EXISTS idx_tool_onbellek_ns ON tool_onbellek(ns);
             CREATE TABLE IF NOT EXISTS onbellek_istatistik (
                 id INTEGER PRIMARY KEY AUTOINCREMENT,
                 zaman REAL NOT NULL,
                 tool TEXT NOT NULL,
                 olay TEXT NOT NULL
             );
             CREATE INDEX IF NOT EXISTS idx_onbellek_istatistik_zaman ON onbellek_istatistik(zaman);",
        )
        .map_err(|e| e.to_string())
    }

    /// Tüm yazma işlemlerini tek `CACHE_WRITE_LOCK` altında seri ve `SQLITE_BUSY`-güvenli yürütür.
    fn with_cache_write<T, F>(db_path: &Path, f: F) -> Result<T, String>
    where
        F: FnOnce(&Connection) -> Result<T, String>,
    {
        let _g = cache_lock().lock().unwrap_or_else(|e| e.into_inner());
        if let Some(parent) = db_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let conn = Connection::open(db_path).map_err(|e| e.to_string())?;
        ensure_schema_locked(&conn)?;
        f(&conn)
    }

    /// Salt-okunur bağlantı: yazma kilidi almaz, DDL çalıştırmaz, DB yoksa erken `None` döner.
    fn open_cache_ro(db_path: &Path) -> Option<Connection> {
        if !db_path.exists() {
            return None;
        }
        let conn = match Connection::open_with_flags(
            db_path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        ) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("[minus-tool-cache] salt-okunur açma hatası: {e}");
                return None;
            }
        };
        let _ = conn.busy_timeout(std::time::Duration::from_millis(3000));
        Some(conn)
    }

    /// Geriye dönük uyumluluk için korunur (şemayı kurup bağlantıyı döner).
    pub fn open_cache_db(db_path: &Path) -> Result<Connection, String> {
        let _g = cache_lock().lock().unwrap_or_else(|e| e.into_inner());
        if let Some(parent) = db_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let conn = Connection::open(db_path).map_err(|e| e.to_string())?;
        ensure_schema_locked(&conn)?;
        Ok(conn)
    }

    fn record_stat_locked(conn: &Connection, tool: &str, event: &str) {
        let now = now_secs();
        let _ = conn.execute(
            "INSERT INTO onbellek_istatistik(zaman, tool, olay) VALUES (?1, ?2, ?3)",
            params![now, tool, event],
        );
        // Periyodik istatistik tavan budaması (her 64 kayıtta bir)
        static STAT_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        if STAT_SEQ
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            .is_multiple_of(64)
        {
            let _ = conn.execute(
                "DELETE FROM onbellek_istatistik WHERE id NOT IN (
                    SELECT id FROM onbellek_istatistik ORDER BY id DESC LIMIT ?1
                )",
                params![MAX_STAT_ROWS],
            );
        }
    }

    pub fn record_stat(conn: &Connection, tool: &str, event: &str) {
        let _g = cache_lock().lock().unwrap_or_else(|e| e.into_inner());
        record_stat_locked(conn, tool, event);
    }

    fn record_stat_path(db_path: &Path, tool: &str, event: &str) {
        let _ = with_cache_write(db_path, |conn| {
            record_stat_locked(conn, tool, event);
            Ok(())
        });
    }

    pub fn put_cached(
        db_path: &Path,
        key: &str,
        tool: &str,
        ns: &str,
        query: &str,
        result: &str,
    ) -> Result<(), String> {
        if key.trim().is_empty() || result.len() > MAX_CACHE_VALUE_BYTES {
            return Ok(());
        }
        with_cache_write(db_path, |conn| {
            conn.execute(
                "INSERT OR REPLACE INTO tool_onbellek(anahtar, tool, sonuc, zaman, sorgu, ns)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![key, tool, result, now_secs(), query, ns],
            )
            .map_err(|e| e.to_string())?;
            let count: i64 = conn
                .query_row("SELECT COUNT(*) FROM tool_onbellek", [], |r| r.get(0))
                .unwrap_or(0);
            if count > MAX_CACHE_ENTRIES {
                let _ = conn.execute(
                    "DELETE FROM tool_onbellek WHERE anahtar NOT IN (
                        SELECT anahtar FROM tool_onbellek ORDER BY zaman DESC LIMIT ?1
                    )",
                    params![MAX_CACHE_ENTRIES],
                );
            }
            record_stat_locked(conn, tool, "yaz");
            Ok(())
        })
    }

    fn get_exact_ro(db_path: &Path, key: &str, ttl_secs: f64) -> Option<String> {
        if !ttl_secs.is_finite() || ttl_secs <= 0.0 || key.trim().is_empty() {
            return None;
        }
        let conn = open_cache_ro(db_path)?;
        let min_time = now_secs() - ttl_secs;
        conn.query_row(
            "SELECT sonuc FROM tool_onbellek WHERE anahtar = ?1 AND zaman > ?2",
            params![key, min_time],
            |r| r.get(0),
        )
        .ok()
    }

    fn get_semantic_ro(
        db_path: &Path,
        tool: &str,
        ns_filter: Option<&str>,
        query: &str,
        ttl_secs: f64,
    ) -> Option<String> {
        if !ttl_secs.is_finite() || ttl_secs <= 0.0 || query.trim().is_empty() {
            return None;
        }
        let conn = open_cache_ro(db_path)?;
        let min_time = now_secs() - ttl_secs;
        let mut best: Option<(f64, String)> = None;
        if let Some(ns) = ns_filter.filter(|s| !s.is_empty()) {
            let mut stmt = conn
                .prepare(
                    "SELECT sorgu, sonuc FROM tool_onbellek
                     WHERE tool = ?1 AND ns = ?2 AND zaman > ?3
                     ORDER BY zaman DESC LIMIT 50",
                )
                .ok()?;
            let rows = stmt
                .query_map(params![tool, ns, min_time], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
                })
                .ok()?;
            for row in rows.flatten() {
                let sim = bridge::semantic_token_similarity(query, &row.0);
                if sim >= bridge::SEMANTIC_CACHE_THRESHOLD
                    && best.as_ref().map(|b| sim > b.0).unwrap_or(true)
                {
                    best = Some((sim, row.1));
                }
            }
        } else {
            let mut stmt = conn
                .prepare(
                    "SELECT sorgu, sonuc FROM tool_onbellek
                     WHERE tool = ?1 AND zaman > ?2
                     ORDER BY zaman DESC LIMIT 50",
                )
                .ok()?;
            let rows = stmt
                .query_map(params![tool, min_time], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
                })
                .ok()?;
            for row in rows.flatten() {
                let sim = bridge::semantic_token_similarity(query, &row.0);
                if sim >= bridge::SEMANTIC_CACHE_THRESHOLD
                    && best.as_ref().map(|b| sim > b.0).unwrap_or(true)
                {
                    best = Some((sim, row.1));
                }
            }
        }
        best.map(|b| b.1)
    }

    /// Birleşik L1 (tam anahtar) + opsiyonel `ns`-kapsamlı L2 (semantik) önbellek araması.
    /// Her çağrı için istatistiğe yalnızca TEK bir olay (`hit` | `semantic_hit` | `miss`) kaydeder (çift sayımı önler).
    pub fn lookup_cached(
        db_path: &Path,
        key: &str,
        tool: &str,
        ns: Option<&str>,
        semantic_query: Option<&str>,
        ttl_secs: f64,
    ) -> Option<String> {
        if !ttl_secs.is_finite() || ttl_secs <= 0.0 {
            return None;
        }
        if let Some(exact) = get_exact_ro(db_path, key, ttl_secs) {
            record_stat_path(db_path, tool, "hit");
            return Some(exact);
        }
        if let Some(q) = semantic_query.map(str::trim).filter(|s| !s.is_empty())
            && let Some(sem) = get_semantic_ro(db_path, tool, ns, q, ttl_secs)
        {
            record_stat_path(db_path, tool, "semantic_hit");
            return Some(sem);
        }
        if db_path.exists() {
            record_stat_path(db_path, tool, "miss");
        }
        None
    }

    pub fn get_cached(db_path: &Path, key: &str, tool: &str, ttl_secs: f64) -> Option<String> {
        lookup_cached(db_path, key, tool, None, None, ttl_secs)
    }

    /// Semantik L2 önbellek: tam eşleşme kaçarsa aynı araçta token Jaccard >= 0.40 olan taze kaydı döner.
    pub fn get_semantic_cached(
        db_path: &Path,
        tool: &str,
        query: &str,
        ttl_secs: f64,
    ) -> Option<String> {
        if !ttl_secs.is_finite() || ttl_secs <= 0.0 || query.trim().is_empty() {
            return None;
        }
        let out = get_semantic_ro(db_path, tool, None, query, ttl_secs);
        if db_path.exists() {
            record_stat_path(db_path, tool, if out.is_some() { "semantic_hit" } else { "miss" });
        }
        out
    }

    pub fn invalidate_ns(db_path: &Path, ns: &str) -> Result<usize, String> {
        if !db_path.exists() {
            return Ok(0);
        }
        with_cache_write(db_path, |conn| {
            conn.execute("DELETE FROM tool_onbellek WHERE ns = ?1", params![ns])
                .map_err(|e| e.to_string())
        })
    }

    /// Salt-okunur güvenli inceleme shell komutlarını ayırt eder (yalnızca önbellek için).
    /// Hassas dosya (`.env`, `secret`, `token`, `credential`, `password`, `id_rsa`) okuyan komutları
    /// önbelleğe plaintext yazmamak için reddeder.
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
            // Hassas sır/kimlik dosyaları önbellek DB'sine plaintext kaydedilmesin
            ".env",
            "secret",
            "token",
            "credential",
            "password",
            "id_rsa",
            "id_ed25519",
            "api_key",
            "apikey",
            "cloud-providers.json",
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
        let empty = || {
            serde_json::json!({
                "entries": 0,
                "stat_rows": 0,
                "db_size_bytes": 0,
                "hits": 0,
                "semantic_hits": 0,
                "misses": 0,
                "writes": 0,
                "hit_rate_pct": 0.0,
                "by_tool": []
            })
        };
        let Some(conn) = open_cache_ro(db_path) else {
            return empty();
        };
        let db_size_bytes = std::fs::metadata(db_path).map(|m| m.len()).unwrap_or(0);
        let entries: i64 = conn
            .query_row("SELECT COUNT(*) FROM tool_onbellek", [], |r| r.get(0))
            .unwrap_or(0);
        let stat_rows: i64 = conn
            .query_row("SELECT COUNT(*) FROM onbellek_istatistik", [], |r| r.get(0))
            .unwrap_or(0);
        let mut hits: i64 = 0;
        let mut semantic_hits: i64 = 0;
        let mut misses: i64 = 0;
        let mut writes: i64 = 0;
        if let Ok(mut stmt) = conn.prepare(
            "SELECT olay, COUNT(*) FROM onbellek_istatistik GROUP BY olay",
        ) && let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
        {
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
        ) && let Ok(rows) = stmt.query_map([], |r| {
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
        serde_json::json!({
            "entries": entries,
            "stat_rows": stat_rows,
            "db_size_bytes": db_size_bytes,
            "hits": hits,
            "semantic_hits": semantic_hits,
            "misses": misses,
            "writes": writes,
            "hit_rate_pct": hit_rate_pct,
            "by_tool": by_tool
        })
    }

    pub fn prune_expired(db_path: &Path, max_age_secs: f64) -> Result<usize, String> {
        if !db_path.exists() || !max_age_secs.is_finite() {
            return Ok(0);
        }
        with_cache_write(db_path, |conn| {
            let now = now_secs();
            let cutoff = now - max_age_secs;
            let removed = conn
                .execute("DELETE FROM tool_onbellek WHERE zaman < ?1", params![cutoff])
                .map_err(|e| e.to_string())?;
            let stat_cutoff = now - (30.0 * 86_400.0);
            let _ = conn.execute(
                "DELETE FROM onbellek_istatistik WHERE zaman < ?1",
                params![stat_cutoff],
            );
            Ok(removed)
        })
    }

    pub fn clear_all(db_path: &Path) -> Result<usize, String> {
        if !db_path.exists() {
            return Ok(0);
        }
        with_cache_write(db_path, |conn| {
            let removed = conn
                .execute("DELETE FROM tool_onbellek", [])
                .map_err(|e| e.to_string())?;
            let _ = conn.execute("DELETE FROM onbellek_istatistik", []);
            Ok(removed)
        })
    }
}

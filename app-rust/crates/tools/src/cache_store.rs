pub mod tool_cache {
    use crate::bridge;
    use rusqlite::{params, Connection, OpenFlags};
    use std::collections::HashMap;
    use std::path::{Path, PathBuf};
    use std::sync::{
        atomic::{AtomicU64, Ordering},
        Mutex, OnceLock,
    };
    use std::time::{SystemTime, UNIX_EPOCH};

    /// Tek bir önbellek değeri için maksimum boyut (512 KB; üstü diski şişirmemek için önbelleğe alınmaz).
    pub const MAX_CACHE_VALUE_BYTES: usize = 512 * 1024;
    /// `tool_onbellek` tablosunda tutulacak azami kayıt sayısı (en eski kayıtlar otomatik budanır).
    pub const MAX_CACHE_ENTRIES: i64 = 1000;
    /// `onbellek_istatistik` tablosunda tutulacak azami satır sayısı (süresiz büyümeyi önler).
    pub const MAX_STAT_ROWS: i64 = 10_000;
    /// Bellek içi istatistik tamponu eşiği (her okumada RW bağlantı açmayı ve yazma büyütmesini engeller).
    pub const STAT_FLUSH_BATCH_SIZE: usize = 32;

    type PendingStatEntry = (f64, String, String);

    static CACHE_WRITE_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    static PENDING_STATS: OnceLock<Mutex<HashMap<PathBuf, Vec<PendingStatEntry>>>> = OnceLock::new();
    static STAT_SEQ: AtomicU64 = AtomicU64::new(0);

    fn cache_lock() -> &'static Mutex<()> {
        CACHE_WRITE_LOCK.get_or_init(|| Mutex::new(()))
    }

    fn pending_stats_map() -> &'static Mutex<HashMap<PathBuf, Vec<PendingStatEntry>>> {
        PENDING_STATS.get_or_init(|| Mutex::new(HashMap::new()))
    }

    #[cfg(test)]
    pub(crate) fn pending_stat_count(db_path: &Path) -> usize {
        pending_stats_map()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(db_path)
            .map(|v| v.len())
            .unwrap_or(0)
    }

    fn drain_pending_stats(db_path: &Path) -> Vec<PendingStatEntry> {
        pending_stats_map()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(db_path)
            .unwrap_or_default()
    }

    fn discard_pending_stats(db_path: &Path) {
        pending_stats_map()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(db_path);
    }

    fn now_secs() -> f64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.0)
    }

    static INITIALIZED_CACHE_DBS: OnceLock<Mutex<std::collections::HashSet<PathBuf>>> =
        OnceLock::new();

    fn init_cache_set() -> &'static Mutex<std::collections::HashSet<PathBuf>> {
        INITIALIZED_CACHE_DBS.get_or_init(|| Mutex::new(std::collections::HashSet::new()))
    }

    fn ensure_schema_locked(conn: &Connection, db_path: &Path) -> Result<(), String> {
        // busy_timeout MUTLAKA WAL ve DDL öncesinde ayarlanmalı
        conn.busy_timeout(std::time::Duration::from_millis(5000))
            .map_err(|e| e.to_string())?;
        let need_init = {
            let set = init_cache_set().lock().unwrap_or_else(|e| e.into_inner());
            let file_empty = std::fs::metadata(db_path).map(|m| m.len() == 0).unwrap_or(true);
            file_empty || !set.contains(db_path)
        };
        if !need_init {
            return Ok(());
        }
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             CREATE TABLE IF NOT EXISTS tool_onbellek (
                 anahtar TEXT PRIMARY KEY,
                 tool TEXT NOT NULL DEFAULT '',
                 sonuc TEXT NOT NULL,
                 zaman REAL NOT NULL,
                 sorgu TEXT NOT NULL DEFAULT '',
                 ns TEXT NOT NULL DEFAULT ''
             );
             CREATE INDEX IF NOT EXISTS idx_tool_onbellek_zaman ON tool_onbellek(zaman DESC);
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
        .map_err(|e| e.to_string())?;
        let mut set = init_cache_set().lock().unwrap_or_else(|e| e.into_inner());
        set.insert(db_path.to_path_buf());
        Ok(())
    }

    fn contains_private_key_block(s: &str) -> bool {
        s.contains("BEGIN PRIVATE KEY")
            || s.contains("BEGIN RSA PRIVATE KEY")
            || s.contains("BEGIN OPENSSH PRIVATE KEY")
            || s.contains("BEGIN EC PRIVATE KEY")
    }

    fn redact_cache_secrets(input: &str) -> String {
        let mut out = input.to_string();
        for prefix in ["sk-", "AIza", "ghp_", "jvs_", "AKIA", "Bearer "] {
            let mut search_from = 0usize;
            while let Some(rel) = out[search_from..].find(prefix) {
                let start = search_from + rel;
                let after = start + prefix.len();
                // "disk-kullanimi" içindeki "sk-" anahtar değildir; önbellekten dönen metni bozardı.
                if out[..start].ends_with(|c: char| c.is_alphanumeric() || c == '_' || c == '-') {
                    search_from = after;
                    continue;
                }
                let mut end = after;
                for ch in out[after..].chars() {
                    if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' || ch == '.' {
                        end += ch.len_utf8();
                    } else {
                        break;
                    }
                }
                if end > after + 3 {
                    let replacement = "[REDACTED]";
                    out.replace_range(start..end, replacement);
                    search_from = start + replacement.len();
                } else {
                    search_from = after;
                }
            }
        }
        out
    }

    #[test]
    fn only_real_keys_are_masked_in_cached_text() {
        let text = "disk-kullanimi.md ve task-runner-123 açıldı, ağsk-abcdef";
        assert_eq!(redact_cache_secrets(text), text);
        assert_eq!(redact_cache_secrets("anahtar=sk-abcdef123 \"AKIAABCDEF12\""), "anahtar=[REDACTED] \"[REDACTED]\"");
    }

    /// Tüm yazma işlemlerini tek `CACHE_WRITE_LOCK` altında seri ve `SQLITE_BUSY`-güvenli yürütür.
    fn with_cache_write<T, F>(db_path: &Path, f: F) -> Result<T, String>
    where
        F: FnOnce(&Connection) -> Result<T, String>,
    {
        let _g = cache_lock().lock().unwrap_or_else(|e| e.into_inner());
        if let Some(parent) = db_path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let conn = Connection::open(db_path).map_err(|e| e.to_string())?;
        ensure_schema_locked(&conn, db_path)?;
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

    /// İndeks dostu istatistik tavan budaması (`NOT IN` tam tarama yerine PK eşik silmesi).
    fn prune_stat_rows_locked(conn: &Connection) {
        let _ = conn.execute(
            "DELETE FROM onbellek_istatistik
             WHERE id <= COALESCE(
                 (SELECT id FROM onbellek_istatistik ORDER BY id DESC LIMIT 1 OFFSET ?1),
                 -1
             )",
            params![MAX_STAT_ROWS],
        );
    }

    /// İndeks dostu önbellek tavan budaması (`idx_tool_onbellek_zaman` + `rowid` ile tam sınır).
    fn prune_cache_entries_locked(conn: &Connection) {
        let _ = conn.execute(
            "DELETE FROM tool_onbellek
             WHERE rowid IN (
                 SELECT rowid FROM tool_onbellek
                 ORDER BY zaman DESC, rowid DESC
                 LIMIT -1 OFFSET ?1
             )",
            params![MAX_CACHE_ENTRIES],
        );
    }

    fn insert_stat_batch_locked(
        conn: &Connection,
        batch: &[PendingStatEntry],
    ) -> Result<usize, String> {
        if batch.is_empty() {
            return Ok(0);
        }
        let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
        {
            let mut stmt = tx
                .prepare_cached(
                    "INSERT INTO onbellek_istatistik(zaman, tool, olay) VALUES (?1, ?2, ?3)",
                )
                .map_err(|e| e.to_string())?;
            for (ts, tool, event) in batch {
                stmt.execute(params![ts, tool, event])
                    .map_err(|e| e.to_string())?;
            }
        }
        let prev = STAT_SEQ.fetch_add(batch.len() as u64, Ordering::Relaxed);
        if prev / 64 != (prev + batch.len() as u64) / 64 || batch.len() >= STAT_FLUSH_BATCH_SIZE {
            prune_stat_rows_locked(&tx);
        }
        tx.commit().map_err(|e| e.to_string())?;
        Ok(batch.len())
    }

    fn record_stat_locked(conn: &Connection, tool: &str, event: &str) {
        let entry = [(now_secs(), tool.to_string(), event.to_string())];
        let _ = insert_stat_batch_locked(conn, &entry);
    }

    pub fn record_stat(conn: &Connection, tool: &str, event: &str) {
        let _g = cache_lock().lock().unwrap_or_else(|e| e.into_inner());
        record_stat_locked(conn, tool, event);
    }

    /// Bellek içi tamponda biriken istatistikleri tek işlemde SQLite'a yazar.
    pub fn flush_stats(db_path: &Path) -> Result<usize, String> {
        let batch = drain_pending_stats(db_path);
        if batch.is_empty() {
            return Ok(0);
        }
        with_cache_write(db_path, |conn| insert_stat_batch_locked(conn, &batch))
    }

    fn record_stat_path(db_path: &Path, tool: &str, event: &str) {
        let maybe_batch = {
            let mut map = pending_stats_map()
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let should_flush = {
                let buf = map.entry(db_path.to_path_buf()).or_default();
                buf.push((now_secs(), tool.to_string(), event.to_string()));
                buf.len() >= STAT_FLUSH_BATCH_SIZE
            };
            if should_flush {
                map.remove(db_path)
            } else {
                None
            }
        };
        if let Some(batch) = maybe_batch {
            let _ = with_cache_write(db_path, |conn| insert_stat_batch_locked(conn, &batch));
        }
    }

    pub fn put_cached(
        db_path: &Path,
        key: &str,
        tool: &str,
        ns: &str,
        query: &str,
        result: &str,
    ) -> Result<(), String> {
        if key.trim().is_empty() {
            return Ok(());
        }
        if result.len() > MAX_CACHE_VALUE_BYTES {
            eprintln!(
                "[minus-tool-cache] oversize çıktı atlandı (tool={tool}, {} > {} bayt)",
                result.len(),
                MAX_CACHE_VALUE_BYTES
            );
            return Ok(());
        }
        if contains_private_key_block(result) {
            return Ok(());
        }
        let sanitized = redact_cache_secrets(result);
        let mut stat_batch = drain_pending_stats(db_path);
        stat_batch.push((now_secs(), tool.to_string(), "yaz".to_string()));
        with_cache_write(db_path, |conn| {
            conn.execute(
                "INSERT OR REPLACE INTO tool_onbellek(anahtar, tool, sonuc, zaman, sorgu, ns)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![key, tool, sanitized, now_secs(), query, ns],
            )
            .map_err(|e| e.to_string())?;
            let count: i64 = conn
                .query_row("SELECT COUNT(*) FROM tool_onbellek", [], |r| r.get(0))
                .unwrap_or(0);
            if count > MAX_CACHE_ENTRIES {
                prune_cache_entries_locked(conn);
            }
            let _ = insert_stat_batch_locked(conn, &stat_batch);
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

    const SEMANTIC_SCAN_LIMIT: i64 = 200;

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
        let ns = ns_filter.filter(|s| !s.is_empty());
        let mut stmt = conn
            .prepare(
                "SELECT sorgu, sonuc FROM tool_onbellek
                 WHERE tool = ?1 AND (?2 IS NULL OR ns = ?2) AND zaman > ?3
                 ORDER BY zaman DESC LIMIT ?4",
            )
            .ok()?;
        let rows = stmt
            .query_map(params![tool, ns, min_time, SEMANTIC_SCAN_LIMIT], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })
            .ok()?;
        let mut best: Option<(f64, String)> = None;
        for row in rows.flatten() {
            let sim = bridge::semantic_token_similarity(query, &row.0);
            if sim >= bridge::SEMANTIC_CACHE_THRESHOLD
                && best.as_ref().map(|b| sim > b.0).unwrap_or(true)
            {
                best = Some((sim, row.1));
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
            // Hassas sır/kimlik dosyaları ve git yazma/config bayrakları önbelleğe alınmasın
            ".env",
            ".pem",
            ".key",
            ".pfx",
            ".p12",
            ".aws",
            ".kube",
            ".npmrc",
            "auth.json",
            "embed-config.json",
            "--output",
            "-o ",
            "-c ",
            "--config",
            "--ext-diff",
            "--textconv",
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
        if db_path.exists() {
            let _ = flush_stats(db_path);
        }
        let Some(conn) = open_cache_ro(db_path) else {
            return empty();
        };
        let file_len = |p: &Path| std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
        let mut wal_os = db_path.as_os_str().to_os_string();
        wal_os.push("-wal");
        let mut shm_os = db_path.as_os_str().to_os_string();
        shm_os.push("-shm");
        let db_size_bytes =
            file_len(db_path) + file_len(Path::new(&wal_os)) + file_len(Path::new(&shm_os));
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
        if !db_path.exists() || !max_age_secs.is_finite() || max_age_secs < 0.0 {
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
        discard_pending_stats(db_path);
        if !db_path.exists() {
            return Ok(0);
        }
        with_cache_write(db_path, |conn| {
            let removed = conn
                .execute("DELETE FROM tool_onbellek", [])
                .map_err(|e| e.to_string())?;
            let _ = conn.execute("DELETE FROM onbellek_istatistik", []);
            let _ = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
            Ok(removed)
        })
    }
}

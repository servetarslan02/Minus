    use serde_json::{Map, Value};
    use std::fs::{self, OpenOptions};
    use std::io::Write;
    use std::path::Path;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::Mutex;

    pub const NOTIFY_THRESHOLD_SECS: f64 = 20.0;
    pub const LOG_ROTATE_MAX_BYTES: u64 = 10 * 1024 * 1024;
    static AUDIT_LOCK: Mutex<()> = Mutex::new(());

    fn is_strict_year_month(s: &str) -> bool {
        let b = s.as_bytes();
        if b.len() != 7 || b[4] != b'-' {
            return false;
        }
        if !b[0..4].iter().all(|c| c.is_ascii_digit()) {
            return false;
        }
        matches!(&s[5..7], "01" | "02" | "03" | "04" | "05" | "06" | "07" | "08" | "09" | "10" | "11" | "12")
    }

    fn redact_secret_tokens_in_str(input: &str) -> String {
        let mut out = input.to_string();
        for prefix in ["sk-", "AIza", "ghp_", "jvs_", "AKIA", "Bearer "] {
            let mut search_from = 0usize;
            while let Some(rel) = out[search_from..].find(prefix) {
                let start = search_from + rel;
                let after = start + prefix.len();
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

    fn is_sensitive_audit_key(key: &str) -> bool {
        matches!(
            key.to_ascii_lowercase().as_str(),
            "api_key"
                | "apikey"
                | "token"
                | "cf_api_token"
                | "password"
                | "passwd"
                | "secret"
                | "authorization"
                | "cookie"
                | "private_key"
        )
    }

    fn redact_audit_value(val: &Value) -> Value {
        match val {
            Value::Object(map) => {
                let mut out = Map::with_capacity(map.len());
                for (k, v) in map {
                    if is_sensitive_audit_key(k) {
                        out.insert(k.clone(), Value::String("[REDACTED]".to_string()));
                    } else {
                        out.insert(k.clone(), redact_audit_value(v));
                    }
                }
                Value::Object(out)
            }
            Value::Array(arr) => Value::Array(arr.iter().map(redact_audit_value).collect()),
            Value::String(s) => Value::String(redact_secret_tokens_in_str(s)),
            other => other.clone(),
        }
    }

    /// `denetim.ps1`: her araç çağrısını aylık `denetim-YYYY-MM.jsonl` dosyasına kilitli, symlink korumalı
    /// ve sırları maskelenmiş olarak ekler.
    pub fn append_audit_log(logs_dir: &Path, year_month: &str, entry: &Value) -> Result<(), String> {
        if !is_strict_year_month(year_month) {
            return Err("Geçersiz denetim dönemi adı (YYYY-MM beklenir)".to_string());
        }
        let _guard = AUDIT_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        if let Ok(meta) = fs::symlink_metadata(logs_dir)
            && meta.file_type().is_symlink()
        {
            return Err("Güvenlik engeli: log dizini sembolik bağ olamaz".to_string());
        }
        fs::create_dir_all(logs_dir).map_err(|e| e.to_string())?;
        let file_path = logs_dir.join(format!("denetim-{year_month}.jsonl"));
        if let Ok(meta) = fs::symlink_metadata(&file_path)
            && meta.file_type().is_symlink()
        {
            return Err("Güvenlik engeli: denetim log dosyası sembolik bağ olamaz".to_string());
        }
        let mut f = {
            #[cfg(windows)]
            {
                use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
                const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
                const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0000_0400;
                let file = OpenOptions::new()
                    .create(true)
                    .append(true)
                    .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
                    .open(&file_path)
                    .map_err(|e| e.to_string())?;
                let meta = file.metadata().map_err(|e| e.to_string())?;
                if (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0
                    || meta.file_type().is_symlink()
                {
                    return Err("Güvenlik engeli: denetim log dosyası reparse point olamaz".to_string());
                }
                file
            }
            #[cfg(not(windows))]
            {
                OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(&file_path)
                    .map_err(|e| e.to_string())?
            }
        };
        let sanitized = redact_audit_value(entry);
        let line = serde_json::to_string(&sanitized).map_err(|e| e.to_string())?;
        writeln!(f, "{line}").map_err(|e| e.to_string())
    }

    /// `log_bakim.ps1`: `max_bytes` üzerindeki `*.log` / `*.jsonl` dosyalarını (büyük/küçük harf duyarsız)
    /// mevcut `.1` yedeğini kaybetmeden atomik olarak döndürür.
    pub fn rotate_large_logs(logs_dir: &Path, max_bytes: u64) -> Vec<String> {
        static ROTATE_SEQ: AtomicU64 = AtomicU64::new(0);
        let mut rotated = Vec::new();
        let _guard = AUDIT_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(entries) = fs::read_dir(logs_dir) else {
            return rotated;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(sym_meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if sym_meta.file_type().is_symlink() || !sym_meta.is_file() {
                continue;
            }
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let low = name.to_ascii_lowercase();
            if !(low.ends_with(".log") || low.ends_with(".jsonl")) {
                continue;
            }
            let len = sym_meta.len();
            if len > max_bytes {
                let seq = ROTATE_SEQ.fetch_add(1, Ordering::Relaxed);
                let pid = std::process::id();
                let dst = logs_dir.join(format!("{name}.1"));
                let tmp_dst = logs_dir.join(format!("{name}.1.tmp.{pid}.{seq}"));
                let bak_dst = logs_dir.join(format!("{name}.1.bak.{pid}.{seq}"));
                let staged_ok = if fs::rename(&path, &tmp_dst).is_ok() {
                    true
                } else if fs::copy(&path, &tmp_dst).is_ok() {
                    if let Err(e) = OpenOptions::new().write(true).truncate(true).open(&path) {
                        eprintln!("[minus-audit] log sıfırlama hatası ({name}): {e}");
                        let _ = fs::remove_file(&tmp_dst);
                        false
                    } else {
                        true
                    }
                } else {
                    let _ = fs::remove_file(&tmp_dst);
                    false
                };
                if !staged_ok {
                    continue;
                }
                let had_bak = dst.exists() && fs::rename(&dst, &bak_dst).is_ok();
                match fs::rename(&tmp_dst, &dst) {
                    Ok(()) => {
                        if had_bak {
                            let _ = fs::remove_file(&bak_dst);
                        }
                        rotated.push(name.to_string());
                    }
                    Err(e) => {
                        eprintln!("[minus-audit] log rotasyon hatası ({name}): {e}");
                        if had_bak {
                            let _ = fs::rename(&bak_dst, &dst);
                        }
                        let _ = fs::rename(&tmp_dst, &path);
                        let _ = fs::remove_file(&tmp_dst);
                    }
                }
            }
        }
        rotated
    }

    /// `bildirim.ps1`: uzun süren işler (>= 20 sn) için bildirim metnini hazırlar.
    pub fn format_completion_notice(elapsed_secs: f64, response_text: &str) -> Option<(String, String)> {
        if !elapsed_secs.is_finite() || elapsed_secs < NOTIFY_THRESHOLD_SECS {
            return None;
        }
        let title = if elapsed_secs >= 90.0 {
            format!("Jarvis bitirdi ({:.1} dk)", elapsed_secs / 60.0)
        } else {
            format!("Jarvis bitirdi ({:.0} sn)", elapsed_secs)
        };
        let clean: String = response_text
            .chars()
            .filter(|c| !matches!(c, '#' | '*' | '`' | '>' | '|'))
            .collect();
        let one_line = clean.split_whitespace().collect::<Vec<_>>().join(" ");
        let body = if one_line.is_empty() {
            "Is tamamlandi.".to_string()
        } else if one_line.chars().count() > 180 {
            format!("{}...", one_line.chars().take(177).collect::<String>())
        } else {
            one_line
        };
        Some((title, body))
    }

    /// `bicimle.ps1`: proje ayar dosyasına göre kullanılacak biçimlendiriciyi belirler.
    pub fn detect_formatter(file_path: &Path) -> Option<&'static str> {
        let ext = file_path.extension()?.to_str()?.to_lowercase();
        let is_py = matches!(ext.as_str(), "py" | "pyi");
        let is_web = matches!(
            ext.as_str(),
            "js" | "jsx" | "mjs" | "cjs" | "ts" | "tsx" | "json" | "css" | "html" | "md" | "yaml" | "yml"
        );
        if !is_py && !is_web {
            return None;
        }
        let mut dir = file_path.parent()?;
        loop {
            if is_py {
                if dir.join("ruff.toml").exists() || dir.join(".ruff.toml").exists() {
                    return Some("ruff");
                }
                let pyproject = dir.join("pyproject.toml");
                if pyproject.is_file()
                    && fs::read_to_string(&pyproject)
                        .map(|s| s.contains("[tool.ruff"))
                        .unwrap_or(false)
                {
                    return Some("ruff");
                }
            }
            if is_web
                && [
                    ".prettierrc",
                    ".prettierrc.json",
                    ".prettierrc.yml",
                    ".prettierrc.yaml",
                    ".prettierrc.js",
                    ".prettierrc.cjs",
                    ".prettierrc.mjs",
                    "prettier.config.js",
                    "prettier.config.cjs",
                    "prettier.config.mjs",
                ]
                .iter()
                .any(|cfg| dir.join(cfg).exists())
            {
                return Some("prettier");
            }
            if dir.join(".git").exists() {
                break;
            }
            dir = dir.parent()?;
        }
        None
    }

#[cfg(test)]
mod extra_migration_tests {
    use crate::{audit_and_maintenance, screen_capture, todos, tool_cache};
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_test_dir(tag: &str) -> std::path::PathBuf {
        let ns = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let p = std::env::temp_dir().join(format!("minus_tools_{tag}_{ns}"));
        let _ = std::fs::create_dir_all(&p);
        p
    }

    #[test]
    fn tool_cache_exact_and_semantic_and_invalidate() {
        let dir = temp_test_dir("cache");
        let db = dir.join("tool-onbellek.db");
        tool_cache::put_cached(
            &db,
            "k1",
            "web_search",
            "web",
            "rust cargo offline build",
            "ok-result",
        )
        .unwrap();
        assert_eq!(
            tool_cache::get_cached(&db, "k1", "web_search", 60.0),
            Some("ok-result".to_string())
        );
        assert_eq!(
            tool_cache::get_semantic_cached(&db, "web_search", "rust cargo build", 60.0),
            Some("ok-result".to_string())
        );
        let removed = tool_cache::invalidate_ns(&db, "web").unwrap();
        assert_eq!(removed, 1);
        assert_eq!(tool_cache::get_cached(&db, "k1", "web_search", 60.0), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn todos_roundtrip_and_update() {
        let dir = temp_test_dir("todos");
        let f = dir.join("todos.json");
        let added = todos::add_todo(&f, "Test rust gecisi").unwrap();
        assert_eq!(added["id"], serde_json::json!("todo_1"));
        assert!(todos::update_todo_status(&f, "todo_1", "bitti").unwrap());
        let list = todos::load_todos(&f);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0]["durum"], serde_json::json!("bitti"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn screen_capture_enforces_full_size_policy() {
        let out = screen_capture::enforce_screen_args(
            "ekran.Snapshot",
            &serde_json::json!({ "use_annotation": true }),
        );
        assert_eq!(out["use_annotation"], serde_json::json!(false));
        assert_eq!(out["max_width"], serde_json::json!(2560));
        assert_eq!(out["max_height"], serde_json::json!(1600));
        assert_eq!(out["user_control_lock"], serde_json::json!(false));
    }

    #[test]
    fn audit_and_maintenance_helpers() {
        let dir = temp_test_dir("maint");
        audit_and_maintenance::append_audit_log(
            &dir,
            "2026-12",
            &serde_json::json!({ "arac": "find_tool", "hata": false }),
        )
        .unwrap();
        assert!(dir.join("denetim-2026-12.jsonl").exists());

        let big_log = dir.join("test.log");
        std::fs::write(&big_log, vec![b'a'; 128]).unwrap();
        let rotated = audit_and_maintenance::rotate_large_logs(&dir, 64);
        assert_eq!(rotated, vec!["test.log".to_string()]);
        assert!(dir.join("test.log.1").exists());

        assert!(audit_and_maintenance::format_completion_notice(10.0, "hi").is_none());
        let (title, body) = audit_and_maintenance::format_completion_notice(95.0, "**Bitti**").unwrap();
        assert!(title.contains("dk"));
        assert_eq!(body, "Bitti");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tool_cache_readonly_shell_and_stats_prune_clear() {
        assert!(tool_cache::is_readonly_shell_command("git status"));
        assert!(tool_cache::is_readonly_shell_command("Get-ChildItem src"));
        assert!(tool_cache::is_readonly_shell_command("git log -n 5"));
        assert!(!tool_cache::is_readonly_shell_command("git status > a.txt"));
        assert!(!tool_cache::is_readonly_shell_command("Remove-Item foo.txt"));
        assert!(!tool_cache::is_readonly_shell_command("git commit -m x"));
        assert!(!tool_cache::is_readonly_shell_command("dir | Out-File x.txt"));
        assert!(!tool_cache::is_readonly_shell_command(""));

        let dir = temp_test_dir("cache_stats");
        let db = dir.join("tool-onbellek.db");
        tool_cache::put_cached(&db, "k1", "read_file", "agent_fs", "foo.rs", "icerik").unwrap();
        assert_eq!(
            tool_cache::get_cached(&db, "k1", "read_file", 60.0),
            Some("icerik".to_string())
        );
        assert_eq!(tool_cache::get_cached(&db, "missing", "read_file", 60.0), None);
        let st = tool_cache::stats(&db);
        assert_eq!(st["entries"], serde_json::json!(1));
        assert_eq!(st["hits"], serde_json::json!(1));
        assert_eq!(st["misses"], serde_json::json!(1));
        assert_eq!(st["writes"], serde_json::json!(1));
        assert_eq!(st["hit_rate_pct"], serde_json::json!(50.0));
        assert_eq!(tool_cache::prune_expired(&db, -1.0).unwrap(), 0);
        assert_eq!(tool_cache::stats(&db)["entries"], serde_json::json!(1));

        tool_cache::put_cached(&db, "k2", "web_search", "agent_web", "rust", "sonuc").unwrap();
        assert_eq!(tool_cache::clear_all(&db).unwrap(), 2);
        assert_eq!(tool_cache::stats(&db)["entries"], serde_json::json!(0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn p1_13_append_audit_log_validates_yyyy_mm_redacts_secrets_and_handles_concurrency() {
        let dir = temp_test_dir("p1_13_audit");
        assert!(audit_and_maintenance::append_audit_log(&dir, "2026-13", &serde_json::json!({})).is_err());
        assert!(audit_and_maintenance::append_audit_log(&dir, "2026_12", &serde_json::json!({})).is_err());
        assert!(audit_and_maintenance::append_audit_log(&dir, "../2026-12", &serde_json::json!({})).is_err());

        audit_and_maintenance::append_audit_log(
            &dir,
            "2026-12",
            &serde_json::json!({
                "api_key": "REAL_KEY",
                "nested": { "password": "PW!", "note": "Bearer eyJhbGciOiJIUzI1NiJ9.secret sk-1234567890abcdef" }
            }),
        )
        .unwrap();
        let raw = std::fs::read_to_string(dir.join("denetim-2026-12.jsonl")).unwrap();
        assert!(!raw.contains("REAL_KEY"));
        assert!(!raw.contains("PW!"));
        assert!(!raw.contains("sk-1234567890abcdef"));
        assert!(!raw.contains("eyJhbGciOiJIUzI1NiJ9"));
        assert!(raw.contains("[REDACTED]"));

        // Çok iş parçacıklı ekleme testi
        let mut hs = Vec::new();
        for i in 0..8 {
            let d = dir.clone();
            hs.push(std::thread::spawn(move || {
                for j in 0..10 {
                    audit_and_maintenance::append_audit_log(
                        &d,
                        "2026-11",
                        &serde_json::json!({ "t": i, "j": j }),
                    )
                    .unwrap();
                }
            }));
        }
        for h in hs {
            h.join().unwrap();
        }
        let lines = std::fs::read_to_string(dir.join("denetim-2026-11.jsonl"))
            .unwrap()
            .lines()
            .count();
        assert_eq!(lines, 80);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn p1_14_rotate_large_logs_case_insensitive_and_preserves_backup_atomically() {
        let dir = temp_test_dir("p1_14_rotate");
        let upper_log = dir.join("SERVER.LOG");
        std::fs::write(&upper_log, vec![b'B'; 128]).unwrap();
        let prev_bak = dir.join("SERVER.LOG.1");
        std::fs::write(&prev_bak, b"OLD").unwrap();
        let rotated = audit_and_maintenance::rotate_large_logs(&dir, 64);
        assert_eq!(rotated, vec!["SERVER.LOG".to_string()]);
        assert_eq!(std::fs::read(&prev_bak).unwrap().len(), 128);
        let leftovers: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter(|e| {
                let n = e.file_name().to_string_lossy().into_owned();
                n.contains(".tmp.") || n.contains(".bak.")
            })
            .collect();
        assert!(leftovers.is_empty(), "Geçici rotasyon dosyaları temizlenmeli");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn p1_15_corrupt_todos_json_is_backed_up_and_never_silently_overwritten() {
        let dir = temp_test_dir("p1_15_todos");
        let f = dir.join("todos.json");
        std::fs::write(&f, "{ bozuk json").unwrap();
        assert!(todos::add_todo(&f, "yeni").is_err());
        assert!(todos::create_todos_batch(&f, &[("yeni".to_string(), "bekliyor".to_string())], false).is_err());
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "{ bozuk json");
        let has_backup = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .any(|e| e.file_name().to_string_lossy().contains(".corrupt."));
        assert!(has_backup, "Bozuk todos.json için .corrupt.* yedeği oluşturulmalı");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn p1_16_17_18_cache_store_blocks_git_output_redacts_secrets_and_ignores_negative_prune() {
        assert!(!tool_cache::is_readonly_shell_command("git diff --output=evil.txt"));
        assert!(!tool_cache::is_readonly_shell_command("git log -c core.pager=calc"));
        assert!(!tool_cache::is_readonly_shell_command("git diff --ext-diff"));
        assert!(!tool_cache::is_readonly_shell_command("rg foo .aws/credentials"));
        assert!(!tool_cache::is_readonly_shell_command("cat server.pem"));
        assert!(!tool_cache::is_readonly_shell_command("type auth.json"));

        let dir = temp_test_dir("p1_16_cache");
        let db = dir.join("tool-onbellek.db");
        tool_cache::put_cached(
            &db,
            "pem_key",
            "read_file",
            "ns",
            "q",
            "-----BEGIN PRIVATE KEY-----\nSECRET\n-----END PRIVATE KEY-----",
        )
        .unwrap();
        assert_eq!(tool_cache::get_cached(&db, "pem_key", "read_file", 60.0), None);

        tool_cache::put_cached(
            &db,
            "tok_key",
            "web_search",
            "ns",
            "q2",
            "token sk-1234567890abcdef ok",
        )
        .unwrap();
        let got = tool_cache::get_cached(&db, "tok_key", "web_search", 60.0).unwrap();
        assert!(!got.contains("sk-1234567890abcdef"));
        assert!(got.contains("[REDACTED]"));

        assert_eq!(tool_cache::prune_expired(&db, -10.0).unwrap(), 0);
        assert_eq!(tool_cache::stats(&db)["entries"], serde_json::json!(1));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn p1_19_20_web_search_http_status_zero_limit_and_clamp() {
        let html = r#"<a class="result__a" href="https://example.com">Ornek</a><a class="result__snippet">ozet</a>"#;
        assert!(crate::web_search::parse_ddg_html(html, 0).is_empty());
        assert!(crate::web_search::parse_curl_http_response("body\n__MINUS_HTTP_STATUS__:429").is_err());
        assert!(crate::web_search::parse_curl_http_response("body\n__MINUS_HTTP_STATUS__:403").is_err());
        assert!(crate::web_search::parse_curl_http_response("body\n__MINUS_HTTP_STATUS__:500").is_err());
        let (body, code) =
            crate::web_search::parse_curl_http_response("ok body\n__MINUS_HTTP_STATUS__:200").unwrap();
        assert_eq!(body, "ok body");
        assert_eq!(code, 200);
        assert_eq!(crate::builtin_dispatch::clamp_web_search_max_results(0), 1);
        assert_eq!(crate::builtin_dispatch::clamp_web_search_max_results(99999), 20);
        assert_eq!(crate::builtin_dispatch::clamp_web_search_max_results(7), 7);
    }
}
    use serde_json::Value;
    use std::fs::{self, OpenOptions};
    use std::io::Write;
    use std::path::Path;

    pub const NOTIFY_THRESHOLD_SECS: f64 = 20.0;
    pub const LOG_ROTATE_MAX_BYTES: u64 = 10 * 1024 * 1024;

    /// `denetim.ps1`: her araç çağrısını aylık `denetim-YYYY-MM.jsonl` dosyasına ekler.
    pub fn append_audit_log(logs_dir: &Path, year_month: &str, entry: &Value) -> Result<(), String> {
        if year_month.is_empty()
            || !year_month
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        {
            return Err("Geçersiz denetim dönemi adı".to_string());
        }
        let _ = fs::create_dir_all(logs_dir);
        let file_path = logs_dir.join(format!("denetim-{year_month}.jsonl"));
        let mut f = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&file_path)
            .map_err(|e| e.to_string())?;
        let line = serde_json::to_string(entry).map_err(|e| e.to_string())?;
        writeln!(f, "{line}").map_err(|e| e.to_string())
    }

    /// `log_bakim.ps1`: `max_bytes` üzerindeki `*.log` dosyalarını `*.log.1` olarak döndürür.
    pub fn rotate_large_logs(logs_dir: &Path, max_bytes: u64) -> Vec<String> {
        let mut rotated = Vec::new();
        let Ok(entries) = fs::read_dir(logs_dir) else {
            return rotated;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if !(name.ends_with(".log") || name.ends_with(".jsonl")) {
                continue;
            }
            let len = entry.metadata().map(|m| m.len()).unwrap_or(0);
            if len > max_bytes {
                let dst = logs_dir.join(format!("{name}.1"));
                let tmp_dst = logs_dir.join(format!("{name}.1.tmp"));
                let _ = fs::remove_file(&tmp_dst);
                // Önce geçici hedefe taşı; başarısız olursa (Windows açık dosya kilidi) mevcut .1 yedeğini silmeden kopyala+sıfırla dene.
                let rotated_ok = if fs::rename(&path, &tmp_dst).is_ok() {
                    let _ = fs::remove_file(&dst);
                    if fs::rename(&tmp_dst, &dst).is_ok() {
                        true
                    } else {
                        // Geri al
                        let _ = fs::rename(&tmp_dst, &path);
                        false
                    }
                } else if fs::copy(&path, &tmp_dst).is_ok() {
                    let _ = fs::remove_file(&dst);
                    if fs::rename(&tmp_dst, &dst).is_ok() {
                        let _ = OpenOptions::new().write(true).truncate(true).open(&path);
                        true
                    } else {
                        let _ = fs::remove_file(&tmp_dst);
                        false
                    }
                } else {
                    let _ = fs::remove_file(&tmp_dst);
                    false
                };
                if rotated_ok {
                    rotated.push(name.to_string());
                }
            }
        }
        rotated
    }

    /// `bildirim.ps1`: uzun süren işler (>= 20 sn) için bildirim metnini hazırlar.
    pub fn format_completion_notice(elapsed_secs: f64, response_text: &str) -> Option<(String, String)> {
        if elapsed_secs < NOTIFY_THRESHOLD_SECS {
            return None;
        }
        let title = if elapsed_secs >= 90.0 {
            format!("Jarvis bitirdi ({:.1} dk)", elapsed_secs / 60.0)
        } else {
            format!("Jarvis bitirdi ({:.0} sn)", elapsed_secs)
        };
        let clean: String = response_text
            .chars()
            .filter(|c| !matches!(c, '#' | '*' | '`' | '>' | '|' | '_'))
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
            if is_py && (dir.join("ruff.toml").exists() || dir.join(".ruff.toml").exists()) {
                return Some("ruff");
            }
            if is_web
                && (dir.join(".prettierrc").exists()
                    || dir.join(".prettierrc.json").exists()
                    || dir.join("prettier.config.js").exists())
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
            &serde_json::json!({ "arac": "arac_bul", "hata": false }),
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
        tool_cache::put_cached(&db, "k1", "dosya_oku", "agent_fs", "foo.rs", "icerik").unwrap();
        assert_eq!(
            tool_cache::get_cached(&db, "k1", "dosya_oku", 60.0),
            Some("icerik".to_string())
        );
        assert_eq!(tool_cache::get_cached(&db, "missing", "dosya_oku", 60.0), None);
        let st = tool_cache::stats(&db);
        assert_eq!(st["entries"], serde_json::json!(1));
        assert_eq!(st["hits"], serde_json::json!(1));
        assert_eq!(st["misses"], serde_json::json!(1));
        assert_eq!(st["writes"], serde_json::json!(1));
        assert_eq!(st["hit_rate_pct"], serde_json::json!(50.0));
        assert_eq!(tool_cache::prune_expired(&db, -1.0).unwrap(), 1);
        assert_eq!(tool_cache::stats(&db)["entries"], serde_json::json!(0));

        tool_cache::put_cached(&db, "k2", "web_search", "agent_web", "rust", "sonuc").unwrap();
        assert_eq!(tool_cache::clear_all(&db).unwrap(), 1);
        assert_eq!(tool_cache::stats(&db)["entries"], serde_json::json!(0));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
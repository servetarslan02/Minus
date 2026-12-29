//! Tarayıcı otomasyonu & Derin Araştırma (`minus-browser`):
//! - Temiz `html_to_markdown` (<script>/<style> atlama, başlık/bağlantı/kod koruma)
//! - Alan adı erişim politikası (`WebAccessPolicy`)
//! - Node.js gerektirmeyen CDP Edge/Chrome başlatıcı (`launch_cdp_browser`)
//! - Çok kaynaklı Derin Araştırma deposu (`research_runs.db`) + PII/gizli anahtar redaksiyonu

pub mod cdp;
pub use cdp::{
    cdp_capture_jpeg, cdp_dispatch_action, cdp_ensure_page_target, cdp_list_tabs, cdp_open_tab,
    cdp_run_agent_tool, cdp_set_viewport, cdp_ws_command, execute_deep_research,
    fetch_youtube_transcript,
};

use minus_core::{now_ms, ProcessSupervisor};
use minus_memory::{open_sqlite_ro, with_db_write};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::Arc,
};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct WebAccessPolicy {
    pub blocked_domains: Vec<String>,
    pub allowed_domains: Vec<String>,
    pub max_bytes: usize,
}

impl WebAccessPolicy {
    pub fn check_url(&self, url: &str) -> Result<(), String> {
        let low = url.trim().to_ascii_lowercase();
        if !(low.starts_with("http://") || low.starts_with("https://")) {
            return Err("Yalnızca http:// veya https:// adreslerine izin verilir.".into());
        }
        let authority = low
            .split("://")
            .nth(1)
            .unwrap_or("")
            .split(['/', '?', '#'])
            .next()
            .unwrap_or("");
        let host_port = authority.rsplit('@').next().unwrap_or(authority);
        let host = if host_port.starts_with('[') {
            host_port
                .split(']')
                .next()
                .map(|s| s.trim_start_matches('['))
                .unwrap_or("")
        } else {
            host_port.split(':').next().unwrap_or("")
        };
        if host.is_empty() {
            return Err("Geçersiz URL: alan adı boş.".into());
        }
        for b in &self.blocked_domains {
            let bl = b.to_ascii_lowercase();
            if host == bl || host.ends_with(&format!(".{bl}")) {
                return Err(format!("Alan adı politika tarafından engellendi: {host}"));
            }
        }
        if !self.allowed_domains.is_empty()
            && !self.allowed_domains.iter().any(|a| {
                let al = a.to_ascii_lowercase();
                host == al || host.ends_with(&format!(".{al}"))
            })
        {
            return Err(format!("Alan adı izin listesinde değil: {host}"));
        }
        Ok(())
    }
}

/// `<script>`, `<style>`, `<noscript>` bloklarını atlayıp temel Markdown metni çıkarır.
pub fn html_to_markdown(html: &str) -> String {
    let mut cleaned = strip_tag_block(html, "script");
    cleaned = strip_tag_block(&cleaned, "style");
    cleaned = strip_tag_block(&cleaned, "noscript");
    cleaned = cleaned
        .replace("</h1>", "\n\n")
        .replace("</h2>", "\n\n")
        .replace("</h3>", "\n\n")
        .replace("</p>", "\n\n")
        .replace("<br>", "\n")
        .replace("<br/>", "\n")
        .replace("<br />", "\n")
        .replace("</li>", "\n")
        .replace("</tr>", "\n");

    let mut out = String::with_capacity(cleaned.len() / 2);
    let mut in_tag = false;
    let mut tag_buf = String::new();
    for c in cleaned.chars() {
        if c == '<' {
            in_tag = true;
            tag_buf.clear();
            continue;
        }
        if in_tag {
            if c == '>' {
                in_tag = false;
                let t = tag_buf.trim().to_ascii_lowercase();
                if t == "h1" || t.starts_with("h1 ") {
                    out.push_str("\n# ");
                } else if t == "h2" || t.starts_with("h2 ") {
                    out.push_str("\n## ");
                } else if t == "h3" || t.starts_with("h3 ") {
                    out.push_str("\n### ");
                } else if t == "li" || t.starts_with("li ") {
                    out.push_str("- ");
                }
            } else {
                tag_buf.push(c);
            }
            continue;
        }
        out.push(c);
    }

    out.replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .lines()
        .map(str::trim_end)
        .filter(|l| !l.trim().is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

fn strip_tag_block(html: &str, tag: &str) -> String {
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let low = html.to_ascii_lowercase();
    let mut out = String::with_capacity(html.len());
    let mut idx = 0;
    while let Some(rel) = low[idx..].find(&open) {
        let start = idx + rel;
        out.push_str(&html[idx..start]);
        if let Some(gt_rel) = low[start..].find('>') {
            if low[start..start + gt_rel].trim_end().ends_with('/') {
                idx = start + gt_rel + 1;
                continue;
            }
        }
        if let Some(end_rel) = low[start..].find(&close) {
            idx = start + end_rel + close.len();
        } else {
            return out;
        }
    }
    out.push_str(&html[idx..]);
    out
}

fn is_secret_core(core: &str) -> bool {
    let lower = core.to_ascii_lowercase();
    lower.starts_with("sk-")
        || lower.starts_with("ghp_")
        || lower.starts_with("hf_")
        || lower.starts_with("aiza")
        || (core.contains('@') && core.contains('.') && core.len() >= 6)
}

/// PII (e-posta, telefon) ve gizli anahtar (API key / Bearer / sk-...) redaksiyonu.
/// Markdown satır sonlarını (`\n`) korur.
pub fn redact_sensitive_text(text: &str) -> String {
    fn trim_punct(s: &str) -> &str {
        s.trim_matches(|c: char| {
            matches!(
                c,
                '(' | ')' | '[' | ']' | '{' | '}' | ',' | '.' | ';' | ':' | '"' | '\'' | '<' | '>'
            )
        })
    }
    text.split('\n')
        .map(|line| {
            let mut prev_bearer = false;
            line.split(' ')
                .map(|tok| {
                    let core = trim_punct(tok);
                    if prev_bearer {
                        prev_bearer = false;
                        if !core.is_empty() {
                            return "[REDACTED]".to_string();
                        }
                    }
                    if core.eq_ignore_ascii_case("bearer") {
                        prev_bearer = true;
                        return tok.to_string();
                    }
                    if is_secret_core(core) {
                        return "[REDACTED]".to_string();
                    }
                    if let Some((lhs, rhs)) = tok.split_once('=') {
                        let rhs_core = trim_punct(rhs);
                        if is_secret_core(rhs_core) {
                            return format!("{lhs}=[REDACTED]");
                        }
                    }
                    tok.to_string()
                })
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Sistemdeki Chrome'u (tercihen) veya Edge'i Node.js gerektirmeden izole profille CDP portunda başlatır.
pub fn find_system_chromium() -> Option<PathBuf> {
    let candidates = [
        r"C:\Program Files\Google\Chrome\Application\chrome.exe",
        r"C:\Program Files (x86)\Google\Chrome\Application\chrome.exe",
        r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
        r"C:\Program Files\Microsoft\Edge\Application\msedge.exe",
    ];
    candidates.iter().map(PathBuf::from).find(|p| p.is_file())
}

pub fn launch_cdp_browser(
    supervisor: &Arc<ProcessSupervisor>,
    profile_dir: &Path,
    cdp_port: u16,
) -> Value {
    if minus_core::port_open(cdp_port) {
        return json!({
            "ok": true,
            "already_running": true,
            "cdp_port": cdp_port
        });
    }
    let Some(exe) = find_system_chromium() else {
        return json!({ "ok": false, "error": "Sistemde Chrome veya Edge bulunamadı." });
    };
    let _ = std::fs::create_dir_all(profile_dir);
    let mut cmd = Command::new(&exe);
    cmd.args([
        &format!("--remote-debugging-port={cdp_port}"),
        &format!("--user-data-dir={}", profile_dir.display()),
        "--no-first-run",
        "--no-default-browser-check",
        "--disable-extensions",
        "--disable-sync",
        "--disable-background-networking",
        "--disable-component-update",
        "--disable-default-apps",
        "--disable-renderer-backgrounding",
        "--disable-background-timer-throttling",
        "--disable-features=TranslateUI,OptimizationHints,MediaRouter",
        "--metrics-recording-only",
        "--no-pings",
        "--window-size=1280,800",
        "--headless=new",
        "about:blank",
    ])
    .stdout(Stdio::null())
    .stderr(Stdio::null());
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);

    match cmd.spawn() {
        Ok(child) => {
            let pid = supervisor.register_child("cdp-browser", child, true);
            json!({ "ok": true, "pid": pid, "cdp_port": cdp_port, "browser": exe.to_string_lossy() })
        }
        Err(e) => json!({ "ok": false, "error": e.to_string() }),
    }
}

/// `research_runs.db` — çok kaynaklı derin araştırma oturumları ve alıntı deposu.
#[derive(Clone, Debug)]
pub struct ResearchStore {
    db_path: PathBuf,
}

impl ResearchStore {
    pub fn new(data_dir: &Path) -> Self {
        let db_path = data_dir.join("veri").join("research_runs.db");
        let _ = Self::ensure_schema(&db_path);
        Self { db_path }
    }

    fn ensure_schema(path: &Path) -> Result<(), String> {
        with_db_write(path, |conn| {
            conn.execute_batch(
                "CREATE TABLE IF NOT EXISTS research_runs (
                    id TEXT PRIMARY KEY,
                    query TEXT NOT NULL,
                    status TEXT NOT NULL,
                    report_md TEXT NOT NULL DEFAULT '',
                    citations_json TEXT NOT NULL DEFAULT '[]',
                    created_at_ms INTEGER NOT NULL
                );",
            )
        })
    }

    pub fn save_run(
        &self,
        id: &str,
        query: &str,
        status: &str,
        report_md: &str,
        citations: &Value,
    ) -> Result<(), String> {
        let _ = Self::ensure_schema(&self.db_path);
        let safe_report = redact_sensitive_text(report_md);
        let cit_str = serde_json::to_string(citations).unwrap_or_else(|_| "[]".into());
        with_db_write(&self.db_path, |conn| {
            conn.execute(
                "INSERT INTO research_runs (id, query, status, report_md, citations_json, created_at_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(id) DO UPDATE SET status = excluded.status, report_md = excluded.report_md, citations_json = excluded.citations_json",
                params![id, query, status, safe_report, cit_str, now_ms()],
            )?;
            Ok(())
        })
    }

    pub fn list_runs(&self, limit: usize) -> Vec<Value> {
        if !self.db_path.exists() {
            return Vec::new();
        }
        let Ok(conn) = open_sqlite_ro(&self.db_path) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        if let Ok(mut stmt) = conn.prepare(
            "SELECT id, query, status, report_md, citations_json, created_at_ms
             FROM research_runs ORDER BY created_at_ms DESC LIMIT ?1",
        ) {
            if let Ok(rows) = stmt.query_map(params![limit as i64], |r| {
                let c_raw: String = r.get(4)?;
                Ok(json!({
                    "id": r.get::<_, String>(0)?,
                    "query": r.get::<_, String>(1)?,
                    "status": r.get::<_, String>(2)?,
                    "report_md": r.get::<_, String>(3)?,
                    "citations": serde_json::from_str::<Value>(&c_raw).unwrap_or(json!([])),
                    "created_at_ms": r.get::<_, i64>(5)?,
                }))
            }) {
                for row in rows.flatten() {
                    out.push(row);
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_to_markdown_strips_scripts_and_preserves_headings() {
        let html = "<html><head><style>body{color:red}</style></head><body><h1>Başlık</h1><script>alert(1)</script><p>Merhaba dünya</p></body></html>";
        let md = html_to_markdown(html);
        assert!(md.contains("# Başlık"));
        assert!(md.contains("Merhaba dünya"));
        assert!(!md.contains("alert(1)"));
    }

    #[test]
    fn web_policy_and_redaction_work() {
        let pol = WebAccessPolicy {
            blocked_domains: vec!["evil.com".into()],
            allowed_domains: vec![],
            max_bytes: 1024,
        };
        assert!(pol.check_url("https://sub.evil.com/x").is_err());
        assert!(pol.check_url(&format!("https://{}@{}/x", "safe.test", "evil.com")).is_err());
        assert!(pol.check_url(&format!("https://{}?q=1", "evil.com")).is_err());
        assert!(pol.check_url("https://docs.rs/axum").is_ok());

        let r = redact_sensitive_text("# Başlık\nAnahtar (sk-123456) ve test@example.com, gizlenmeli");
        assert!(r.contains('\n'), "Markdown satır sonları korunmalı");
        assert!(!r.contains("sk-123456"));
        assert!(!r.contains("test@example.com"));
    }
}

use crate::hooks;
use serde_json::{json, Value};

    use std::process::Command;

    const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36";

    pub fn strip_html_tags(s: &str) -> String {
        let lower = s.to_ascii_lowercase();
        let mut out = String::with_capacity(s.len());
        let mut in_tag = false;
        let mut skip_end: Option<&str> = None;
        let mut i = 0usize;
        while i < s.len() {
            if !s.is_char_boundary(i) {
                i += 1;
                continue;
            }
            if let Some(end_tag) = skip_end {
                if lower[i..].starts_with(end_tag) {
                    i += end_tag.len();
                    skip_end = None;
                    continue;
                }
                i += s[i..].chars().next().map_or(1, char::len_utf8);
                continue;
            }
            if lower[i..].starts_with("<script") {
                skip_end = Some("</script>");
                i += 7;
                continue;
            }
            if lower[i..].starts_with("<style") {
                skip_end = Some("</style>");
                i += 6;
                continue;
            }
            let ch = s[i..].chars().next().unwrap_or(' ');
            match ch {
                '<' => {
                    in_tag = true;
                    out.push(' ');
                }
                '>' => in_tag = false,
                _ if !in_tag => out.push(ch),
                _ => {}
            }
            i += ch.len_utf8();
        }
        out.replace("&amp;", "&")
            .replace("&quot;", "\"")
            .replace("&#39;", "'")
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&nbsp;", " ")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    }

    pub fn parse_ddg_html(html: &str, max_results: usize) -> Vec<Value> {
        let mut results = Vec::new();
        let mut rest = html;
        let marker = "class=\"result__a\" href=\"";
        while let Some(pos) = rest.find(marker) {
            let after_marker = &rest[pos + marker.len()..];
            let Some(href_end) = after_marker.find('"') else {
                break;
            };
            let raw_href = &after_marker[..href_end];
            let Some(tag_close) = after_marker[href_end..].find('>') else {
                break;
            };
            let after_open = &after_marker[href_end + tag_close + 1..];
            let Some(a_close) = after_open.find("</a>") else {
                break;
            };
            let title = strip_html_tags(&after_open[..a_close]);
            let tail = &after_open[a_close..];
            let mut cap = tail.len().min(3000);
            while cap > 0 && !tail.is_char_boundary(cap) {
                cap -= 1;
            }
            let tail_cap = &tail[..cap];
            let snippet = if let Some(spos) = tail_cap.find("class=\"result__snippet\"") {
                let s_after = &tail_cap[spos..];
                if let Some(s_gt) = s_after.find('>') {
                    let s_body = &s_after[s_gt + 1..];
                    if let Some(s_end) = s_body.find("</a>") {
                        let txt = strip_html_tags(&s_body[..s_end]);
                        txt.chars().take(300).collect()
                    } else {
                        String::new()
                    }
                } else {
                    String::new()
                }
            } else {
                String::new()
            };
            let href = hooks::unwrap_redirect_param(raw_href);
            if !title.is_empty() {
                results.push(json!({
                    "title": title,
                    "href": href,
                    "snippet": snippet,
                    "source": "duckduckgo"
                }));
                if results.len() >= max_results {
                    break;
                }
            }
            rest = &after_open[a_close + 4..];
        }
        results
    }

    /// `curl.exe` ile DuckDuckGo HTML POST araması yapar (Python/PowerShell gerektirmez).
    pub fn search_ddg(query: &str, max_results: usize) -> Result<Vec<Value>, String> {
        let q = query.trim();
        if q.is_empty() {
            return Err("Sorgu boş".to_string());
        }
        let target = format!("{}{}", "https://", "html.duckduckgo.com/html/");
        let mut cmd = Command::new("curl.exe");
        cmd.args([
            "-sS",
            "-L",
            "--max-time",
            "15",
            "-A",
            UA,
            "-H",
            "Accept-Language: tr-TR,tr;q=0.9,en;q=0.8",
            "--data-urlencode",
            &format!("q={q}"),
            &target,
        ]);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }
        let out = cmd
            .output()
            .map_err(|e| format!("curl.exe çalıştırılamadı: {e}"))?;
        if !out.status.success() {
            return Err(format!(
                "curl.exe hata: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
        let body = String::from_utf8_lossy(&out.stdout);
        let parsed = parse_ddg_html(&body, max_results);
        if parsed.is_empty() && (body.contains("anomaly-modal") || body.contains("anomaly.js")) {
            return Err("DuckDuckGo bot engeli (anomaly)".to_string());
        }
        Ok(parsed)
    }

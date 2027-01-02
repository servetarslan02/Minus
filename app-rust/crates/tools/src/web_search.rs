use crate::hooks;

use serde_json::{json, Value};

use std::time::{Duration, Instant};

mod sources;
pub use sources::*;
mod parse;
pub use parse::*;
mod cooldown;
pub use cooldown::*;
mod run;
pub use run::*;

    use std::process::Command;

    const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36";

    fn is_html_tag_prefix(lower_slice: &str, prefix: &str) -> bool {
        if !lower_slice.starts_with(prefix) {
            return false;
        }
        match lower_slice.as_bytes().get(prefix.len()) {
            None => true,
            Some(b) => b.is_ascii_whitespace() || *b == b'>' || *b == b'/',
        }
    }

    fn match_html_end_tag(lower_slice: &str, close_prefix: &str) -> Option<usize> {
        if !lower_slice.starts_with(close_prefix) {
            return None;
        }
        let rest = &lower_slice[close_prefix.len()..];
        for (idx, b) in rest.bytes().enumerate() {
            if b == b'>' {
                return Some(close_prefix.len() + idx + 1);
            }
            if !b.is_ascii_whitespace() {
                return None;
            }
        }
        None
    }

    pub fn strip_html_tags(s: &str) -> String {
        let lower = s.to_ascii_lowercase();
        let mut out = String::with_capacity(s.len());
        let mut in_tag = false;
        let mut tag_quote: Option<char> = None;
        let mut skip_end: Option<&str> = None;
        let mut i = 0usize;
        while i < s.len() {
            if !s.is_char_boundary(i) {
                i += 1;
                continue;
            }
            if let Some(end_prefix) = skip_end {
                if let Some(end_len) = match_html_end_tag(&lower[i..], end_prefix) {
                    i += end_len;
                    skip_end = None;
                    out.push(' ');
                    continue;
                }
                i += s[i..].chars().next().map_or(1, char::len_utf8);
                continue;
            }
            if !in_tag && is_html_tag_prefix(&lower[i..], "<script") {
                if let Some(gt_rel) = lower[i + 7..].find('>') {
                    let open_end = i + 7 + gt_rel;
                    let self_closing = lower[i + 7..open_end].trim_end().ends_with('/');
                    i = open_end + 1;
                    if !self_closing {
                        skip_end = Some("</script");
                    } else {
                        out.push(' ');
                    }
                } else {
                    skip_end = Some("</script");
                    i += 7;
                }
                continue;
            }
            if !in_tag && is_html_tag_prefix(&lower[i..], "<style") {
                if let Some(gt_rel) = lower[i + 6..].find('>') {
                    let open_end = i + 6 + gt_rel;
                    let self_closing = lower[i + 6..open_end].trim_end().ends_with('/');
                    i = open_end + 1;
                    if !self_closing {
                        skip_end = Some("</style");
                    } else {
                        out.push(' ');
                    }
                } else {
                    skip_end = Some("</style");
                    i += 6;
                }
                continue;
            }
            let ch = s[i..].chars().next().unwrap_or(' ');
            if in_tag {
                if let Some(q) = tag_quote {
                    if ch == q {
                        tag_quote = None;
                    }
                } else if ch == '"' || ch == '\'' {
                    tag_quote = Some(ch);
                } else if ch == '>' {
                    in_tag = false;
                }
            } else if ch == '<' {
                in_tag = true;
                tag_quote = None;
                out.push(' ');
            } else {
                out.push(ch);
            }
            i += ch.len_utf8();
        }
        // &amp; mutlaka EN SON çözülür (aksi halde &amp;lt; çift çözülüp < olur).
        out.replace("&quot;", "\"")
            .replace("&#39;", "'")
            .replace("&#x27;", "'")
            .replace("&apos;", "'")
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&nbsp;", " ")
            .replace("&amp;", "&")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    }

    pub fn parse_ddg_html(html: &str, max_results: usize) -> Vec<Value> {
        if max_results == 0 {
            return Vec::new();
        }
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
            let tail = &after_open[a_close + 4..];
            let next_result_pos = tail.find(marker).unwrap_or(tail.len());
            let mut cap = next_result_pos.min(3000);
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
            // `y.js` adresleri reklamdır.
            if !title.is_empty() && !href.is_empty() && !href.contains("duckduckgo.com/y.js") {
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
            rest = tail;
        }
        results
    }

    const HTTP_STATUS_MARKER: &str = "\n__MINUS_HTTP_STATUS__:";

    /// Gövde ile `curl`ün sona yazdığı HTTP durum kodunu ayırır.
    pub(crate) fn split_status(raw: &str) -> Result<(&str, u16), Failure> {
        let (body, code) = raw.rsplit_once(HTTP_STATUS_MARKER).ok_or(Failure::Changed)?;
        Ok((body, code.trim().parse().map_err(|_| Failure::Changed)?))
    }

    /// Ortak sınırlarla `curl` çalıştırır. Anahtar taşıyan başlıklar `config` ile standart girdiden verilir; komut
    /// satırında dursalar öteki programlar görürdü.
    fn curl(args: &[&str], config: &str, limit: Duration) -> Result<String, Failure> {
        use std::io::Write;
        use std::process::Stdio;
        let mut cmd = Command::new(if cfg!(windows) { "curl.exe" } else { "curl" });
        cmd.args(["-sS", "-L", "--proto", "=https", "--proto-redir", "=https", "--max-redirs", "3", "--connect-timeout", "4"])
            .args(["--max-time", &format!("{:.1}", limit.as_secs_f64())])
            .args(["--max-filesize", "2097152", "-A", UA, "-H", "Accept-Language: tr-TR,tr;q=0.9,en;q=0.8"])
            .args(["-w", "\n__MINUS_HTTP_STATUS__:%{http_code}", "--config", "-"])
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(minus_core::CREATE_NO_WINDOW);
        }
        let mut child = cmd.spawn().map_err(|e| Failure::Down(format!("curl çalıştırılamadı: {e}")))?;
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(config.as_bytes());
        }
        let out = child.wait_with_output().map_err(|e| Failure::Down(format!("curl çalıştırılamadı: {e}")))?;
        if !out.status.success() {
            return Err(match out.status.code() {
                Some(28) => Failure::Down("zamanında yanıt vermedi".into()),
                Some(5..=7) => Failure::Down("sunucusuna bağlanılamadı".into()),
                _ => Failure::Down(format!("bağlanılamadı ({})", String::from_utf8_lossy(&out.stderr).trim().chars().take(120).collect::<String>())),
            });
        }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }

    /// `curl` ile sıkı HTTPS/boyut/yönlendirme sınırlarıyla DuckDuckGo HTML POST araması yapar.
    fn search_ddg(query: &str, max_results: usize, limit: Duration) -> Result<Vec<Value>, Failure> {
        let raw = curl(&["--data-raw", &build_ddg_form_body(query), "https://html.duckduckgo.com/html/"], "", limit)?;
        read_ddg_answer(&raw, max_results)
    }

    pub(crate) fn read_ddg_answer(raw: &str, max_results: usize) -> Result<Vec<Value>, Failure> {
        let (body, status) = split_status(raw)?;
        read_ddg_page(status, body, max_results)
    }

    /// Sonuç, gerçekten boş arama, engel ve değişmiş sayfa birbirinden ayrılır. Engel 200 ile de gelebilir, 202 ise
    /// "başarılı" aralıktadır; ikisini boş arama saymak modele "internette yok" dedirtirdi.
    fn read_ddg_page(status: u16, body: &str, max_results: usize) -> Result<Vec<Value>, Failure> {
        const BLOCK_MARKS: [&str; 5] = ["anomaly-modal", "anomaly_modal", "/anomaly.js", "unfortunately, bots use duckduckgo", "id=\"challenge-form\""];
        let parsed = parse_ddg_html(body, max_results);
        if (200..300).contains(&status) && !parsed.is_empty() {
            return Ok(parsed);
        }
        let page = body.to_lowercase();
        if matches!(status, 202 | 403 | 418 | 429) || BLOCK_MARKS.iter().any(|m| page.contains(m)) {
            return Err(Failure::Blocked);
        }
        if !(200..300).contains(&status) {
            return Err(Failure::Down(format!("HTTP {status}")));
        }
        // Aranan söz sayfada yinelenir; yalnız sınıf adına ya da etiketin başındaki söze bakılır.
        // Başlık da aranan sözdür ("no results at DuckDuckGo").
        let words = page.rsplit("</title>").next().unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ").replace("> ", ">");
        if words.contains("class=\"no-results") || words.contains("class='no-results") || words.contains(">no results") {
            return Ok(Vec::new());
        }
        Err(Failure::Changed)
    }

    pub fn build_ddg_form_body(q: &str) -> String {
        let mut out = String::with_capacity(q.len().saturating_mul(2) + 4);
        out.push_str("q=");
        for b in q.bytes() {
            match b {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                    out.push(b as char);
                }
                b' ' => out.push('+'),
                _ => out.push_str(&format!("%{b:02X}")),
            }
        }
        out
    }

    #[cfg(test)]
    mod ddg_form_tests {
        use super::build_ddg_form_body;

        #[test]
        fn t4_01_p2_1_ddg_query_prevents_curl_at_file_injection() {
            assert_eq!(
                build_ddg_form_body("@C:\\Windows\\win.ini"),
                "q=%40C%3A%5CWindows%5Cwin.ini"
            );
            assert_eq!(build_ddg_form_body("rust async"), "q=rust+async");
        }
    }

#[cfg(test)]
mod source_tests;

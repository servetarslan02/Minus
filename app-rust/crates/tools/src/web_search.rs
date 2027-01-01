use crate::hooks;
use serde_json::{json, Value};
use std::time::{Duration, Instant};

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
            cmd.creation_flags(0x0800_0000);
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

/// Arama kaynakları, denenme sırasıyla: anahtarı girilmiş olanlar, DuckDuckGo, son olarak Exa'nın anahtarsız ucu.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Source {
    Tavily,
    Brave,
    Exa,
    DuckDuckGo,
    ExaFree,
}

impl Source {
    const ALL: [Self; 5] = [Self::Tavily, Self::Brave, Self::Exa, Self::DuckDuckGo, Self::ExaFree];

    fn id(self) -> &'static str {
        match self {
            Self::Tavily => "tavily",
            Self::Brave => "brave",
            Self::Exa => "exa",
            Self::DuckDuckGo => "duckduckgo",
            Self::ExaFree => "exa-free",
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Tavily => "Tavily",
            Self::Brave => "Brave",
            Self::Exa | Self::ExaFree => "Exa",
            Self::DuckDuckGo => "DuckDuckGo",
        }
    }

    fn key_name(self) -> Option<&'static str> {
        match self {
            Self::Tavily => Some("TAVILY_API_KEY"),
            Self::Brave => Some("BRAVE_API_KEY"),
            Self::Exa => Some("EXA_API_KEY"),
            Self::DuckDuckGo | Self::ExaFree => None,
        }
    }
}

/// Kullanılacak kaynaklar. `MINUS_WEB_SEARCH` verilirse yalnız oradakiler, o sırayla (ör. `duckduckgo` ya da `brave,duckduckgo`).
/// Yedek kapalıysa aramalar anahtarsız Exa'ya hiç gitmez.
fn sources(env: impl Fn(&str) -> Option<String>, backup: bool) -> Vec<(Source, String)> {
    let chosen: Vec<Source> = match env("MINUS_WEB_SEARCH").filter(|v| !v.trim().is_empty()) {
        Some(list) => list.split(',').filter_map(|id| Source::ALL.into_iter().find(|s| s.id().eq_ignore_ascii_case(id.trim()))).collect(),
        None => Source::ALL.to_vec(),
    };
    let key = |s: Source| match s.key_name() {
        Some(name) => env(name).map(|k| k.trim().to_string()).filter(|k| !k.is_empty() && !k.contains(['"', '\\', '\n', '\r'])),
        None => Some(String::new()),
    };
    chosen.into_iter().filter(|s| backup || *s != Source::ExaFree).filter_map(|s| Some((s, key(s)?))).collect()
}

fn ask(source: Source, key: &str, query: &str, max_results: usize, limit: Duration) -> Result<Vec<Value>, Failure> {
    if source == Source::DuckDuckGo {
        return search_ddg(query, max_results, limit);
    }
    let json_header = "Content-Type: application/json";
    let raw = match source {
        Source::Tavily => {
            let body = json!({ "query": query, "max_results": max_results }).to_string();
            curl(&["-H", json_header, "--data-raw", &body, "https://api.tavily.com/search"], &format!("header = \"Authorization: Bearer {key}\"\n"), limit)?
        }
        Source::Brave => {
            let url = format!("https://api.search.brave.com/res/v1/web/search?{}&count={max_results}", build_ddg_form_body(query));
            curl(&["-H", "Accept: application/json", &url], &format!("header = \"X-Subscription-Token: {key}\"\n"), limit)?
        }
        Source::Exa => {
            let body = json!({ "query": query, "numResults": max_results, "contents": { "highlights": true } }).to_string();
            curl(&["-H", json_header, "--data-raw", &body, "https://api.exa.ai/search"], &format!("header = \"x-api-key: {key}\"\n"), limit)?
        }
        _ => {
            let arguments = json!({ "query": query, "numResults": max_results });
            let body = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "web_search_exa", "arguments": arguments } }).to_string();
            curl(&["-H", json_header, "-H", "Accept: application/json, text/event-stream", "--data-raw", &body, "https://mcp.exa.ai/mcp"], "", limit)?
        }
    };
    let (body, status) = split_status(&raw)?;
    read_api_answer(source, status, body, max_results)
}

fn read_api_answer(source: Source, status: u16, body: &str, max_results: usize) -> Result<Vec<Value>, Failure> {
    match status {
        200..=299 => parse_api_answer(source, body, max_results),
        401 | 403 => Err(Failure::Login),
        402 | 429 | 432 | 433 => Err(Failure::Limit),
        // Uç kalkmış ya da istek biçimini artık kabul etmiyor.
        400 | 404..=406 | 410 | 422 => Err(Failure::Changed),
        _ => Err(Failure::Down(format!("HTTP {status}"))),
    }
}

/// API yanıtını DuckDuckGo sonuçlarıyla aynı biçime getirir.
fn parse_api_answer(source: Source, body: &str, max_results: usize) -> Result<Vec<Value>, Failure> {
    let item = |title: &str, href: &str, text: &str| {
        let safe = href.starts_with("https://") || href.starts_with("http://");
        safe.then(|| json!({ "title": strip_html_tags(title), "href": href, "snippet": strip_html_tags(text).chars().take(300).collect::<String>(), "source": source.id() }))
    };
    if source == Source::ExaFree {
        return parse_exa_text(&mcp_text(body)?, item).map(|found| found.into_iter().take(max_results).collect());
    }
    let answer: Value = serde_json::from_str(body).map_err(|_| Failure::Changed)?;
    let rows = answer.pointer(if source == Source::Brave { "/web/results" } else { "/results" }).and_then(Value::as_array);
    // Brave sonuç bulamayınca `web` alanını hiç göndermez.
    let Some(rows) = rows else {
        return if source == Source::Brave && answer.get("type").is_some() { Ok(Vec::new()) } else { Err(Failure::Changed) };
    };
    let text = |row: &Value, key: &str| row.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let found = rows.iter().filter_map(|row| {
        let snippet = match source {
            Source::Tavily => text(row, "content"),
            Source::Brave => text(row, "description"),
            _ => row.get("highlights").and_then(Value::as_array).map(|h| h.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" … ")).unwrap_or_else(|| text(row, "text")),
        };
        item(&text(row, "title"), &text(row, "url"), &snippet)
    });
    Ok(found.take(max_results).collect())
}

/// MCP yanıtı düz JSON ya da SSE (`data: …`) olarak gelebilir.
fn mcp_text(body: &str) -> Result<String, Failure> {
    let refused = |text: &str| {
        let low = text.to_lowercase();
        if low.contains("rate limit") || low.contains("429") || low.contains("quota") || low.contains("credits") {
            Failure::Limit
        } else if ["api key", "unauthorized", "authenticat", "sign in", "log in"].iter().any(|w| low.contains(w)) {
            Failure::Login
        } else {
            Failure::Down(text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(120).collect())
        }
    };
    let messages = body.lines().filter_map(|l| l.strip_prefix("data:")).chain(std::iter::once(body));
    let answer = messages.filter_map(|m| serde_json::from_str::<Value>(m.trim()).ok()).find(|v| v.get("result").is_some() || v.get("error").is_some());
    let answer = answer.ok_or(Failure::Changed)?;
    if let Some(error) = answer.pointer("/error/message").and_then(Value::as_str) {
        return Err(refused(error));
    }
    let text = answer.pointer("/result/content/0/text").and_then(Value::as_str).unwrap_or("").to_string();
    if answer.pointer("/result/isError").and_then(Value::as_bool) == Some(true) {
        return Err(refused(&text));
    }
    Ok(text)
}

fn parse_exa_text(text: &str, item: impl Fn(&str, &str, &str) -> Option<Value>) -> Result<Vec<Value>, Failure> {
    let (mut out, mut title, mut url, mut rest) = (Vec::new(), String::new(), String::new(), String::new());
    for line in text.lines().chain(std::iter::once("Title: ")) {
        if let Some(next) = line.strip_prefix("Title:") {
            out.extend(item(&title, &url, &rest));
            (title, url, rest) = (next.trim().to_string(), String::new(), String::new());
        } else if let Some(address) = line.strip_prefix("URL:").filter(|_| url.is_empty()) {
            url = address.trim().to_string();
        } else if !["Published", "Author:", "ID:", "Score:", "---"].iter().any(|p| line.starts_with(p)) {
            let words = ["Highlights:", "Text:", "Summary:"].iter().find_map(|p| line.strip_prefix(p)).unwrap_or(line);
            rest.push_str(words);
            rest.push(' ');
        }
    }
    // Boş arama açıkça söylenir; başka her şey, boş metin dahil, değişmiş bir yanıttır.
    if out.is_empty() && !text.to_lowercase().contains("no search results") {
        return Err(Failure::Changed);
    }
    Ok(out)
}

/// Kaynağın neden sonuç veremediği; metni kullanıcı ve model görür.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Failure {
    /// Bot engeli.
    Blocked,
    /// Kullanım sınırı.
    Limit,
    /// Oturum ya da geçerli anahtar istiyor.
    Login,
    /// Yanıt geldi ama tanınmadı.
    Changed,
    /// Bağlantı, zaman aşımı ya da sunucu hatası.
    Down(String),
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Blocked => f.write_str("aramayı geçici olarak engelledi"),
            Self::Limit => f.write_str("kullanım sınırı doldu"),
            Self::Login => f.write_str("oturum ya da geçerli anahtar istiyor"),
            Self::Changed => f.write_str("yanıt biçimi değişmiş, okunamadı"),
            Self::Down(why) => f.write_str(why),
        }
    }
}

impl Failure {
    /// İlk ve en uzun dinlenme. DuckDuckGo'nun engeli, istek geldikçe uzayan bir penceredir (SearXNG belgesi: yaklaşık
    /// bir saat); sık yoklamak engeli canlı tutar. Kopan bağlantı ise çabuk düzelir.
    fn rest(&self) -> (Duration, Duration) {
        let minutes = |first: u64, longest: u64| (Duration::from_secs(first * 60), Duration::from_secs(longest * 60));
        match self {
            Self::Blocked | Self::Limit | Self::Login | Self::Changed => minutes(10, 60),
            Self::Down(_) => minutes(1, 10),
        }
    }
}

struct Rest {
    source: Source,
    why: Failure,
    /// Art arda başarısızlık sayısı.
    streak: u32,
    failed_at: Instant,
    until: Instant,
}

/// Başarısız kaynak bir süre denenmez; başarısızlık sürdükçe ara iki katına çıkar, ilk başarıda sıfırlanır.
#[derive(Default)]
pub struct Cooldown(std::sync::Mutex<Vec<Rest>>);

impl Cooldown {
    fn list(&self) -> std::sync::MutexGuard<'_, Vec<Rest>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Kaynak şimdi denenebilir mi? Dinlenmesi biten kaynağı aynı anda gelen aramalardan yalnızca ilki yoklar;
    /// ötekiler o sırada sıradaki kaynağa gider.
    fn admit(&self, source: Source, now: Instant) -> Result<(), (Failure, Duration)> {
        let mut list = self.list();
        let Some(rest) = list.iter_mut().find(|r| r.source == source) else { return Ok(()) };
        if now < rest.until {
            return Err((rest.why.clone(), rest.until - now));
        }
        rest.until = now + TOTAL_LIMIT;
        Ok(())
    }

    fn resting(&self, source: Source, now: Instant) -> Option<Failure> {
        self.list().iter().find(|r| r.source == source && now < r.until).map(|r| r.why.clone())
    }

    fn succeeded(&self, source: Source) {
        self.list().retain(|r| r.source != source);
    }

    /// `asked` denemenin başladığı an: aynı anda başlayan aramalar aynı engele takılınca bir kez sayılır.
    fn failed(&self, source: Source, why: &Failure, asked: Instant, now: Instant) {
        let mut list = self.list();
        let before = list.iter().position(|r| r.source == source).map(|i| list.remove(i));
        let streak = match &before {
            Some(rest) if asked <= rest.failed_at => rest.streak,
            Some(rest) => rest.streak + 1,
            None => 1,
        };
        let (first, longest) = why.rest();
        let until = now + first.saturating_mul(1 << (streak - 1).min(10)).min(longest);
        list.push(Rest { source, why: why.clone(), streak, failed_at: now, until });
    }
}

static COOLDOWN: std::sync::LazyLock<Cooldown> = std::sync::LazyLock::new(Cooldown::default);

/// Bir aramanın bütün kaynaklarla birlikte en uzun süresi.
const TOTAL_LIMIT: Duration = Duration::from_secs(15);
/// Arkasında yedek olan kaynağa verilen süre.
const FIRST_LIMIT: Duration = Duration::from_secs(6);

/// Sonuçlar ve nereden geldikleri.
#[derive(Debug)]
pub struct Found {
    pub results: Vec<Value>,
    /// Ör. `DuckDuckGo` ya da `Exa (yedek; DuckDuckGo aramayı geçici olarak engelledi)`.
    pub source: String,
}

/// Kaynakları sırayla dener; ilk yanıt veren aramayı bitirir. `backup`: DuckDuckGo yanıt veremeyince anahtarsız Exa'ya sorulsun mu.
pub fn search(query: &str, max_results: usize, backup: bool) -> Result<Found, String> {
    let list = sources(|name| std::env::var(name).ok(), backup);
    search_with(&COOLDOWN, &list, |source, key, limit| ask(source, key, query.trim(), max_results, limit), query, max_results)
}

/// Ayar ekranı için kaynakların durumu.
pub fn status(backup: bool) -> Value {
    let now = Instant::now();
    let rests = COOLDOWN.list();
    let rows = sources(|name| std::env::var(name).ok(), backup).into_iter().map(|(source, _)| {
        let rest = rests.iter().find(|r| r.source == source && r.until > now);
        json!({
            "id": source.id(),
            "name": source.name(),
            "ready": rest.is_none(),
            "reason": rest.map(|r| r.why.to_string()),
            "retry_secs": rest.map(|r| (r.until - now).as_secs()),
        })
    });
    Value::Array(rows.collect())
}

fn search_with(cooldown: &Cooldown, list: &[(Source, String)], ask: impl Fn(Source, &str, Duration) -> Result<Vec<Value>, Failure>, query: &str, max_results: usize) -> Result<Found, String> {
    if query.trim().is_empty() {
        return Err("Sorgu boş".to_string());
    }
    if max_results == 0 {
        return Ok(Found { results: Vec::new(), source: "aranmadı".into() });
    }
    if list.is_empty() {
        return Err("Web araması için açık kaynak yok; MINUS_WEB_SEARCH ayarını ya da yedek kaynağı kontrol edin.".to_string());
    }
    let started = Instant::now();
    let mut failures: Vec<String> = Vec::new();
    let mut soonest: Option<Duration> = None;
    // Hepsi dinleniyorsa bağlantısı kopmuş olanlar yine denenir: internet geri geldiğinde kullanıcı beklemez. Engelleyen
    // kaynak ise beklemeden denenmez, engeli uzatırdı.
    let nobody_ready = list.iter().all(|(s, _)| cooldown.resting(*s, started).is_some());
    for (i, (source, key)) in list.iter().enumerate() {
        let left = TOTAL_LIMIT.saturating_sub(started.elapsed());
        if left < Duration::from_secs(1) {
            break;
        }
        let asked = Instant::now();
        let retry = nobody_ready && matches!(cooldown.resting(*source, asked), Some(Failure::Down(_)));
        if !retry && let Err((why, wait)) = cooldown.admit(*source, asked) {
            failures.push(format!("{} {why}", source.name()));
            soonest = Some(soonest.map_or(wait, |s| s.min(wait)));
            continue;
        }
        let limit = if i + 1 < list.len() { left.min(FIRST_LIMIT) } else { left };
        match ask(*source, key, limit) {
            Ok(results) => {
                cooldown.succeeded(*source);
                let source = match failures.as_slice() {
                    [] => source.name().to_string(),
                    _ => format!("{} (yedek; {})", source.name(), failures.join("; ")),
                };
                return Ok(Found { results: results.into_iter().take(max_results).collect(), source });
            }
            Err(why) => {
                cooldown.failed(*source, &why, asked, Instant::now());
                failures.push(format!("{} {why}", source.name()));
            }
        }
    }
    let wait = soonest.map_or(String::new(), |s| format!(" En erken {} dakika sonra yeniden denenir.", s.as_secs().div_ceil(60).max(1)));
    Err(format!("Web araması şu anda çalışmıyor: {}. Bu, internette sonuç olmadığı anlamına gelmez.{wait}", failures.join("; ")))
}

/// Modele giden ve arama kutusunda görünen sonuç: kaynak satırı, sonra başlık, adres ve özet.
pub fn render_results(query: &str, found: &Found) -> String {
    let results = &found.results;
    if results.is_empty() {
        return format!("Kaynak: {}\n'{query}' için sonuç bulunamadı.", found.source);
    }
    let text = |r: &Value, key: &str| r[key].as_str().unwrap_or("").to_string();
    let rows = results.iter().enumerate().map(|(i, r)| {
        let snippet = text(r, "snippet");
        let snippet = if snippet.is_empty() { String::new() } else { format!("\n{snippet}") };
        format!("{}. {}\n{}{snippet}", i + 1, text(r, "title"), text(r, "href"))
    });
    format!("Kaynak: {}\n\n{}", found.source, rows.collect::<Vec<_>>().join("\n\n"))
}

#[cfg(test)]
mod source_tests {
    use super::*;
    use std::cell::RefCell;

    fn env<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |name| pairs.iter().find(|(k, _)| *k == name).map(|(_, v)| v.to_string())
    }
    fn hit(source: Source) -> Vec<Value> {
        vec![json!({ "title": "t", "href": "https://a.test", "snippet": "s", "source": source.id() })]
    }

    #[test]
    fn keys_and_the_users_choice_decide_the_order() {
        let ids = |pairs: &[(&str, &str)], backup| sources(env(pairs), backup).iter().map(|(s, _)| s.id()).collect::<Vec<_>>();
        assert_eq!(ids(&[], true), ["duckduckgo", "exa-free"]);
        assert_eq!(ids(&[("BRAVE_API_KEY", " k ")], true), ["brave", "duckduckgo", "exa-free"]);
        assert_eq!(ids(&[("MINUS_WEB_SEARCH", "duckduckgo")], true), ["duckduckgo"]);
        assert_eq!(ids(&[("MINUS_WEB_SEARCH", "duckduckgo, tavily"), ("TAVILY_API_KEY", "k")], true), ["duckduckgo", "tavily"]);
        assert_eq!(ids(&[("TAVILY_API_KEY", "a\"\nurl = x")], true), ["duckduckgo", "exa-free"], "anahtar curl ayarına satır ekleyemez");
        assert_eq!(ids(&[], false), ["duckduckgo"]);
        assert!(ids(&[("MINUS_WEB_SEARCH", "exa-free")], false).is_empty(), "kapatılan yedek ortam değişkeniyle açılmaz");
        assert_eq!(ids(&[("EXA_API_KEY", "k")], false), ["exa", "duckduckgo"], "kendi anahtarı yedek sayılmaz");
    }

    #[test]
    fn only_a_failure_sends_the_query_to_the_backup() {
        let list = sources(env(&[]), true);
        let asked = RefCell::new(Vec::new());
        let found = search_with(&Cooldown::default(), &list, |s, _, _| { asked.borrow_mut().push(s); Ok(Vec::new()) }, "zxqv", 5).unwrap();
        assert!(found.results.is_empty() && found.source == "DuckDuckGo");
        assert_eq!(*asked.borrow(), [Source::DuckDuckGo], "gerçekten sonuçsuz arama ikinci şirkete gitmez");

        asked.borrow_mut().clear();
        let cooldown = Cooldown::default();
        let ask = |s: Source, _: &str, _: Duration| {
            asked.borrow_mut().push(s);
            if s == Source::DuckDuckGo { Err(Failure::Blocked) } else { Ok(hit(s)) }
        };
        for _ in 0..2 {
            let found = search_with(&cooldown, &list, ask, "rust", 5).unwrap();
            assert_eq!(found.results[0]["source"], "exa-free");
            assert_eq!(found.source, "Exa (yedek; DuckDuckGo aramayı geçici olarak engelledi)");
        }
        assert_eq!(*asked.borrow(), [Source::DuckDuckGo, Source::ExaFree, Source::ExaFree], "engelleyen kaynak dinlenir");
    }

    #[test]
    fn when_everything_fails_the_reason_is_plain_and_nobody_is_hammered() {
        let (cooldown, list, asked) = (Cooldown::default(), sources(env(&[]), true), RefCell::new(0));
        let ask = |s: Source, _: &str, _: Duration| {
            *asked.borrow_mut() += 1;
            Err(if s == Source::DuckDuckGo { Failure::Blocked } else { Failure::Limit })
        };
        let error = search_with(&cooldown, &list, ask, "rust", 5).unwrap_err();
        assert!(error.contains("DuckDuckGo aramayı geçici olarak engelledi; Exa kullanım sınırı doldu") && error.contains("sonuç olmadığı anlamına gelmez"), "{error}");
        let error = search_with(&cooldown, &list, ask, "rust", 5).unwrap_err();
        assert!(error.contains("En erken 10 dakika"), "{error}");
        assert_eq!(*asked.borrow(), 2, "dinlenen kaynaklara yeniden gidilmez; engeli uzatırdı");
        assert!(search_with(&cooldown, &[], ask, "rust", 5).is_err());
    }

    #[test]
    fn a_search_works_as_soon_as_the_internet_is_back() {
        let (cooldown, list, online) = (Cooldown::default(), sources(env(&[]), true), RefCell::new(false));
        let ask = |s: Source, _: &str, _: Duration| if *online.borrow() { Ok(hit(s)) } else { Err(Failure::Down("sunucusuna bağlanılamadı".into())) };
        for _ in 0..4 {
            assert!(search_with(&cooldown, &list, ask, "rust", 5).is_err());
        }
        *online.borrow_mut() = true;
        assert_eq!(search_with(&cooldown, &list, ask, "rust", 5).unwrap().source, "DuckDuckGo");
    }

    #[test]
    fn the_rest_grows_while_the_block_lasts_and_ends_with_a_success() {
        let (c, s, start) = (Cooldown::default(), Source::DuckDuckGo, Instant::now());
        let at = |minutes: u64| start + Duration::from_secs(minutes * 60);
        let wait = |now| c.admit(s, now).unwrap_err().1.as_secs() / 60;
        assert!(c.admit(s, start).is_ok());
        c.failed(s, &Failure::Blocked, start, start);
        assert_eq!(wait(start), 10);
        // Aynı anda başlamış ikinci arama aynı engele takıldı: süre katlanmaz.
        c.failed(s, &Failure::Blocked, start, start);
        assert_eq!(wait(start), 10);
        // Süre dolunca tek arama yoklar, aynı anda gelen öteki yedeğe gider.
        assert!(c.admit(s, at(11)).is_ok() && c.admit(s, at(11)).is_err());
        c.failed(s, &Failure::Blocked, at(11), at(11));
        assert_eq!(wait(at(11)), 20);
        c.failed(s, &Failure::Blocked, at(40), at(40));
        c.failed(s, &Failure::Blocked, at(90), at(90));
        assert_eq!(wait(at(90)), 60, "üst sınır bir saat");
        c.succeeded(s);
        assert!(c.admit(s, at(90)).is_ok());
        c.failed(s, &Failure::Down("x".into()), at(91), at(91));
        assert_eq!(wait(at(91)), 1, "kopan bağlantı kısa dinlenir, sayaç sıfırlanmıştır");
    }

    #[test]
    fn parallel_searches_all_get_an_answer() {
        let (cooldown, list) = (Cooldown::default(), sources(env(&[]), true));
        let asked = std::sync::atomic::AtomicUsize::new(0);
        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    let ask = |s: Source, _: &str, _: Duration| {
                        std::thread::sleep(Duration::from_millis(20));
                        if s == Source::DuckDuckGo { asked.fetch_add(1, std::sync::atomic::Ordering::Relaxed); Err(Failure::Blocked) } else { Ok(hit(s)) }
                    };
                    assert_eq!(search_with(&cooldown, &list, ask, "rust", 5).unwrap().results.len(), 1);
                });
            }
        });
        let rests = cooldown.list();
        assert!(rests.len() == 1 && rests[0].until <= Instant::now() + Duration::from_secs(600), "sekiz arama tek engel sayılır");
    }

    #[test]
    fn a_slow_first_source_leaves_time_for_the_backup() {
        let list = sources(env(&[("TAVILY_API_KEY", "k")]), true);
        let limits = RefCell::new(Vec::new());
        let _ = search_with(&Cooldown::default(), &list, |_, _, limit| { limits.borrow_mut().push(limit); Err(Failure::Changed) }, "x", 5);
        let limits = limits.borrow();
        assert!(limits[0] == FIRST_LIMIT && limits[1] == FIRST_LIMIT && limits[2] <= TOTAL_LIMIT && limits[2] > FIRST_LIMIT);
    }

    /// Bağlantıyı kabul edip susan sunucu: süre sınırı gerçekten işler.
    #[test]
    fn a_silent_server_is_left_on_time() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("https://{}/", listener.local_addr().unwrap());
        let started = Instant::now();
        let Failure::Down(why) = curl(&[&url], "", Duration::from_secs(1)).unwrap_err() else { panic!() };
        assert!(started.elapsed() < Duration::from_secs(4), "{:?}", started.elapsed());
        assert!(why.contains("zamanında") || why.contains("çalıştırılamadı"), "{why}");
    }

    #[test]
    fn block_empty_and_changed_pages_are_told_apart() {
        // Engel sayfasının bilinen yapısı: aynı sayfa 202 ile de 200 ile de gelir.
        let block = r#"<html><head><title>DuckDuckGo</title></head><body><form id="challenge-form" action="//duckduckgo.com/anomaly.js?sv=html"><div class="anomaly-modal__title">Unfortunately, bots use DuckDuckGo too.</div><div class="anomaly-modal__description">Please complete the following challenge</div></form></body></html>"#;
        let empty = "<html><body><input name=\"q\" value=\"zxqv\"><div class=\"no-results\">No results found for <b>zxqv</b></div></body></html>";
        let empty_old = "<html><body><div class='result'>\n  No  results.\n</div></body></html>";
        let changed = "<html><body><input name=\"q\" value=\"no results\"><div class=\"yeni-sonuc\"><a href=\"https://a.test\">A</a></div></body></html>";
        let good = r#"<a class="result__a" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Fa.test%2F">anomaly-modal nedir</a>"#;
        for status in [200, 202, 403, 429] {
            assert_eq!(read_ddg_page(status, block, 5), Err(Failure::Blocked), "{status}");
        }
        assert_eq!(read_ddg_page(202, "", 5), Err(Failure::Blocked));
        assert_eq!(read_ddg_page(200, empty, 5), Ok(Vec::new()));
        assert_eq!(read_ddg_page(200, empty_old, 5), Ok(Vec::new()));
        assert_eq!(read_ddg_page(200, changed, 5), Err(Failure::Changed));
        assert_eq!(read_ddg_page(200, &format!("<head><title>no results at DuckDuckGo</title></head>{changed}"), 5), Err(Failure::Changed));
        assert_eq!(read_ddg_page(200, "", 5), Err(Failure::Changed));
        assert_eq!(read_ddg_page(200, good, 5).unwrap().len(), 1, "engel sözü geçen gerçek sonuç engel sayılmaz");
        assert!(matches!(read_ddg_page(503, "", 5), Err(Failure::Down(_))));
    }

    #[test]
    fn every_api_answer_gets_the_same_shape() {
        let exa = |text: &str| format!("event: message\ndata: {}\n\n", json!({"jsonrpc":"2.0","id":1,"result":{"content":[{"type":"text","text":text}]}}));
        let cases = [
            (Source::Tavily, r#"{"results":[{"title":"Başlık","url":"https://a.test/1","content":"özet"},{"title":"x","url":"javascript:1"}]}"#.to_string()),
            (Source::Brave, r#"{"type":"search","web":{"results":[{"title":"<strong>Başlık</strong>","url":"https://a.test/1","description":"özet"}]}}"#.to_string()),
            (Source::Exa, r#"{"results":[{"title":"Başlık","url":"https://a.test/1","highlights":["özet"]}]}"#.to_string()),
            (Source::ExaFree, exa("Title: Başlık\nURL: https://a.test/1\nPublished: 2026\nHighlights:\nözet")),
        ];
        for (source, body) in cases {
            let found = read_api_answer(source, 200, &body, 5).unwrap();
            assert_eq!(found, [json!({ "title": "Başlık", "href": "https://a.test/1", "snippet": "özet", "source": source.id() })], "{source:?}");
        }
        assert!(read_api_answer(Source::Brave, 200, r#"{"type":"search"}"#, 5).unwrap().is_empty());
        assert!(read_api_answer(Source::ExaFree, 200, &exa("No search results found. Please try a different query."), 5).unwrap().is_empty());
    }

    #[test]
    fn a_failing_backup_is_never_an_empty_answer() {
        let refused = |text: &str| json!({"jsonrpc":"2.0","id":1,"result":{"isError":true,"content":[{"type":"text","text":text}]}}).to_string();
        let free = |status, body: &str| read_api_answer(Source::ExaFree, status, body, 5).unwrap_err();
        assert_eq!(free(200, &refused("You've hit Exa's free MCP rate limit. To continue using without limits, create your own Exa API key.")), Failure::Limit);
        assert_eq!(free(200, &refused("API key required")), Failure::Login);
        assert_eq!(free(200, r#"{"jsonrpc":"2.0","id":1,"error":{"code":-32001,"message":"Unauthorized"}}"#), Failure::Login);
        assert_eq!(free(401, ""), Failure::Login);
        assert_eq!(free(429, ""), Failure::Limit);
        assert_eq!(free(404, "<html>"), Failure::Changed);
        assert_eq!(free(200, "<html>bakım</html>"), Failure::Changed);
        assert_eq!(free(200, r#"{"jsonrpc":"2.0","id":1,"result":{"content":[]}}"#), Failure::Changed);
        assert_eq!(free(200, r#"{"jsonrpc":"2.0","id":1,"result":{"content":[{"type":"text","text":"{\"yeni\":1}"}]}}"#), Failure::Changed);
        assert_eq!(read_api_answer(Source::Tavily, 200, r#"{"detail":"x"}"#, 5).unwrap_err(), Failure::Changed);
        assert!(matches!(free(502, ""), Failure::Down(_)));
    }

    #[test]
    fn the_model_sees_short_lines_the_source_and_no_ads() {
        let html = r#"<a class="result__a" href="https://duckduckgo.com/y.js?ad_domain=x">Reklam</a><a class="result__a" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Fa.test%2F">Gerçek</a><a class="result__snippet" href="x">özet</a>"#;
        let found = |results| Found { results, source: "DuckDuckGo".into() };
        assert_eq!(render_results("q", &found(parse_ddg_html(html, 5))), "Kaynak: DuckDuckGo\n\n1. Gerçek\nhttps://a.test/\nözet");
        assert!(render_results("q", &found(Vec::new())).contains("bulunamadı"));
    }
}

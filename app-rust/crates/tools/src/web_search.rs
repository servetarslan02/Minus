use crate::hooks;
use serde_json::{json, Value};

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

    pub fn parse_curl_http_response(raw: &str) -> Result<(&str, u16), String> {
        let Some(pos) = raw.rfind(HTTP_STATUS_MARKER) else {
            return Err("curl HTTP durum kodu okunamadı".to_string());
        };
        let body = &raw[..pos];
        let code_str = raw[pos + HTTP_STATUS_MARKER.len()..].trim();
        let status: u16 = code_str
            .parse()
            .map_err(|_| format!("Geçersiz HTTP durum kodu: {code_str}"))?;
        if !(200..300).contains(&status) {
            return Err(format!("HTTP {status}"));
        }
        Ok((body, status))
    }

    /// Ortak sınırlarla `curl` çalıştırır. Anahtar taşıyan başlıklar `config` ile standart girdiden verilir; komut
    /// satırında dursalar öteki programlar görürdü.
    fn curl(args: &[&str], config: &str) -> Result<String, String> {
        use std::io::Write;
        use std::process::Stdio;
        let mut cmd = Command::new(if cfg!(windows) { "curl.exe" } else { "curl" });
        cmd.args(["-sS", "-L", "--proto", "=https", "--proto-redir", "=https", "--max-redirs", "3", "--connect-timeout", "5"])
            .args(["--max-filesize", "2097152", "--max-time", "15", "-A", UA, "-H", "Accept-Language: tr-TR,tr;q=0.9,en;q=0.8"])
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
        let mut child = cmd.spawn().map_err(|e| format!("curl çalıştırılamadı: {e}"))?;
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(config.as_bytes());
        }
        let out = child.wait_with_output().map_err(|e| format!("curl çalıştırılamadı: {e}"))?;
        if !out.status.success() {
            return Err(format!("bağlantı hatası: {}", String::from_utf8_lossy(&out.stderr).trim()));
        }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }

    /// `curl` ile sıkı HTTPS/boyut/yönlendirme sınırlarıyla DuckDuckGo HTML POST araması yapar.
    pub fn search_ddg(query: &str, max_results: usize) -> Result<Vec<Value>, String> {
        let q = query.trim();
        if q.is_empty() {
            return Err("Sorgu boş".to_string());
        }
        if max_results == 0 {
            return Ok(Vec::new());
        }
        let raw_body = curl(&["--data-raw", &build_ddg_form_body(q), "https://html.duckduckgo.com/html/"], "")?;
        let (body, _status) = parse_curl_http_response(&raw_body)?;
        let parsed = parse_ddg_html(body, max_results);
        // Gerçekten sonuç yoksa sayfa bunu söyler. Söylemiyorsa bot engeli ya da değişmiş bir sayfadır; boş liste
        // dönmek modele "internette yok" dedirtirdi.
        if parsed.is_empty() && !body.contains("no-results") {
            return Err("DuckDuckGo sonuç yerine engel sayfası döndürdü".to_string());
        }
        Ok(parsed)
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
fn sources(env: impl Fn(&str) -> Option<String>) -> Vec<(Source, String)> {
    let chosen: Vec<Source> = match env("MINUS_WEB_SEARCH").filter(|v| !v.trim().is_empty()) {
        Some(list) => list.split(',').filter_map(|id| Source::ALL.into_iter().find(|s| s.id().eq_ignore_ascii_case(id.trim()))).collect(),
        None => Source::ALL.to_vec(),
    };
    let key = |s: Source| match s.key_name() {
        Some(name) => env(name).map(|k| k.trim().to_string()).filter(|k| !k.is_empty() && !k.contains(['"', '\\', '\n', '\r'])),
        None => Some(String::new()),
    };
    chosen.into_iter().filter_map(|s| Some((s, key(s)?))).collect()
}

fn ask(source: Source, key: &str, query: &str, max_results: usize) -> Result<Vec<Value>, String> {
    if source == Source::DuckDuckGo {
        return search_ddg(query, max_results);
    }
    let json_header = "Content-Type: application/json";
    let raw = match source {
        Source::Tavily => {
            let body = json!({ "query": query, "max_results": max_results }).to_string();
            curl(&["-H", json_header, "--data-raw", &body, "https://api.tavily.com/search"], &format!("header = \"Authorization: Bearer {key}\"\n"))?
        }
        Source::Brave => {
            let url = format!("https://api.search.brave.com/res/v1/web/search?{}&count={max_results}", build_ddg_form_body(query));
            curl(&["-H", "Accept: application/json", &url], &format!("header = \"X-Subscription-Token: {key}\"\n"))?
        }
        Source::Exa => {
            let body = json!({ "query": query, "numResults": max_results, "contents": { "highlights": true } }).to_string();
            curl(&["-H", json_header, "--data-raw", &body, "https://api.exa.ai/search"], &format!("header = \"x-api-key: {key}\"\n"))?
        }
        _ => {
            let arguments = json!({ "query": query, "numResults": max_results });
            let body = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "web_search_exa", "arguments": arguments } }).to_string();
            curl(&["-H", json_header, "-H", "Accept: application/json, text/event-stream", "--data-raw", &body, "https://mcp.exa.ai/mcp"], "")?
        }
    };
    let (body, _) = parse_curl_http_response(&raw)?;
    parse_api_answer(source, body, max_results)
}

/// API yanıtını DuckDuckGo sonuçlarıyla aynı biçime getirir.
fn parse_api_answer(source: Source, body: &str, max_results: usize) -> Result<Vec<Value>, String> {
    let item = |title: &str, href: &str, text: &str| {
        let safe = href.starts_with("https://") || href.starts_with("http://");
        safe.then(|| json!({ "title": strip_html_tags(title), "href": href, "snippet": strip_html_tags(text).chars().take(300).collect::<String>(), "source": source.id() }))
    };
    if source == Source::ExaFree {
        return parse_exa_text(&mcp_text(body)?, item).map(|found| found.into_iter().take(max_results).collect());
    }
    let answer: Value = serde_json::from_str(body).map_err(|e| format!("yanıt okunamadı: {e}"))?;
    let rows = answer.pointer(if source == Source::Brave { "/web/results" } else { "/results" }).and_then(Value::as_array);
    // Brave sonuç bulamayınca `web` alanını hiç göndermez.
    let Some(rows) = rows else {
        return if source == Source::Brave && answer.get("type").is_some() { Ok(Vec::new()) } else { Err("yanıtta sonuç listesi yok".into()) };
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
fn mcp_text(body: &str) -> Result<String, String> {
    let messages = body.lines().filter_map(|l| l.strip_prefix("data:")).chain(std::iter::once(body));
    let answer = messages.filter_map(|m| serde_json::from_str::<Value>(m.trim()).ok()).find(|v| v.get("result").is_some() || v.get("error").is_some());
    let answer = answer.ok_or("yanıt okunamadı")?;
    if let Some(error) = answer.pointer("/error/message").and_then(Value::as_str) {
        return Err(error.chars().take(200).collect());
    }
    let text = answer.pointer("/result/content/0/text").and_then(Value::as_str).unwrap_or("").to_string();
    if answer.pointer("/result/isError").and_then(Value::as_bool) == Some(true) {
        return Err(text.chars().take(200).collect());
    }
    Ok(text)
}

fn parse_exa_text(text: &str, item: impl Fn(&str, &str, &str) -> Option<Value>) -> Result<Vec<Value>, String> {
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
    if out.is_empty() && !text.trim().is_empty() && !text.contains("No search results") {
        return Err("yanıtın biçimi tanınmadı".into());
    }
    Ok(out)
}

/// Engelleyen ya da hata veren kaynak bir süre denenmez; her aramada aynı kaynağın zaman aşımı beklenmez.
#[derive(Default)]
struct Cooldown(std::sync::Mutex<Vec<(Source, std::time::Instant)>>);

impl Cooldown {
    const REST: std::time::Duration = std::time::Duration::from_secs(120);

    fn rests(&self, source: Source) -> bool {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|(s, since)| *s == source && since.elapsed() < Self::REST)
    }

    fn mark(&self, source: Source, failed: bool) {
        let mut list = self.0.lock().unwrap_or_else(|e| e.into_inner());
        list.retain(|(s, _)| *s != source);
        if failed {
            list.push((source, std::time::Instant::now()));
        }
    }
}

/// Kaynakları sırayla dener; biri sonuç verince durur.
pub fn search(query: &str, max_results: usize) -> Result<Vec<Value>, String> {
    static COOLDOWN: std::sync::OnceLock<Cooldown> = std::sync::OnceLock::new();
    let list = sources(|name| std::env::var(name).ok());
    search_with(COOLDOWN.get_or_init(Cooldown::default), &list, |source, key| ask(source, key, query.trim(), max_results), query, max_results)
}

fn search_with(cooldown: &Cooldown, list: &[(Source, String)], ask: impl Fn(Source, &str) -> Result<Vec<Value>, String>, query: &str, max_results: usize) -> Result<Vec<Value>, String> {
    if query.trim().is_empty() {
        return Err("Sorgu boş".to_string());
    }
    if max_results == 0 {
        return Ok(Vec::new());
    }
    let (ready, resting): (Vec<_>, Vec<_>) = list.iter().partition(|(s, _)| !cooldown.rests(*s));
    let mut errors = Vec::new();
    let mut answered = false;
    // Hepsi dinleniyorsa yine de denenir; bekletmek sonuç vermekten iyi değildir.
    for (source, key) in ready.into_iter().chain(resting) {
        match ask(*source, key) {
            Ok(found) => {
                cooldown.mark(*source, false);
                if !found.is_empty() {
                    return Ok(found);
                }
                answered = true;
            }
            Err(e) => {
                cooldown.mark(*source, true);
                errors.push(format!("{}: {e}", source.id()));
            }
        }
    }
    if answered {
        return Ok(Vec::new());
    }
    Err(format!("Arama kaynaklarının hiçbiri yanıt vermedi ({}).", errors.join("; ")))
}

/// Modele giden sonuç: JSON yerine başlık, adres ve özet satırları.
pub fn render_results(query: &str, results: &[Value]) -> String {
    if results.is_empty() {
        return format!("'{query}' için sonuç bulunamadı.");
    }
    let text = |r: &Value, key: &str| r[key].as_str().unwrap_or("").to_string();
    let rows = results.iter().enumerate().map(|(i, r)| {
        let snippet = text(r, "snippet");
        let snippet = if snippet.is_empty() { String::new() } else { format!("\n{snippet}") };
        format!("{}. {}\n{}{snippet}", i + 1, text(r, "title"), text(r, "href"))
    });
    rows.collect::<Vec<_>>().join("\n\n")
}

#[cfg(test)]
mod source_tests {
    use super::*;

    fn env<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |name| pairs.iter().find(|(k, _)| *k == name).map(|(_, v)| v.to_string())
    }
    fn hit(source: Source) -> Vec<Value> {
        vec![json!({ "title": "t", "href": "https://a.test", "snippet": "s", "source": source.id() })]
    }

    #[test]
    fn keys_and_the_users_choice_decide_the_order() {
        let ids = |pairs: &[(&str, &str)]| sources(env(pairs)).iter().map(|(s, _)| s.id()).collect::<Vec<_>>();
        assert_eq!(ids(&[]), ["duckduckgo", "exa-free"]);
        assert_eq!(ids(&[("BRAVE_API_KEY", " k ")]), ["brave", "duckduckgo", "exa-free"]);
        assert_eq!(ids(&[("MINUS_WEB_SEARCH", "duckduckgo")]), ["duckduckgo"]);
        assert_eq!(ids(&[("MINUS_WEB_SEARCH", "duckduckgo, tavily"), ("TAVILY_API_KEY", "k")]), ["duckduckgo", "tavily"]);
        assert_eq!(ids(&[("TAVILY_API_KEY", "a\"\nurl = x")]), ["duckduckgo", "exa-free"], "anahtar curl ayarına satır ekleyemez");
    }

    #[test]
    fn a_blocked_source_does_not_stop_the_search_and_rests_afterwards() {
        let cooldown = Cooldown::default();
        let list = sources(env(&[]));
        let asked = std::cell::RefCell::new(Vec::new());
        let ask = |source: Source, _: &str| {
            asked.borrow_mut().push(source);
            if source == Source::DuckDuckGo { Err("engel".to_string()) } else { Ok(hit(source)) }
        };
        for _ in 0..2 {
            assert_eq!(search_with(&cooldown, &list, ask, "rust", 5).unwrap()[0]["source"], "exa-free");
        }
        assert_eq!(*asked.borrow(), [Source::DuckDuckGo, Source::ExaFree, Source::ExaFree]);
        let all_fail = search_with(&cooldown, &list, |_, _| Err("yok".into()), "rust", 5).unwrap_err();
        assert!(all_fail.contains("duckduckgo: yok") && all_fail.contains("exa-free: yok"), "{all_fail}");
        assert!(search_with(&cooldown, &list, |_, _| Ok(Vec::new()), "rust", 5).unwrap().is_empty(), "sonuçsuz arama hata değildir");
    }

    #[test]
    fn every_api_answer_gets_the_same_shape() {
        let cases = [
            (Source::Tavily, r#"{"results":[{"title":"Başlık","url":"https://a.test/1","content":"özet"},{"title":"x","url":"javascript:1"}]}"#.to_string()),
            (Source::Brave, r#"{"type":"search","web":{"results":[{"title":"<strong>Başlık</strong>","url":"https://a.test/1","description":"özet"}]}}"#.to_string()),
            (Source::Exa, r#"{"results":[{"title":"Başlık","url":"https://a.test/1","highlights":["özet"]}]}"#.to_string()),
            (Source::ExaFree, format!("event: message\ndata: {}\n\n", json!({"jsonrpc":"2.0","id":1,"result":{"content":[{"type":"text","text":"Title: Başlık\nURL: https://a.test/1\nPublished: 2026\nHighlights:\nözet"}]}}))),
        ];
        for (source, body) in cases {
            let found = parse_api_answer(source, &body, 5).unwrap();
            assert_eq!(found, [json!({ "title": "Başlık", "href": "https://a.test/1", "snippet": "özet", "source": source.id() })], "{source:?}");
        }
        assert!(parse_api_answer(Source::Brave, r#"{"type":"search"}"#, 5).unwrap().is_empty());
        assert!(parse_api_answer(Source::Tavily, r#"{"detail":"bad key"}"#, 5).is_err());
        let limited = r#"{"jsonrpc":"2.0","id":1,"result":{"isError":true,"content":[{"type":"text","text":"rate limit"}]}}"#;
        assert_eq!(parse_api_answer(Source::ExaFree, limited, 5).unwrap_err(), "rate limit");
    }

    #[test]
    fn the_model_sees_short_lines_and_no_ads() {
        let html = r#"<a class="result__a" href="https://duckduckgo.com/y.js?ad_domain=x">Reklam</a><a class="result__a" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Fa.test%2F">Gerçek</a><a class="result__snippet" href="x">özet</a>"#;
        let found = parse_ddg_html(html, 5);
        assert_eq!(render_results("q", &found), "1. Gerçek\nhttps://a.test/\nözet");
        assert!(render_results("q", &[]).contains("bulunamadı"));
    }
}

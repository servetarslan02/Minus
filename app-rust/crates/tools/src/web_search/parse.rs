//! Kaynak yanıtlarını sonuçlara çevirir.

use super::*;

pub(super) fn read_api_answer(source: Source, status: u16, body: &str, max_results: usize) -> Result<Vec<Value>, Failure> {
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
pub(super) fn parse_api_answer(source: Source, body: &str, max_results: usize) -> Result<Vec<Value>, Failure> {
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
pub(super) fn mcp_text(body: &str) -> Result<String, Failure> {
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

pub(super) fn parse_exa_text(text: &str, item: impl Fn(&str, &str, &str) -> Option<Value>) -> Result<Vec<Value>, Failure> {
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

/// Sonuçlar ve nereden geldikleri.
#[derive(Debug)]
pub struct Found {
    pub results: Vec<Value>,
    /// Ör. `DuckDuckGo` ya da `Exa (yedek; DuckDuckGo aramayı geçici olarak engelledi)`.
    pub source: String,
}

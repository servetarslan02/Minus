//! Arama kaynakları ve istek biçimleri.

use super::*;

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
    pub(super) const ALL: [Self; 5] = [Self::Tavily, Self::Brave, Self::Exa, Self::DuckDuckGo, Self::ExaFree];

    pub(super) fn id(self) -> &'static str {
        match self {
            Self::Tavily => "tavily",
            Self::Brave => "brave",
            Self::Exa => "exa",
            Self::DuckDuckGo => "duckduckgo",
            Self::ExaFree => "exa-free",
        }
    }

    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Tavily => "Tavily",
            Self::Brave => "Brave",
            Self::Exa | Self::ExaFree => "Exa",
            Self::DuckDuckGo => "DuckDuckGo",
        }
    }

    pub(super) fn key_name(self) -> Option<&'static str> {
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
pub(super) fn sources(env: impl Fn(&str) -> Option<String>, backup: bool) -> Vec<(Source, String)> {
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

pub(super) fn ask(source: Source, key: &str, query: &str, max_results: usize, limit: Duration) -> Result<Vec<Value>, Failure> {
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

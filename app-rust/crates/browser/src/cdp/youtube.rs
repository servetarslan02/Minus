//! YouTube videosunun altyazısı. Sayfadaki altyazı adresi artık boş yanıt veriyor; `youtube-transcript-api` projesi gibi
//! oynatıcı ucuna Android istemcisi olarak sorulur.

use crate::{decode_html_entities, read_response_text_limited, WebAccessPolicy};
use reqwest::{Client, Method, Url};
use serde_json::{json, Value};
use std::time::Duration;

const PLAYER: &str = "https://www.youtube.com/youtubei/v1/player?prettyPrint=false";
/// Yazı bu aralıklarla paragraflara bölünür ve her paragrafın başına zamanı konur.
const PARAGRAPH_SECS: f64 = 30.0;

pub struct Transcript {
    pub video_id: String,
    pub title: String,
    pub author: String,
    /// Ör. `tr` ya da `en, otomatik`.
    pub language: String,
    pub text: String,
}

/// Bağlantı tek bir YouTube videosunu gösteriyorsa videonun kimliği.
pub fn youtube_video_id(raw_url: &str) -> Option<String> {
    let url = Url::parse(raw_url.trim()).ok().filter(|u| matches!(u.scheme(), "http" | "https"))?;
    let host = url.host_str()?.trim_end_matches('.').to_ascii_lowercase();
    let mut path = url.path_segments()?;
    let id = if host == "youtu.be" {
        path.next()?.to_string()
    } else if host == "youtube.com" || host.ends_with(".youtube.com") {
        match path.next()? {
            "watch" => url.query_pairs().find(|(k, _)| k == "v")?.1.into_owned(),
            "shorts" | "live" | "embed" => path.next()?.to_string(),
            _ => return None,
        }
    } else {
        return None;
    };
    (id.len() == 11 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')).then_some(id)
}

pub async fn fetch_youtube_transcript(video_url: &str) -> Result<Transcript, String> {
    let id = youtube_video_id(video_url).ok_or("Bu bağlantı bir YouTube videosu değil.")?;
    let ask = json!({ "context": { "client": { "clientName": "ANDROID", "clientVersion": "20.10.38" } }, "videoId": id });
    let answer = request(Method::POST, PLAYER, Some(&ask)).await?;
    let player: Value = serde_json::from_str(&answer).map_err(|_| "YouTube yanıtı okunamadı.")?;
    let detail = |key: &str| player["videoDetails"][key].as_str().unwrap_or("").trim().to_string();
    let (language, captions) = pick_captions(&player).map_err(|e| format!("{e} ({})", detail("title")).replace(" ()", ""))?;
    let text = captions_to_text(&request(Method::GET, &captions, None).await?);
    if text.is_empty() {
        return Err("YouTube altyazıyı boş gönderdi.".into());
    }
    Ok(Transcript { video_id: id, title: detail("title"), author: detail("author"), language, text })
}

async fn request(method: Method, url: &str, body: Option<&Value>) -> Result<String, String> {
    let policy = WebAccessPolicy { allowed_domains: vec!["youtube.com".into()], ..WebAccessPolicy::for_public_web() };
    let mut client = Client::builder().redirect(reqwest::redirect::Policy::none()).timeout(Duration::from_secs(15));
    if let Some((host, addrs)) = policy.check_url_and_resolve(url).await? {
        client = client.resolve_to_addrs(&host, &addrs);
    }
    let mut request = client.build().map_err(|e| e.to_string())?.request(method, url);
    if let Some(body) = body {
        request = request.json(body);
    }
    let answer = request.send().await.map_err(|e| format!("YouTube'a bağlanılamadı: {}", e.without_url()))?;
    if !answer.status().is_success() {
        return Err(format!("YouTube HTTP {} döndürdü.", answer.status()));
    }
    read_response_text_limited(answer, 8 * 1024 * 1024).await
}

/// Altyazının dili ve adresi. Türkçe önce gelir, sonra videonun kendi dili; elle yazılan, otomatik olandan önce gelir.
fn pick_captions(player: &Value) -> Result<(String, String), String> {
    let status = &player["playabilityStatus"];
    if status["status"].as_str().is_some_and(|s| s != "OK") {
        return Err(format!("YouTube videoyu açmadı: {}", status["reason"].as_str().unwrap_or("neden belirtilmedi")));
    }
    let tracks = player["captions"]["playerCaptionsTracklistRenderer"]["captionTracks"].as_array().map(Vec::as_slice).unwrap_or_default();
    let language = |t: &Value| t["languageCode"].as_str().unwrap_or("").to_string();
    let automatic = |t: &Value| t["kind"] == "asr";
    // Otomatik altyazı videoda konuşulan dildedir.
    let spoken = tracks.iter().find(|t| automatic(t)).map(language);
    let rank = |t: &Value| {
        let lang = language(t);
        let preferred = if lang.starts_with("tr") { 0 } else if spoken.as_ref() == Some(&lang) { 1 } else if lang.starts_with("en") { 2 } else { 3 };
        (preferred, automatic(t))
    };
    let track = tracks.iter().filter(|t| t["baseUrl"].is_string()).min_by_key(|t| rank(t)).ok_or("Bu videonun altyazısı yok.")?;
    let name = if automatic(track) { format!("{}, otomatik", language(track)) } else { language(track) };
    Ok((name, track["baseUrl"].as_str().unwrap_or_default().replace("&fmt=srv3", "")))
}

/// `<text start="1.2" dur="2">…</text>` satırlarını zaman damgalı paragraflara çevirir.
fn captions_to_text(xml: &str) -> String {
    let mut out = String::new();
    let mut opened: Option<f64> = None;
    for cue in xml.split("<text ").skip(1) {
        let Some((head, rest)) = cue.split_once('>') else { continue };
        let start: f64 = head.split_once("start=\"").and_then(|(_, r)| r.split('"').next()).and_then(|s| s.parse().ok()).unwrap_or(0.0);
        // Metin iki kez kaçışlanmış gelir (`&amp;#39;`), içinde biçim etiketi de olabilir.
        let once = decode_html_entities(rest.split("</text>").next().unwrap_or(""));
        let words = decode_html_entities(&without_tags(&once)).split_whitespace().collect::<Vec<_>>().join(" ");
        if words.is_empty() {
            continue;
        }
        if opened.is_none_or(|at| start - at >= PARAGRAPH_SECS) {
            opened = Some(start);
            let secs = start as u64;
            let clock = if secs >= 3600 { format!("{}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60) } else { format!("{:02}:{:02}", secs / 60, secs % 60) };
            out.push_str(&format!("{}[{clock}]", if out.is_empty() { "" } else { "\n" }));
        }
        out.push(' ');
        out.push_str(&words);
    }
    out
}

/// Yalnız harfle ya da `/` ile başlayan `<…>` etikettir; "3 < 5" yazı olarak kalır.
fn without_tags(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('<') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let tag = rest[1..].starts_with(|c: char| c.is_ascii_alphabetic() || c == '/');
        match rest.find('>').filter(|_| tag) {
            Some(end) => rest = &rest[end + 1..],
            None => {
                out.push('<');
                rest = &rest[1..];
            }
        }
    }
    out + rest
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_links_to_one_video_are_taken() {
        for url in ["https://www.youtube.com/watch?list=x&v=jNQXAC9IVRw&t=5", "https://youtu.be/jNQXAC9IVRw?si=a", "https://m.youtube.com/shorts/jNQXAC9IVRw", "https://youtube.com/live/jNQXAC9IVRw"] {
            assert_eq!(youtube_video_id(url).as_deref(), Some("jNQXAC9IVRw"), "{url}");
        }
        for url in ["https://evil-youtube.com/watch?v=jNQXAC9IVRw", "https://www.youtube.com/@kanal", "https://www.youtube.com/watch?v=../../x", "file:///watch?v=jNQXAC9IVRw", "https://youtu.be/"] {
            assert_eq!(youtube_video_id(url), None, "{url}");
        }
    }

    #[test]
    fn turkish_then_the_spoken_language_then_written_over_automatic() {
        let track = |lang: &str, auto: bool| json!({ "languageCode": lang, "kind": if auto { json!("asr") } else { Value::Null }, "baseUrl": format!("https://www.youtube.com/api/timedtext?lang={lang}&auto={auto}&fmt=srv3") });
        let pick = |tracks: Vec<Value>| pick_captions(&json!({ "playabilityStatus": { "status": "OK" }, "captions": { "playerCaptionsTracklistRenderer": { "captionTracks": tracks } } }));
        assert_eq!(pick(vec![track("de", false), track("en", true), track("en", false)]).unwrap(), ("en".into(), "https://www.youtube.com/api/timedtext?lang=en&auto=false".into()));
        assert_eq!(pick(vec![track("en", false), track("tr", true)]).unwrap().0, "tr, otomatik");
        assert_eq!(pick(vec![track("en", false), track("ja", true)]).unwrap().0, "ja, otomatik");
        assert!(pick(vec![]).unwrap_err().contains("altyazısı yok"));
        let closed = json!({ "playabilityStatus": { "status": "LOGIN_REQUIRED", "reason": "Yaş sınırı" } });
        assert!(pick_captions(&closed).unwrap_err().contains("Yaş sınırı"));
    }

    #[test]
    fn captions_become_timed_paragraphs() {
        let xml = r#"<?xml version="1.0"?><transcript><text start="1.36" dur="1">We&amp;#39;re &lt;i&gt;no&lt;/i&gt; strangers</text><text start="5" dur="1">3 &amp;lt; 5
olur</text><text start="6" dur="1"> </text><text start="3725.5" dur="2">son</text></transcript>"#;
        assert_eq!(captions_to_text(xml), "[00:01] We're no strangers 3 < 5 olur\n[1:02:05] son");
        assert_eq!(captions_to_text(""), "");
        assert_eq!(captions_to_text("<text start=\"1\" <text bozuk"), "");
    }

    #[tokio::test]
    async fn other_sites_are_refused_without_a_request() {
        assert!(fetch_youtube_transcript("https://ornek.invalid/video").await.is_err());
        assert!(request(Method::GET, "https://ornek.invalid/api/timedtext", None).await.is_err());
    }
}

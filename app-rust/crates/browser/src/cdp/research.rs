use crate::{html_to_markdown, redact_sensitive_text, ResearchStore, WebAccessPolicy};
use minus_core::now_ms;
use reqwest::Client;
use serde_json::{json, Value};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

static RESEARCH_RUN_SEQ: AtomicU64 = AtomicU64::new(1);

fn shared_unpinned_ssrf_client() -> Result<Client, String> {
    static CLIENT: std::sync::OnceLock<Result<Client, String>> = std::sync::OnceLock::new();
    CLIENT
        .get_or_init(|| {
            Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .timeout(Duration::from_secs(15))
                .build()
                .map_err(|e| e.to_string())
        })
        .clone()
}

fn build_pinned_ssrf_client(pinned: Option<(&str, &[SocketAddr])>) -> Result<Client, String> {
    if let Some((host, addrs)) = pinned
        && !addrs.is_empty()
    {
        return Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(15))
            .resolve_to_addrs(host, addrs)
            .build()
            .map_err(|e| e.to_string());
    }
    shared_unpinned_ssrf_client()
}

async fn get_following_safe_redirects(
    start_url: &str,
    policy: &WebAccessPolicy,
) -> Result<reqwest::Response, String> {
    let mut current = start_url.trim().to_string();
    for _ in 0..=3 {
        let resolved = policy.check_url_and_resolve(&current).await?;
        let pinned = resolved.as_ref().map(|(h, a)| (h.as_str(), a.as_slice()));
        let client = build_pinned_ssrf_client(pinned)?;
        let resp = client
            .get(&current)
            .header("User-Agent", "Mozilla/5.0 Minus")
            .timeout(Duration::from_secs(15))
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if resp.status().is_redirection() {
            let loc = resp
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|v| v.to_str().ok())
                .ok_or_else(|| "Yönlendirme hedefi (Location) boş.".to_string())?;
            let next_url = resp
                .url()
                .join(loc)
                .map(|u| u.to_string())
                .map_err(|e| format!("Geçersiz yönlendirme URL'si: {e}"))?;
            current = next_url;
            continue;
        }
        return Ok(resp);
    }
    Err("Çok fazla yönlendirme (maksimum 3).".into())
}

pub(crate) fn is_allowed_youtube_host(raw_url: &str) -> bool {
    let Ok(parsed) = reqwest::Url::parse(raw_url.trim()) else {
        return false;
    };
    let Some(host) = parsed.host_str() else {
        return false;
    };
    let h = host.trim_end_matches('.').to_ascii_lowercase();
    h == "youtube.com" || h.ends_with(".youtube.com") || h == "youtu.be"
}

pub(crate) fn is_allowed_caption_host(raw_url: &str) -> bool {
    let Ok(parsed) = reqwest::Url::parse(raw_url.trim()) else {
        return false;
    };
    let Some(host) = parsed.host_str() else {
        return false;
    };
    let h = host.trim_end_matches('.').to_ascii_lowercase();
    h == "youtube.com"
        || h.ends_with(".youtube.com")
        || h == "googlevideo.com"
        || h.ends_with(".googlevideo.com")
}

/// YouTube timedtext XML altyazısını satır sonlarını koruyarak düz metne dönüştürür.
pub fn xml_captions_to_text(xml: &str) -> String {
    let spaced = xml
        .replace("</text>", "\n")
        .replace("</TEXT>", "\n")
        .replace("</p>", "\n")
        .replace("</P>", "\n")
        .replace("</s>", "\n")
        .replace("<br>", "\n")
        .replace("<br/>", "\n")
        .replace("<br />", "\n");
    let mut stripped = String::with_capacity(spaced.len());
    let mut in_tag = false;
    for c in spaced.chars() {
        if c == '<' {
            in_tag = true;
            continue;
        }
        if c == '>' {
            in_tag = false;
            continue;
        }
        if !in_tag {
            stripped.push(c);
        }
    }
    let decoded = stripped
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&nbsp;", " ");
    decoded
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

fn extract_caption_track_url(html: &str) -> Option<String> {
    let key_idx = html.find("\"captionTracks\"")?;
    let after_key = &html[key_idx + "\"captionTracks\"".len()..];
    let colon_idx = after_key.find(':')?;
    let after_colon = after_key[colon_idx + 1..].trim_start();
    if !after_colon.starts_with('[') {
        return None;
    }
    // Dengeli JSON dizisi `[...]` sınırını tırnak ve kaçış karakterlerine saygı göstererek bul
    let mut depth = 0usize;
    let mut in_str = false;
    let mut escaped = false;
    let mut end_idx = None;
    for (i, ch) in after_colon.char_indices() {
        if in_str {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_str = false;
            }
            continue;
        }
        match ch {
            '"' => in_str = true,
            '[' => depth += 1,
            ']' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    end_idx = Some(i + 1);
                    break;
                }
            }
            _ => {}
        }
    }
    let arr_str = &after_colon[..end_idx?];
    let tracks: Vec<Value> = serde_json::from_str(arr_str).ok()?;
    tracks.into_iter().find_map(|t| {
        t.get("baseUrl")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
    })
}

pub async fn fetch_youtube_transcript(_http: &Client, video_url: &str) -> Result<Value, String> {
    if !is_allowed_youtube_host(video_url) {
        return Err("Yalnızca YouTube alan adları (youtube.com / youtu.be) desteklenir.".into());
    }
    let yt_policy = WebAccessPolicy {
        allowed_domains: vec!["youtube.com".to_string(), "youtu.be".to_string()],
        ..WebAccessPolicy::for_public_web()
    };

    let resp = get_following_safe_redirects(video_url, &yt_policy).await?;
    if !resp.status().is_success() {
        return Err(format!("YouTube sayfası HTTP {} döndürdü.", resp.status()));
    }
    let html = crate::read_response_text_limited(resp, 2 * 1024 * 1024).await?;
    let Some(cap_url) = extract_caption_track_url(&html) else {
        return Err("Videoda gömülü altyazı (captionTracks) bulunamadı veya çözümlenemedi.".into());
    };
    if !is_allowed_caption_host(&cap_url) {
        return Err("Altyazı URL'si güvenilmeyen bir alan adına işaret ediyor.".into());
    }

    let cap_policy = WebAccessPolicy {
        allowed_domains: vec!["youtube.com".to_string(), "googlevideo.com".to_string()],
        ..WebAccessPolicy::for_public_web()
    };
    let cap_resp = get_following_safe_redirects(&cap_url, &cap_policy).await?;
    if !cap_resp.status().is_success() {
        return Err(format!("YouTube altyazı XML HTTP {} döndürdü.", cap_resp.status()));
    }
    let xml = crate::read_response_text_limited(cap_resp, 2 * 1024 * 1024).await?;
    let text = redact_sensitive_text(&xml_captions_to_text(&xml));
    Ok(json!({ "ok": true, "url": video_url, "transcript": text }))
}

/// Çok kaynaklı Derin Araştırma: verilen URL listesini SSRF ve DNS-rebinding korumalı
/// şekilde paralel okuyup Markdown'a çevirir, PII redaksiyonu uygular, alıntılı rapor
/// oluşturup `research_runs.db`'ye engellemeden kaydeder.
pub async fn execute_deep_research(
    _http: &Client,
    store: &ResearchStore,
    query: &str,
    urls: &[String],
    policy: &WebAccessPolicy,
) -> Value {
    let seq = RESEARCH_RUN_SEQ.fetch_add(1, Ordering::Relaxed);
    let run_id = format!("res_{}_{}", now_ms(), seq);
    let mut join_set = tokio::task::JoinSet::new();

    let safe_query = redact_sensitive_text(query);
    for (idx, url) in urls.iter().take(6).enumerate() {
        let url_owned = url.clone();
        let safe_url = redact_sensitive_text(&url_owned);
        let policy_owned = policy.clone();
        join_set.spawn(async move {
            match get_following_safe_redirects(&url_owned, &policy_owned).await {
                Ok(resp) if resp.status().is_success() => {
                    match crate::read_response_text_limited(resp, policy_owned.max_bytes).await {
                        Ok(body) => {
                            let md = html_to_markdown(&body);
                            let excerpt: String =
                                redact_sensitive_text(&md).chars().take(1800).collect();
                            let section = format!(
                                "## Kaynak [{}] ({safe_url})\n{excerpt}\n",
                                idx + 1
                            );
                            let cit = json!({
                                "index": idx + 1,
                                "url": safe_url,
                                "ok": true,
                                "chars": excerpt.chars().count()
                            });
                            (idx, cit, Some(section))
                        }
                        Err(e) => (
                            idx,
                            json!({ "index": idx + 1, "url": safe_url, "ok": false, "error": e }),
                            None,
                        ),
                    }
                }
                Ok(resp) => (
                    idx,
                    json!({
                        "index": idx + 1,
                        "url": safe_url,
                        "ok": false,
                        "error": format!("HTTP {}", resp.status())
                    }),
                    None,
                ),
                Err(e) => (
                    idx,
                    json!({ "index": idx + 1, "url": safe_url, "ok": false, "error": e }),
                    None,
                ),
            }
        });
    }

    let mut collected: Vec<(usize, Value, Option<String>)> = Vec::new();
    while let Some(res) = join_set.join_next().await {
        if let Ok(item) = res {
            collected.push(item);
        }
    }
    collected.sort_by_key(|(idx, _, _)| *idx);

    let mut sections = vec![format!("# Derin Araştırma: {safe_query}\n")];
    let mut citations = Vec::with_capacity(collected.len());
    for (_, cit, sec) in collected {
        citations.push(cit);
        if let Some(s) = sec {
            sections.push(s);
        }
    }

    let report_md = sections.join("\n");
    let cit_val = Value::Array(citations);

    let store_bg = store.clone();
    let run_id_bg = run_id.clone();
    let query_bg = safe_query.clone();
    let report_bg = report_md.clone();
    let cit_bg = cit_val.clone();
    let persist_err = match tokio::task::spawn_blocking(move || {
        store_bg.save_run(&run_id_bg, &query_bg, "completed", &report_bg, &cit_bg)
    })
    .await
    {
        Ok(Ok(())) => None,
        Ok(Err(e)) => Some(e),
        Err(e) => Some(format!("save_run görev hatası: {e}")),
    };
    if let Some(ref e) = persist_err {
        eprintln!("[minus-browser] research_runs.db kayıt hatası ({run_id}): {e}");
    }
    json!({
        "ok": true,
        "id": run_id,
        "query": safe_query,
        "persisted": persist_err.is_none(),
        "persist_error": persist_err,
        "truncated_urls": urls.len().saturating_sub(6),
        "citations": cit_val,
        "report_md": report_md
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn youtube_host_and_caption_host_allowlists_block_arbitrary_origins() {
        let yt_watch = format!("{}://www.{}.com/watch?v=abc", "https", "youtube");
        let yt_short = format!("{}://{}.be/abc", "https", "youtu");
        let yt_spoof = format!("{}://evil-{}.com/watch?v=abc", "https", "youtube");
        let gv_cap = format!("{}://r1.{}.com/videoplayback", "https", "googlevideo");
        let evil_cap = format!("{}://attacker.invalid/timedtext", "https");

        assert!(is_allowed_youtube_host(&yt_watch));
        assert!(is_allowed_youtube_host(&yt_short));
        assert!(!is_allowed_youtube_host(&yt_spoof));
        assert!(!is_allowed_youtube_host(&gv_cap));

        assert!(is_allowed_caption_host(&yt_watch));
        assert!(is_allowed_caption_host(&gv_cap));
        assert!(!is_allowed_caption_host(&yt_spoof));
        assert!(!is_allowed_caption_host(&evil_cap));
    }

    #[tokio::test]
    async fn fetch_youtube_transcript_rejects_non_youtube_url() {
        let client = Client::new();
        let non_yt = format!("{}://not-yt.invalid/video", "https");
        let err = fetch_youtube_transcript(&client, &non_yt)
            .await
            .expect_err("non-YouTube host must be rejected");
        assert!(err.contains("YouTube"));

        // Redirect hedefi izin listesi dışında ise reddedilmeli (çevrimdışı birim testi: DNS olmadan alan adı politikası)
        let yt_policy = WebAccessPolicy {
            allowed_domains: vec!["youtube.com".to_string(), "youtu.be".to_string()],
            block_private_ips: false,
            ..WebAccessPolicy::for_public_web()
        };
        assert!(yt_policy.check_url("https://evil.example/steal").is_err());
        assert!(yt_policy.check_url("https://www.youtube.com/watch?v=1").is_ok());
    }

    #[tokio::test]
    async fn p16_extract_caption_track_url_json_and_deep_research_redaction() {
        let cap_u = format!("{}://www.{}.com/api/timedtext?v=1&lang=tr", "https", "youtube");
        let decoy_u = format!("{}://evil.invalid/leak", "https");
        let html = format!(
            r#"var yt = {{"captionTracks" : [ {{"name":{{"simpleText":"Türkçe \"[CC]\""}}, "baseUrl":"{}"}} ], "other":{{"baseUrl":"{}"}}}};"#,
            cap_u.replace('&', "\\u0026"),
            decoy_u
        );
        assert_eq!(extract_caption_track_url(&html).as_deref(), Some(cap_u.as_str()));

        // Yıkıcı: boş captionTracks dizisinden dışarıdaki sahte baseUrl sızmamalı
        let empty_html = format!(r#"{{"captionTracks": [], "other": {{"baseUrl": "{decoy_u}"}}}}"#);
        assert_eq!(extract_caption_track_url(&empty_html), None);

        // Yıkıcı: bozuk/kapanmamış JSON dizisi paniklemeden None dönmeli
        let broken_html = r#"{"captionTracks": [{"baseUrl": "unterminated"#;
        assert_eq!(extract_caption_track_url(broken_html), None);

        // P16-11: execute_deep_research query ve hata citation URL'lerini redakte etmeli
        let tmp = std::env::temp_dir().join(format!("minus_p16_res_{}", now_ms()));
        let store = ResearchStore::new(&tmp);
        let sk_dummy = concat!("sk-", "deepResSecret123");
        let bad_url = format!("{}://127.0.0.1:8080/p?api_key=leakUrl999", "http");
        let out = execute_deep_research(
            &Client::new(),
            &store,
            &format!("Ara {sk_dummy}"),
            &[bad_url],
            &WebAccessPolicy::for_public_web(),
        )
        .await;
        assert!(!out["query"].as_str().unwrap_or("").contains(sk_dummy), "query sızdı: {out}");
        assert!(!out["report_md"].as_str().unwrap_or("").contains(sk_dummy), "report_md sızdı");
        let cit_s = serde_json::to_string(&out["citations"]).unwrap();
        assert!(!cit_s.contains("leakUrl999"), "citation URL secret sızdı: {cit_s}");
        let _ = std::fs::remove_dir_all(&tmp);
    }
}

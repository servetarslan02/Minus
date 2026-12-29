use crate::{html_to_markdown, redact_sensitive_text, ResearchStore, WebAccessPolicy};
use minus_core::now_ms;
use reqwest::Client;
use serde_json::{json, Value};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

static RESEARCH_RUN_SEQ: AtomicU64 = AtomicU64::new(1);

fn build_pinned_ssrf_client(pinned: Option<(&str, &[SocketAddr])>) -> Result<Client, String> {
    let mut builder = Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(15));
    if let Some((host, addrs)) = pinned
        && !addrs.is_empty()
    {
        builder = builder.resolve_to_addrs(host, addrs);
    }
    builder.build().map_err(|e| e.to_string())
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

pub async fn fetch_youtube_transcript(_http: &Client, video_url: &str) -> Result<Value, String> {
    if !is_allowed_youtube_host(video_url) {
        return Err("Yalnızca YouTube alan adları (youtube.com / youtu.be) desteklenir.".into());
    }
    let policy = WebAccessPolicy::for_public_web();

    let resp = get_following_safe_redirects(video_url, &policy).await?;
    if !resp.status().is_success() {
        return Err(format!("YouTube sayfası HTTP {} döndürdü.", resp.status()));
    }
    let html = crate::read_response_text_limited(resp, 2 * 1024 * 1024).await?;
    let marker = "\"captionTracks\":[";
    let Some(pos) = html.find(marker) else {
        return Err("Videoda gömülü altyazı (captionTracks) bulunamadı.".into());
    };
    let slice = &html[pos + marker.len()..];
    let url_marker = "\"baseUrl\":\"";
    let Some(upos) = slice.find(url_marker) else {
        return Err("Altyazı bağlantısı çözümlenemedi.".into());
    };
    let rest = &slice[upos + url_marker.len()..];
    let Some(uend) = rest.find('"') else {
        return Err("Altyazı URL sonu bulunamadı.".into());
    };
    let cap_url = rest[..uend].replace("\\u0026", "&").replace("\\/", "/");
    if !is_allowed_caption_host(&cap_url) {
        return Err("Altyazı URL'si güvenilmeyen bir alan adına işaret ediyor.".into());
    }

    let cap_resp = get_following_safe_redirects(&cap_url, &policy).await?;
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

    for (idx, url) in urls.iter().take(6).enumerate() {
        let url_owned = url.clone();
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
                                "## Kaynak [{}] ({url_owned})\n{excerpt}\n",
                                idx + 1
                            );
                            let cit = json!({
                                "index": idx + 1,
                                "url": url_owned,
                                "ok": true,
                                "chars": excerpt.chars().count()
                            });
                            (idx, cit, Some(section))
                        }
                        Err(e) => (
                            idx,
                            json!({ "index": idx + 1, "url": url_owned, "ok": false, "error": e }),
                            None,
                        ),
                    }
                }
                Ok(resp) => (
                    idx,
                    json!({
                        "index": idx + 1,
                        "url": url_owned,
                        "ok": false,
                        "error": format!("HTTP {}", resp.status())
                    }),
                    None,
                ),
                Err(e) => (
                    idx,
                    json!({ "index": idx + 1, "url": url_owned, "ok": false, "error": e }),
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

    let mut sections = vec![format!("# Derin Araştırma: {query}\n")];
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
    let query_bg = query.to_string();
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
        "query": query,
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
    }
}

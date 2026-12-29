use crate::{html_to_markdown, redact_sensitive_text, ResearchStore, WebAccessPolicy};
use minus_core::now_ms;
use reqwest::Client;
use serde_json::{json, Value};
use std::time::Duration;

fn build_ssrf_safe_client() -> Result<Client, String> {
    Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| e.to_string())
}

async fn get_following_safe_redirects(
    client: &Client,
    start_url: &str,
    policy: &WebAccessPolicy,
) -> Result<reqwest::Response, String> {
    let mut current = start_url.trim().to_string();
    for _ in 0..=3 {
        policy.check_url(&current)?;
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
    let policy = WebAccessPolicy::for_public_web();
    policy.check_url(video_url)?;
    let safe_client = build_ssrf_safe_client()?;

    let resp = get_following_safe_redirects(&safe_client, video_url, &policy).await?;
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
    policy.check_url(&cap_url)?;

    let cap_resp = get_following_safe_redirects(&safe_client, &cap_url, &policy).await?;
    if !cap_resp.status().is_success() {
        return Err(format!("YouTube altyazı XML HTTP {} döndürdü.", cap_resp.status()));
    }
    let xml = crate::read_response_text_limited(cap_resp, 2 * 1024 * 1024).await?;
    let text = xml_captions_to_text(&xml);
    Ok(json!({ "ok": true, "url": video_url, "transcript": text }))
}

/// Çok kaynaklı Derin Araştırma: verilen URL listesini SSRF korumalı şekilde okuyup
/// Markdown'a çevirir, PII redaksiyonu uygular, alıntılı rapor oluşturup `research_runs.db`'ye kaydeder.
pub async fn execute_deep_research(
    _http: &Client,
    store: &ResearchStore,
    query: &str,
    urls: &[String],
    policy: &WebAccessPolicy,
) -> Value {
    let run_id = format!("res_{}", now_ms());
    let mut citations = Vec::new();
    let mut sections = vec![format!("# Derin Araştırma: {query}\n")];
    let safe_client = match build_ssrf_safe_client() {
        Ok(c) => c,
        Err(e) => return json!({ "ok": false, "error": e }),
    };

    for (idx, url) in urls.iter().take(6).enumerate() {
        if let Err(e) = policy.check_url(url) {
            citations.push(json!({ "index": idx + 1, "url": url, "ok": false, "error": e }));
            continue;
        }
        match get_following_safe_redirects(&safe_client, url, policy).await {
            Ok(resp) if resp.status().is_success() => {
                let body = crate::read_response_text_limited(resp, policy.max_bytes)
                    .await
                    .unwrap_or_default();
                let md = html_to_markdown(&body);
                let excerpt: String = redact_sensitive_text(&md).chars().take(1800).collect();
                sections.push(format!("## Kaynak [{}] ({url})\n{excerpt}\n", idx + 1));
                citations.push(json!({ "index": idx + 1, "url": url, "ok": true, "chars": excerpt.chars().count() }));
            }
            Ok(resp) => {
                citations.push(json!({ "index": idx + 1, "url": url, "ok": false, "error": format!("HTTP {}", resp.status()) }));
            }
            Err(e) => {
                citations.push(json!({ "index": idx + 1, "url": url, "ok": false, "error": e }));
            }
        }
    }

    let report_md = sections.join("\n");
    let cit_val = Value::Array(citations);
    let persist_err = store
        .save_run(&run_id, query, "completed", &report_md, &cit_val)
        .err();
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

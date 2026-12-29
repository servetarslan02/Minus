use crate::{html_to_markdown, redact_sensitive_text, ResearchStore, WebAccessPolicy};
use minus_core::now_ms;
use reqwest::Client;
use serde_json::{json, Value};
use std::time::Duration;

pub async fn fetch_youtube_transcript(http: &Client, video_url: &str) -> Result<Value, String> {
    let low = video_url.trim().to_ascii_lowercase();
    if !(low.starts_with("http://") || low.starts_with("https://")) {
        return Err("Yalnızca http:// veya https:// video adreslerine izin verilir.".into());
    }
    let resp = http
        .get(video_url.trim())
        .header("User-Agent", "Mozilla/5.0 Minus")
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!("YouTube sayfası HTTP {} döndürdü.", resp.status()));
    }
    let html = resp.text().await.map_err(|e| e.to_string())?;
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
    let cap_url = rest[..uend].replace("\\u0026", "&");
    let cap_resp = http
        .get(&cap_url)
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !cap_resp.status().is_success() {
        return Err(format!("YouTube altyazı XML HTTP {} döndürdü.", cap_resp.status()));
    }
    let xml = cap_resp.text().await.map_err(|e| e.to_string())?;
    let text = html_to_markdown(&xml);
    Ok(json!({ "ok": true, "url": video_url, "transcript": text }))
}

/// Çok kaynaklı Derin Araştırma: verilen URL listesini okuyup Markdown'a çevirir,
/// PII redaksiyonu uygular, alıntılı rapor oluşturup `research_runs.db`'ye kaydeder.
pub async fn execute_deep_research(
    http: &Client,
    store: &ResearchStore,
    query: &str,
    urls: &[String],
    policy: &WebAccessPolicy,
) -> Value {
    let run_id = format!("res_{}", now_ms());
    let mut citations = Vec::new();
    let mut sections = vec![format!("# Derin Araştırma: {query}\n")];

    for (idx, url) in urls.iter().take(6).enumerate() {
        if let Err(e) = policy.check_url(url) {
            citations.push(json!({ "index": idx + 1, "url": url, "ok": false, "error": e }));
            continue;
        }
        match http
            .get(url)
            .header("User-Agent", "Mozilla/5.0 Minus")
            .timeout(Duration::from_secs(15))
            .send()
            .await
        {
            Ok(resp) if resp.status().is_success() => {
                let body = resp.text().await.unwrap_or_default();
                let md = html_to_markdown(&body);
                let excerpt: String = redact_sensitive_text(&md).chars().take(1800).collect();
                sections.push(format!("## Kaynak [{}] ({url})\n{excerpt}\n", idx + 1));
                citations.push(json!({ "index": idx + 1, "url": url, "ok": true, "chars": excerpt.chars().count() }));
            }
            Ok(resp) => {
                citations.push(json!({ "index": idx + 1, "url": url, "ok": false, "error": format!("HTTP {}", resp.status()) }));
            }
            Err(e) => {
                citations.push(json!({ "index": idx + 1, "url": url, "ok": false, "error": e.to_string() }));
            }
        }
    }

    let report_md = sections.join("\n");
    let cit_val = Value::Array(citations);
    let _ = store.save_run(&run_id, query, "completed", &report_md, &cit_val);
    json!({
        "ok": true,
        "id": run_id,
        "query": query,
        "truncated_urls": urls.len().saturating_sub(6),
        "citations": cit_val,
        "report_md": report_md
    })
}

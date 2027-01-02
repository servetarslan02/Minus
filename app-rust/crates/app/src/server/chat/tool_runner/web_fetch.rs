//! Herkese açık web sayfasını güvenli indirir.

use super::*;

pub(super) const WEB_FETCH_MAX_BYTES: usize = 8 * 1024 * 1024;

pub(crate) fn validate_agent_browser_url(raw_url: &str) -> Result<String, String> {
    let trimmed = raw_url.trim();
    minus_browser::is_safe_browser_navigation_url(trimmed)?;
    if let Some(active_port) = crate::server::actual_web_port()
        && let Ok(parsed) = reqwest::Url::parse(trimmed)
        && let Some(host) = parsed.host_str()
    {
        let h_clean = host.trim_start_matches('[').trim_end_matches(']').trim_end_matches('.').to_ascii_lowercase();
        let is_local = h_clean == "localhost"
            || h_clean.ends_with(".localhost")
            || h_clean.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback() || ip.is_unspecified());
        if is_local && parsed.port_or_known_default() == Some(active_port) {
            return Err(format!("Güvenlik koruması: aktif Minus yerel portuna ({active_port}) tarayıcı erişimi engellendi."));
        }
    }
    Ok(trimmed.to_string())
}

pub(super) fn shared_public_web_client(block_private_ips: bool) -> Result<&'static reqwest::Client, String> {
    use std::net::SocketAddr;
    use std::sync::OnceLock;

    struct PublicDnsResolver;
    impl reqwest::dns::Resolve for PublicDnsResolver {
        fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
            Box::pin(async move {
                let host = name.as_str().to_string();
                let addrs = tokio::net::lookup_host((host.as_str(), 0))
                    .await
                    .map_err(|e| -> Box<dyn std::error::Error + Send + Sync> { Box::new(e) })?;
                let mut safe: Vec<SocketAddr> = Vec::new();
                for addr in addrs {
                    if minus_browser::is_private_or_metadata_ip(addr.ip()) {
                        return Err(Box::new(std::io::Error::new(
                            std::io::ErrorKind::PermissionDenied,
                            format!("SSRF koruması: '{host}' özel/loopback IP ({}) adresine çözümlendi.", addr.ip()),
                        )) as Box<dyn std::error::Error + Send + Sync>);
                    }
                    safe.push(addr);
                }
                if safe.is_empty() {
                    return Err(Box::new(std::io::Error::new(
                        std::io::ErrorKind::NotFound,
                        format!("DNS çözümlemesi boş döndü: {host}"),
                    )) as Box<dyn std::error::Error + Send + Sync>);
                }
                let iter: reqwest::dns::Addrs = Box::new(safe.into_iter());
                Ok(iter)
            })
        }
    }

    static CLIENT_PUBLIC: OnceLock<Result<reqwest::Client, String>> = OnceLock::new();
    static CLIENT_UNFILTERED: OnceLock<Result<reqwest::Client, String>> = OnceLock::new();
    let slot = if block_private_ips {
        &CLIENT_PUBLIC
    } else {
        &CLIENT_UNFILTERED
    };
    let res = slot.get_or_init(|| {
        let mut b = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(20));
        if block_private_ips {
            b = b.dns_resolver(StdArc::new(PublicDnsResolver));
        }
        b.build()
            .map_err(|e| format!("HTTP istemcisi oluşturulamadı: {e}"))
    });
    match res {
        Ok(c) => Ok(c),
        Err(e) => Err(e.clone()),
    }
}

/// `web_fetch_content`: herkese açık sayfanın metni (SSRF korumalı).
pub(crate) async fn fetch_web_page(args: &Value) -> Result<String, String> {
    let url = args.get("url").and_then(|v| v.as_str()).unwrap_or("").trim();
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err("Hata: Geçerli bir http:// veya https:// URL gerekli.".to_string());
    }
    // Video sayfasında okunacak metin yoktur; modele videoda konuşulanlar verilir.
    if minus_browser::youtube_video_id(url).is_some() {
        let video = minus_browser::fetch_youtube_transcript(url).await.map_err(|e| format!("Hata: Videonun yazısı alınamadı. {e}"))?;
        return Ok(format!("# {}\nKanal: {} | Altyazı: {}\n\n{}", video.title, video.author, video.language, video.text));
    }
    let page = fetch_public_web_hop_by_hop(url, &minus_browser::WebAccessPolicy::for_public_web()).await?;
    let status = page.status;
    let text = tokio::task::spawn_blocking(move || read_web_body(&page)).await.map_err(|e| format!("Sayfa okunamadı: {e}"))??;
    if !status.is_success() {
        return Err(truncate_utf8_chars(&format!("Hata: HTTP {status}. {text}"), 1_000));
    }
    if text.is_empty() {
        return Ok(format!("HTTP {status} (boş içerik)"));
    }
    // Modele sığmayan bölüm `fit_tool_output` ile dosyaya taşınır; sayfa burada kesilirse gerisi hiçbir yerde kalmazdı.
    Ok(truncate_utf8_chars(&format!("HTTP {status}\n{text}"), 400_000))
}

/// HTML'yi Markdown'a, PDF'yi metne çevirir; öteki metinler olduğu gibi kalır.
pub(super) fn read_web_body(page: &FetchedPage) -> Result<String, String> {
    if page.body.starts_with(b"%PDF-") {
        if page.truncated {
            return Err(format!("Hata: PDF {} MB sınırından büyük. Dosyayı indirip read_file ile oku.", WEB_FETCH_MAX_BYTES >> 20));
        }
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let file = std::env::temp_dir().join(format!("minus_web_{}_{seq}.pdf", std::process::id()));
        fs::write(&file, &page.body).map_err(|e| format!("PDF kaydedilemedi: {e}"))?;
        let text = minus_rag::extract_pdf_text_basic(&file);
        let _ = fs::remove_file(&file);
        return text.map_err(|e| format!("PDF okunamadı: {e}"));
    }
    if page.body.iter().take(8_192).any(|b| *b == 0) && !page.body.starts_with(&[0xFF, 0xFE]) && !page.body.starts_with(&[0xFE, 0xFF]) {
        return Err(format!("Hata: Adres metin değil, ikili dosya ({}).", if page.content_type.is_empty() { "türü bilinmiyor" } else { &page.content_type }));
    }
    let mut text = minus_tools::web_page::page_text(&page.body, &page.content_type, &page.url);
    if page.truncated {
        text.push_str(&format!("\n[KESİLDİ: sayfa {} MB sınırını aşıyor.]", WEB_FETCH_MAX_BYTES >> 20));
    }
    Ok(text)
}

#[derive(Debug)]
pub(crate) struct FetchedPage {
    pub(crate) status: reqwest::StatusCode,
    /// Yönlendirmeler sonrası adres.
    pub(crate) url: String,
    pub(crate) content_type: String,
    pub(crate) body: Vec<u8>,
    pub(crate) truncated: bool,
}

pub(crate) async fn fetch_public_web_hop_by_hop(
    url: &str,
    web_pol: &minus_browser::WebAccessPolicy,
) -> Result<FetchedPage, String> {
    const MAX_REDIRECT_HOPS: usize = 5;
    let client = shared_public_web_client(web_pol.block_private_ips)?;
    let mut current = url.trim().to_string();
    for hop in 0..=MAX_REDIRECT_HOPS {
        if let Err(e) = web_pol.check_url(&current) {
            let prefix = if hop == 0 {
                "Güvenlik engeli (SSRF koruması)"
            } else {
                "Güvenlik engeli (yönlendirme SSRF koruması)"
            };
            return Err(format!("{prefix}: {e}"));
        }
        let resp = client
            .get(&current)
            .header("User-Agent", "Mozilla/5.0 Minus")
            // Markdown sunan siteler sayfayı menüsüz verir.
            .header("Accept", "text/markdown, text/html;q=0.9, application/json;q=0.8, */*;q=0.5")
            .header("Accept-Language", "tr-TR,tr;q=0.9,en;q=0.8")
            .send()
            .await
            .map_err(|e| format!("Bağlantı hatası ({current}): {e}"))?;
        if resp.status().is_redirection() {
            let Some(loc_hdr) = resp.headers().get(reqwest::header::LOCATION) else {
                return Err("Yönlendirme yanıtında Location başlığı eksik.".to_string());
            };
            let loc = loc_hdr
                .to_str()
                .map_err(|_| "Yönlendirme yanıtında geçersiz Location başlığı (UTF-8 dışı).".to_string())?;
            if hop == MAX_REDIRECT_HOPS {
                return Err("Çok fazla HTTP yönlendirmesi (>5 hop).".to_string());
            }
            let next_url = reqwest::Url::parse(&current)
                .and_then(|base| base.join(loc.trim()))
                .map(|u| u.to_string())
                .map_err(|_| "Geçersiz yönlendirme (Location) URL biçimi.".to_string())?;
            current = next_url;
            continue;
        }
        let status = resp.status();
        let content_type = resp.headers().get(reqwest::header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
        let mut buf = Vec::with_capacity(32 * 1024);
        let mut truncated = false;
        let mut stream = resp.bytes_stream();
        while let Some(chunk) = stream.next().await {
            match chunk {
                Ok(c) => {
                    let rem = WEB_FETCH_MAX_BYTES.saturating_sub(buf.len());
                    if rem == 0 {
                        truncated = true;
                        break;
                    }
                    if c.len() > rem {
                        truncated = true;
                    }
                    buf.extend_from_slice(&c[..c.len().min(rem)]);
                    if buf.len() >= WEB_FETCH_MAX_BYTES
                        && truncated {
                            break;
                        }
                }
                Err(e) => return Err(format!("Sayfa okuma hatası: {e}")),
            }
        }
        if truncated {
            trim_incomplete_utf8_tail(&mut buf);
        }
        return Ok(FetchedPage { status, url: current, content_type, body: buf, truncated });
    }
    Err("Çok fazla HTTP yönlendirmesi.".to_string())
}

pub(super) fn trim_incomplete_utf8_tail(buf: &mut Vec<u8>) {
    if buf.is_empty() {
        return;
    }
    let check_start = buf.len().saturating_sub(4);
    if let Err(e) = std::str::from_utf8(&buf[check_start..])
        && e.error_len().is_none()
    {
        buf.truncate(check_start + e.valid_up_to());
    }
}

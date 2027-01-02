//! Buluta isteği gönderir: yeniden deneme, süre sınırı, akış ve tek yanıt.

use super::*;

pub type ChatByteStream = Pin<Box<dyn Stream<Item = Result<Bytes, reqwest::Error>> + Send>>;

/// Bulut akış isteği hatası: gerçek HTTP durum kodunu (varsa) tip-güvenli olarak taşır.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloudStreamError {
    pub status: Option<u16>,
    pub message: String,
}

impl CloudStreamError {
    pub fn new(status: Option<u16>, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for CloudStreamError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for CloudStreamError {}

pub(super) fn parse_retry_after_delay(resp: &reqwest::Response) -> Option<Duration> {
    let raw = resp.headers().get(header::RETRY_AFTER)?.to_str().ok()?.trim();
    let secs = raw.parse::<u64>().ok()?;
    Some(Duration::from_secs(secs.min(10)))
}

pub(super) async fn send_with_retry<F>(build_req: F) -> Result<reqwest::Response, reqwest::Error>
where
    F: Fn() -> reqwest::RequestBuilder,
{
    let mut attempt = 0u32;
    loop {
        let resp = build_req().send().await?;
        let status = resp.status().as_u16();
        let retryable = status == 429 || matches!(status, 500 | 502 | 503 | 504);
        if retryable && attempt < 2 {
            let delay = parse_retry_after_delay(&resp)
                .unwrap_or_else(|| Duration::from_millis(400 * (1u64 << attempt)));
            attempt += 1;
            tokio::time::sleep(delay).await;
            continue;
        }
        return Ok(resp);
    }
}

/// Akışın başlaması için beklenen en uzun süre. Akış başladıktan sonra toplam süre sınırı yoktur; sessizliği okuyan
/// taraf izler.
pub(super) const STREAM_START_TIMEOUT: Duration = Duration::from_secs(if cfg!(test) { 2 } else { 120 });

/// Uzun düşünen model akış içinde de, tek parça yanıtta da dakikalarca sessiz kalabilir.
pub(super) const REPLY_TIMEOUT: Duration = Duration::from_secs(300);

pub(super) async fn start_stream<F>(build_req: F, api_key: &str) -> Result<reqwest::Response, CloudStreamError>
where
    F: Fn() -> reqwest::RequestBuilder,
{
    let failed = |status, message| Err(CloudStreamError::new(status, message));
    let resp = match tokio::time::timeout(STREAM_START_TIMEOUT, send_with_retry(build_req)).await {
        Ok(Ok(resp)) => resp,
        Ok(Err(e)) => return failed(None, format!("bağlantı hatası: {}", redact_error_secrets(&e.to_string(), api_key))),
        Err(_) => return failed(None, format!("bağlantı hatası: {} sn içinde yanıt gelmedi", STREAM_START_TIMEOUT.as_secs())),
    };
    let status = resp.status();
    if status.is_success() {
        return Ok(resp);
    }
    let body = tokio::time::timeout(Duration::from_secs(20), read_cloud_body_bounded(resp, 1024 * 1024)).await;
    let body: String = redact_error_secrets(&body.ok().and_then(Result::ok).unwrap_or_default(), api_key).chars().take(400).collect();
    failed(Some(status.as_u16()), format!("HTTP {status}: {body}"))
}

/// Seçili bulut sağlayıcıya streaming sohbet isteği gönderir (tüm sağlayıcılar OpenAI SSE akışı döndürür).
pub async fn send_cloud_chat_stream(
    _http: &Client,
    cfg: &CloudProviderConfig,
    payload: &Value,
) -> Result<ChatByteStream, CloudStreamError> {
    let base = cfg.resolved_base_url();
    #[cfg(feature = "test-allow-local-cloud")]
    let url_ok = validate_cloud_base_url_async(&base, &cfg.provider)
        .await
        .map(|_| ())
        .or_else(|e| {
            if base.starts_with("http://127.0.0.1:") {
                Ok(())
            } else {
                Err(e)
            }
        });
    #[cfg(not(feature = "test-allow-local-cloud"))]
    let url_ok = validate_cloud_base_url_async(&base, &cfg.provider).await.map(|_| ());
    if let Err(e) = url_ok {
        return Err(CloudStreamError::new(
            None,
            format!("{} için geçersiz Base URL: {e}", cfg.name),
        ));
    }
    let http = cloud_http_client().map_err(|e| CloudStreamError::new(None, e))?;
    if cfg.api_key.trim().is_empty() {
        return Err(CloudStreamError::new(
            None,
            format!("{} için API anahtarı tanımlı değil.", cfg.name),
        ));
    }

    if cfg.provider.eq_ignore_ascii_case("anthropic") {
        let anth_payload = openai_to_anthropic_payload(payload);
        let request = || {
            http.post(format!("{base}/messages"))
                .header("x-api-key", cfg.api_key.trim())
                .header("anthropic-version", "2023-06-01")
                .header(header::ACCEPT, "text/event-stream")
                .json(&anth_payload)
        };
        let resp = start_stream(request, &cfg.api_key).await.map_err(|e| CloudStreamError::new(e.status, format!("Anthropic {}", e.message)))?;
        return Ok(anthropic_sse_to_openai_stream(Box::pin(resp.bytes_stream())));
    }

    let clean = sanitize_openai_cloud_payload(payload, &cfg.provider);
    let request = || {
        http.post(format!("{base}/chat/completions"))
            .bearer_auth(cfg.api_key.trim())
            .header(header::ACCEPT, "text/event-stream")
            .json(&clean)
    };
    let resp = start_stream(request, &cfg.api_key).await.map_err(|e| CloudStreamError::new(e.status, format!("{} {}", cfg.name, e.message)))?;
    Ok(Box::pin(resp.bytes_stream()))
}

/// Tek seferlik (non-streaming) bulut sohbet tamamlama (alt-ajan, özetleme ve canlı bağlantı testi için).
pub async fn send_cloud_chat_once(
    _http: &Client,
    cfg: &CloudProviderConfig,
    payload: &Value,
) -> Result<Value, String> {
    let base = cfg.resolved_base_url();
    #[cfg(feature = "test-allow-local-cloud")]
    let url_ok = validate_cloud_base_url_async(&base, &cfg.provider)
        .await
        .map(|_| ())
        .or_else(|e| {
            if base.starts_with("http://127.0.0.1:") {
                Ok(())
            } else {
                Err(e)
            }
        });
    #[cfg(not(feature = "test-allow-local-cloud"))]
    let url_ok = validate_cloud_base_url_async(&base, &cfg.provider).await.map(|_| ());
    url_ok.map_err(|e| format!("{} için geçersiz Base URL: {e}", cfg.name))?;
    let http = cloud_http_client()?;
    if cfg.api_key.trim().is_empty() {
        return Err(format!("{} için API anahtarı tanımlı değil.", cfg.name));
    }

    if cfg.provider.eq_ignore_ascii_case("anthropic") {
        let mut anth_payload = openai_to_anthropic_payload(payload);
        anth_payload["stream"] = json!(false);
        let resp = send_with_retry(|| {
            http.post(format!("{base}/messages"))
                .header("x-api-key", cfg.api_key.trim())
                .header("anthropic-version", "2023-06-01")
                .json(&anth_payload)
                .timeout(REPLY_TIMEOUT)
        })
        .await
        .map_err(|e| format!("Anthropic bağlantı hatası: {}", redact_error_secrets(&e.to_string(), &cfg.api_key)))?;
        let st = resp.status();
        let raw_body = read_cloud_body_bounded(resp, 8 * 1024 * 1024)
            .await
            .map_err(|e| format!("Anthropic yanıt okuma hatası: {}", redact_error_secrets(&e, &cfg.api_key)))?;
        if !st.is_success() {
            let snippet: String = redact_error_secrets(&raw_body, &cfg.api_key).chars().take(400).collect();
            return Err(format!("Anthropic HTTP {st}: {snippet}"));
        }
        let val: Value =
            serde_json::from_str(&raw_body).map_err(|e| {
                let snippet: String = redact_error_secrets(&raw_body, &cfg.api_key).chars().take(200).collect();
                format!("Anthropic JSON hatası: {e} ({snippet})")
            })?;
        return Ok(anthropic_reply_to_openai(&val));
    }

    let mut clean = sanitize_openai_cloud_payload(payload, &cfg.provider);
    clean["stream"] = json!(false);
    let resp = send_with_retry(|| {
        http.post(format!("{base}/chat/completions"))
            .bearer_auth(cfg.api_key.trim())
            .json(&clean)
            .timeout(REPLY_TIMEOUT)
    })
    .await
    .map_err(|e| format!("{} bağlantı hatası: {}", cfg.name, redact_error_secrets(&e.to_string(), &cfg.api_key)))?;
    let st = resp.status();
    let raw_body = read_cloud_body_bounded(resp, 8 * 1024 * 1024)
        .await
        .map_err(|e| format!("{} yanıt okuma hatası: {}", cfg.name, redact_error_secrets(&e, &cfg.api_key)))?;
    if !st.is_success() {
        let snippet: String = redact_error_secrets(&raw_body, &cfg.api_key).chars().take(400).collect();
        return Err(format!("{} HTTP {st}: {snippet}", cfg.name));
    }
    let val: Value = serde_json::from_str(&raw_body)
        .map_err(|e| {
            let snippet: String = redact_error_secrets(&raw_body, &cfg.api_key).chars().take(200).collect();
            format!("{} JSON hatası: {e} ({snippet})", cfg.name)
        })?;
    Ok(val)
}

pub(super) async fn read_cloud_body_bounded(resp: reqwest::Response, max_bytes: usize) -> Result<String, String> {
    if let Some(len) = resp.content_length()
        && len > max_bytes as u64
    {
        return Err(format!("Yanıt gövdesi boyut sınırını aştı ({len} > {max_bytes} bayt)"));
    }
    let mut out = Vec::new();
    let mut stream = resp.bytes_stream();
    use futures_util::StreamExt;
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| format!("Akış okuma hatası: {e}"))?;
        if out.len().saturating_add(chunk.len()) > max_bytes {
            return Err(format!("Yanıt gövdesi boyut sınırını aştı (> {max_bytes} bayt)"));
        }
        out.extend_from_slice(&chunk);
    }
    Ok(String::from_utf8_lossy(&out).into_owned())
}

//! Ücretsiz bulut yapay zekâ çağrıları: Google Gemini ve Cloudflare Workers AI.
//! Bağlantılar açık tutulur; kotası dolan ya da kapanan anahtar–model çifti bir süre atlanır, sıradaki denenir.

use minus_core::Locked as _;
use crate::{discover_cloudflare_accounts, discover_gemini_keys, load_embed_config, CloudflareAccount};
use base64::Engine;
use reqwest::Client;
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    path::Path,
    sync::{
        atomic::{AtomicUsize, Ordering},
        LazyLock, Mutex,
    },
    time::{Duration, Instant},
};

const MAX_RESPONSE_BYTES: usize = 16 * 1024 * 1024;

/// Metinden yapılandırılmış veri çıkaran ücretsiz modeller, ölçülen isabet ve hız sırasıyla (`@cf/` Cloudflare'dir).
/// Her modelin kotası ayrıdır; biri dolunca sıradaki sürdürür.
pub const TEXT_MODELS: [&str; 4] = ["gemini-3.1-flash-lite", "gemini-3.5-flash-lite", "@cf/openai/gpt-oss-20b", "gemini-3.6-flash"];

#[derive(Debug)]
pub struct CloudError {
    /// Sunucuya ulaşılamadıysa 0.
    pub status: u16,
    pub message: String,
}

impl CloudError {
    pub(crate) fn new(status: u16, message: impl Into<String>) -> Self {
        Self { status, message: message.into() }
    }

    fn rest(&self) -> Option<Duration> {
        match self.status {
            // Gemini "PerDay", Cloudflare "daily free allocation" der.
            429 if self.message.contains("PerDay") || self.message.contains("daily") => Some(Duration::from_secs(3600)),
            429 => Some(Duration::from_secs(60)),
            // Google geçersiz anahtarı 400 ile bildirir.
            400 if self.message.contains("API_KEY_INVALID") || self.message.contains("API key not valid") => Some(Duration::from_secs(3600)),
            401 | 403 | 404 | 410 => Some(Duration::from_secs(3600)),
            // Ulaşılamayan sunucu her soruda yeniden beklenmez.
            0 => Some(Duration::from_secs(30)),
            500.. => Some(Duration::from_secs(10)),
            _ => None,
        }
    }
}

impl std::fmt::Display for CloudError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Sunucunun JSON gövdesinden yalnız açıklama gösterilir.
        let body = serde_json::from_str::<Value>(&self.message).ok();
        let said = body.as_ref().and_then(|v| v.pointer("/error/message").or_else(|| v.pointer("/errors/0/message"))).and_then(Value::as_str);
        let message: String = said.unwrap_or(&self.message).chars().take(200).collect();
        match self.status {
            0 => write!(f, "{message}"),
            status => write!(f, "HTTP {status}: {message}"),
        }
    }
}

/// Google ve Cloudflare'in resmî adresleri için ortak bağlantı havuzu.
pub(crate) fn official_client() -> &'static Client {
    static CLIENT: LazyLock<Client> = LazyLock::new(|| {
        Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(5))
            .pool_idle_timeout(Duration::from_secs(600))
            .tcp_keepalive(Duration::from_secs(30))
            .build()
            .unwrap_or_default()
    });
    &CLIENT
}

static RESTING: LazyLock<Mutex<HashMap<(u64, String), Instant>>> = LazyLock::new(Mutex::default);

/// Anahtarın kendisi bellekte ikinci kez tutulmaz, yalnızca özeti saklanır.
fn slot(key: &impl Hash, model: &str) -> (u64, String) {
    let mut hasher = DefaultHasher::new();
    key.hash(&mut hasher);
    (hasher.finish(), model.to_string())
}

fn is_resting(key: &impl Hash, model: &str) -> bool {
    RESTING.locked().get(&slot(key, model)).is_some_and(|until| *until > Instant::now())
}

fn note_result(key: &impl Hash, model: &str, error: Option<&CloudError>) {
    let mut resting = RESTING.locked();
    match error.and_then(CloudError::rest) {
        Some(rest) => {
            resting.insert(slot(key, model), Instant::now() + rest);
        }
        None => {
            resting.remove(&slot(key, model));
        }
    }
}

/// Tek istek gönderir ve JSON yanıtı döndürür; hata iletisinde anahtar yer almaz.
pub(crate) async fn post_json(client: &Client, url: &str, key: Option<&str>, body: &Value, timeout: Duration) -> Result<Value, CloudError> {
    let mut request = client.post(url).json(body).timeout(timeout);
    if let Some(key) = key {
        request = if url.contains(":generateContent") { request.header("x-goog-api-key", key) } else { request.bearer_auth(key) };
    }
    let lost = |e: reqwest::Error| {
        CloudError::new(0, if e.is_timeout() { "yanıt süresinde gelmedi".into() } else { format!("bağlantı kurulamadı: {}", e.without_url()) })
    };
    let mut response = request.send().await.map_err(lost)?;
    let status = response.status().as_u16();
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(lost)? {
        if bytes.len() + chunk.len() > MAX_RESPONSE_BYTES {
            return Err(CloudError::new(0, "yanıt çok büyük"));
        }
        bytes.extend_from_slice(&chunk);
    }
    if !(200..300).contains(&status) {
        let text = String::from_utf8_lossy(&bytes);
        return Err(CloudError::new(status, key.map_or_else(|| text.to_string(), |k| text.replace(k, "***"))));
    }
    serde_json::from_slice(&bytes).map_err(|e| CloudError::new(0, format!("yanıt JSON değil: {e}")))
}

/// Dinlenmeyen anahtarları sırayla dener; yük anahtarlara yayılsın diye her çağrı başka anahtardan başlar.
pub(crate) async fn with_keys<K, T, F>(keys: &[K], model: &str, call: impl Fn(K) -> F) -> Result<T, CloudError>
where
    K: Clone + Hash,
    F: Future<Output = Result<T, CloudError>>,
{
    static TURN: AtomicUsize = AtomicUsize::new(0);
    let start = TURN.fetch_add(1, Ordering::Relaxed);
    let mut last = CloudError::new(429, format!("{model}: tüm anahtarların kotası dolu ya da model kapalı"));
    for i in 0..keys.len() {
        let key = &keys[(start + i) % keys.len()];
        if is_resting(key, model) {
            continue;
        }
        let result = call(key.clone()).await;
        note_result(key, model, result.as_ref().err());
        match result {
            Ok(value) => return Ok(value),
            // Yoğunluk ve zaman aşımı modelin tümünü etkiler; öteki anahtarla beklemek yerine sıradaki modele geçilir.
            Err(error) if error.status == 503 || error.status == 0 => return Err(error),
            Err(error) => last = error,
        }
    }
    Err(last)
}

/// Konuşmayı yazıya çeviren ve metni okuyan modeller, Türkçe ile ölçülen hız ve isabet sırasıyla.
pub const STT_MODELS: [&str; 4] = ["gemini-transcribe-1", "gemini-3.5-transcribe", "@cf/openai/whisper-large-v3-turbo", "gemini-3.1-flash-lite"];
pub const TTS_MODELS: [&str; 3] = ["gemini-3.8-flash-lite-tts", "gemini-3.8-flash-tts", "gemini-3.1-flash-tts-preview"];
const SPEECH_TIMEOUT: Duration = Duration::from_secs(60);

fn gemini_url(model: &str) -> String {
    format!("https://generativelanguage.googleapis.com/v1beta/models/{model}:generateContent")
}

fn answer_parts(response: &Value) -> impl Iterator<Item = &Value> {
    response.pointer("/candidates/0/content/parts").and_then(Value::as_array).into_iter().flatten()
}

/// Ses kaydını (base64) yazıya çevirir; `(metin, model)` döner. Kayıt Google ya da Cloudflare'a gider.
pub async fn transcribe(data_dir: &Path, audio_b64: &str, mime: &str, lang: &str) -> Result<(String, String), String> {
    let config = load_embed_config(data_dir);
    let keys = discover_gemini_keys(&config);
    let accounts = discover_cloudflare_accounts(&config);
    let mut errors: Vec<String> = Vec::new();
    for model in STT_MODELS {
        let text = if model.starts_with('@') {
            if accounts.is_empty() {
                continue;
            }
            let body = json!({ "audio": audio_b64, "language": lang });
            with_keys(&accounts, model, |a: CloudflareAccount| {
                let body = body.clone();
                async move {
                    let url = format!("https://api.cloudflare.com/client/v4/accounts/{}/ai/run/{model}", a.account.trim());
                    let response = post_json(official_client(), &url, Some(&a.token), &body, SPEECH_TIMEOUT).await?;
                    Ok(response.pointer("/result/text").and_then(Value::as_str).unwrap_or_default().to_string())
                }
            })
            .await
        } else {
            if keys.is_empty() {
                continue;
            }
            let sound = json!({ "inline_data": { "mime_type": mime, "data": audio_b64 } });
            // Yalnız yazıya döken modellere yönerge gerekmez; genel modele ne istendiği söylenir.
            let parts = if model.contains("transcribe") {
                json!([sound])
            } else {
                json!([{ "text": format!("Bu kayıttaki konuşmayı yalnızca yazıya dök (dil: {lang}). Konuşma yoksa boş döndür.") }, sound])
            };
            let body = json!({ "contents": [{ "parts": parts }] });
            with_keys(&keys, model, |key: String| {
                let body = body.clone();
                async move {
                    let response = post_json(official_client(), &gemini_url(model), Some(&key), &body, SPEECH_TIMEOUT).await?;
                    Ok(answer_parts(&response).filter_map(|p| p.get("text").and_then(Value::as_str)).collect::<String>())
                }
            })
            .await
        };
        match text {
            Ok(text) => return Ok((text.trim().to_string(), model.to_string())),
            Err(e) => errors.push(format!("{model}: {e}")),
        }
    }
    Err(if errors.is_empty() { "Gemini ya da Cloudflare anahtarı tanımlı değil".into() } else { errors.join(" | ") })
}

/// Ham 16 bit tek kanal sesi çalınabilir WAV yapar.
fn wav(pcm: &[u8], rate: u32) -> Vec<u8> {
    let size = pcm.len() as u32;
    let mut out = Vec::with_capacity(pcm.len() + 44);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + size).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    for part in [16u32.to_le_bytes().as_slice(), &1u16.to_le_bytes(), &1u16.to_le_bytes(), &rate.to_le_bytes(), &(rate * 2).to_le_bytes(), &2u16.to_le_bytes(), &16u16.to_le_bytes()] {
        out.extend_from_slice(part);
    }
    out.extend_from_slice(b"data");
    out.extend_from_slice(&size.to_le_bytes());
    out.extend_from_slice(pcm);
    out
}

/// Metni okur; `(WAV ses, model)` döner.
pub async fn speak(data_dir: &Path, text: &str, voice: &str) -> Result<(Vec<u8>, String), String> {
    let keys = discover_gemini_keys(&load_embed_config(data_dir));
    if keys.is_empty() {
        return Err("Gemini anahtarı tanımlı değil".into());
    }
    let body = json!({
        "contents": [{ "parts": [{ "text": text }] }],
        "generationConfig": {
            "responseModalities": ["AUDIO"],
            "speechConfig": { "voiceConfig": { "prebuiltVoiceConfig": { "voiceName": voice } } }
        }
    });
    let mut errors: Vec<String> = Vec::new();
    for model in TTS_MODELS {
        let sound = with_keys(&keys, model, |key: String| {
            let body = body.clone();
            async move {
                let response = post_json(official_client(), &gemini_url(model), Some(&key), &body, SPEECH_TIMEOUT).await?;
                let part = answer_parts(&response).find_map(|p| p.get("inlineData")).ok_or_else(|| CloudError::new(0, "yanıtta ses yok"))?;
                let data = part.get("data").and_then(Value::as_str).unwrap_or_default();
                let bytes = base64::engine::general_purpose::STANDARD.decode(data).map_err(|_| CloudError::new(0, "ses çözülemedi"))?;
                if bytes.starts_with(b"RIFF") {
                    return Ok(bytes);
                }
                let mime = part.get("mimeType").and_then(Value::as_str).unwrap_or_default();
                let rate = mime.split("rate=").nth(1).and_then(|r| r.split(';').next()?.parse().ok()).unwrap_or(24_000);
                Ok(wav(&bytes, rate))
            }
        })
        .await;
        match sound {
            Ok(bytes) => return Ok((bytes, model.to_string())),
            Err(e) => errors.push(format!("{model}: {e}")),
        }
    }
    Err(errors.join(" | "))
}

fn parse_answer(text: &str) -> Result<Value, CloudError> {
    let text = text.trim();
    let text = text.strip_prefix("```json").or_else(|| text.strip_prefix("```")).unwrap_or(text);
    serde_json::from_str(text.strip_suffix("```").unwrap_or(text).trim())
        .map_err(|_| CloudError::new(0, "model geçerli JSON üretmedi"))
}

/// Metni bulut modele verip şemaya uyan JSON alır; `(yanıt, model adı)` döner.
/// `models` sırayla denenir (genelde [`TEXT_MODELS`]); hepsi başarısızsa hata, her birinin nedenini taşır.
pub async fn ask_json(data_dir: &Path, models: &[&str], system: &str, user: &str, schema: &Value) -> Result<(Value, String), String> {
    let config = load_embed_config(data_dir);
    let keys = discover_gemini_keys(&config);
    let accounts = discover_cloudflare_accounts(&config);
    if keys.is_empty() && accounts.is_empty() {
        return Err("Gemini ya da Cloudflare anahtarı tanımlı değil".into());
    }
    let mut errors: Vec<String> = Vec::new();
    for &model in models {
        let answer = match model.starts_with('@') {
            true if !accounts.is_empty() => ask_cloudflare(&accounts, model, system, user, schema).await,
            false if !keys.is_empty() => ask_gemini(&keys, model, system, user, schema).await,
            _ => continue,
        };
        match answer {
            Ok(value) => return Ok((value, model.to_string())),
            Err(e) => errors.push(format!("{model}: {e}")),
        }
    }
    Err(errors.join(" | "))
}

async fn ask_gemini(keys: &[String], model: &str, system: &str, user: &str, schema: &Value) -> Result<Value, CloudError> {
    let url = &format!("https://generativelanguage.googleapis.com/v1beta/models/{model}:generateContent");
    let body = &json!({
        "systemInstruction": { "parts": [{ "text": system }] },
        "contents": [{ "role": "user", "parts": [{ "text": user }] }],
        "generationConfig": { "responseMimeType": "application/json", "responseJsonSchema": schema, "temperature": 0.1 }
    });
    with_keys(keys, model, |key| async move {
        let reply = post_json(official_client(), url, Some(&key), body, Duration::from_secs(30)).await?;
        let parts = reply.pointer("/candidates/0/content/parts").and_then(Value::as_array);
        let text: String = parts.into_iter().flatten().filter(|p| p["thought"] != true).filter_map(|p| p["text"].as_str()).collect();
        parse_answer(&text)
    })
    .await
}

async fn ask_cloudflare(accounts: &[CloudflareAccount], model: &str, system: &str, user: &str, schema: &Value) -> Result<Value, CloudError> {
    let body = &json!({
        "model": model,
        "messages": [{ "role": "system", "content": system }, { "role": "user", "content": user }],
        "temperature": 0.1,
        "max_tokens": 3000,
        "reasoning_effort": "low",
        "response_format": { "type": "json_schema", "json_schema": { "name": "answer", "schema": schema } }
    });
    with_keys(accounts, model, |CloudflareAccount { account, token }| async move {
        let url = format!("https://api.cloudflare.com/client/v4/accounts/{account}/ai/v1/chat/completions");
        let reply = post_json(official_client(), &url, Some(&token), body, Duration::from_secs(30)).await?;
        parse_answer(reply.pointer("/choices/0/message/content").and_then(Value::as_str).unwrap_or(""))
    })
    .await
}

#[cfg(test)]
mod tests {

    #[test]
    fn raw_speech_becomes_a_playable_wav() {
        let out = super::wav(&[1, 2, 3, 4], 24_000);
        assert_eq!((&out[..4], &out[8..12], out.len()), (b"RIFF".as_slice(), b"WAVE".as_slice(), 48));
        assert_eq!(u32::from_le_bytes(out[24..28].try_into().unwrap()), 24_000);
    }
    use super::*;

    #[tokio::test]
    async fn exhausted_keys_are_skipped_and_the_next_one_answers() {
        let keys: Vec<String> = ["anahtar-a", "anahtar-b"].map(String::from).to_vec();
        let calls = AtomicUsize::new(0);
        let calls = &calls;
        let run = || {
            with_keys(&keys, "deneme-modeli", |key| async move {
                calls.fetch_add(1, Ordering::SeqCst);
                if key == "anahtar-a" { Err(CloudError::new(429, "quota")) } else { Ok(key) }
            })
        };
        for _ in 0..4 {
            assert_eq!(run().await.unwrap(), "anahtar-b");
        }
        assert_eq!(calls.load(Ordering::SeqCst), 5, "kotası dolan anahtar yalnızca bir kez denenir");
        assert!(is_resting(&"anahtar-a", "deneme-modeli") && !is_resting(&"anahtar-a", "baska-model"));
    }

    #[test]
    fn a_rejected_key_rests_and_only_the_explanation_is_shown() {
        let body = r#"{"error":{"code":400,"message":"API key not valid.","status":"INVALID_ARGUMENT"}}"#;
        let error = CloudError::new(400, body);
        assert_eq!(error.rest(), Some(Duration::from_secs(3600)));
        assert_eq!(error.to_string(), "HTTP 400: API key not valid.");
        assert_eq!(CloudError::new(429, r#"{"errors":[{"message":"daily limit"}]}"#).to_string(), "HTTP 429: daily limit");
        assert!(CloudError::new(400, "ses biçimi bozuk").rest().is_none());
    }

    #[test]
    fn daily_quota_rests_longer_than_the_minute_quota() {
        let rest = |message: &str| CloudError::new(429, message).rest().unwrap();
        assert_eq!(rest("Quota exceeded"), Duration::from_secs(60));
        assert_eq!(rest("quotaId: EmbedContentRequestsPerDayPerProject"), Duration::from_secs(3600));
        assert_eq!(rest("you have used up your daily free allocation of 10,000 neurons"), Duration::from_secs(3600));
    }

    #[test]
    fn answers_are_read_with_or_without_code_fences() {
        assert_eq!(parse_answer("```json\n{\"a\":1}\n```").unwrap(), json!({ "a": 1 }));
        assert_eq!(parse_answer(" {\"a\":1} ").unwrap(), json!({ "a": 1 }));
        assert!(parse_answer("üzgünüm").is_err());
    }
}

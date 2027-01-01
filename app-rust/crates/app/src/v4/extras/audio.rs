use super::decode_base64_simple;
use axum::{extract::State, Json};
use minus_agent::{cloud::redact_error_secrets, AppState};
use minus_audio::{SentenceStreamBuffer, DEFAULT_AUDIO_TTS_PORT, DEFAULT_WHISPER_PORT};
use minus_core::{now_ms, port_open};
use serde_json::{json, Value};
use std::{
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};

const MAX_STT_AUDIO_BYTES: usize = 25 * 1024 * 1024;
const MAX_STT_BASE64_CHARS: usize = (MAX_STT_AUDIO_BYTES / 3 + 2) * 4;
const MAX_TTS_STREAM_CHARS: usize = 32_000;
const MAX_TTS_DISPATCH_SENTENCES: usize = 32;
static STT_BOUNDARY_SEQ: AtomicU64 = AtomicU64::new(1);

fn sanitize_audio_lang(raw: Option<&str>) -> String {
    let cleaned: String = raw
        .unwrap_or("tr")
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .take(16)
        .collect();
    if cleaned.is_empty() {
        "tr".to_string()
    } else {
        cleaned.to_ascii_lowercase()
    }
}

/// Whisper sessizlikte bu kalıpları uydurur. Metnin tamamı kalıpsa atılır; kişinin gerçekten söylediği bir cümlenin
/// yanında geçiyorsa metne dokunulmaz.
fn is_stt_silence_hallucination(text: &str) -> bool {
    const PHRASES: &[&str] = &[
        "izlediginiz icin tesekkurler",
        "izlediginiz icin tesekkur ederim",
        "izlediginiz icin tesekkur ederiz",
        "izlediginiz icin cok tesekkur ederim",
        "izlediginiz icin cok tesekkur ederiz",
        "abone olmayi unutmayin",
        "kanalima abone olmayi unutmayin",
        "kanalimiza abone olmayi unutmayin",
        "videoyu begenmeyi ve abone olmayi unutmayin",
        "altyazi m k",
    ];
    // "M.K." içindeki noktalar cümle sonu değildir; önce birleştirilir.
    let ascii = |c: char| match c {
        'ş' => 's',
        'ç' => 'c',
        'ğ' => 'g',
        'ü' => 'u',
        'ö' => 'o',
        c => c,
    };
    let folded = minus_core::fold_tr_lower(text).chars().map(ascii).collect::<String>().replace("m.k.", "m k");
    let mut sentences = folded
        .split(['.', '!', '?', '\n'])
        .map(|s| s.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" "))
        .filter(|s| !s.is_empty())
        .peekable();
    sentences.peek().is_some() && sentences.all(|s| PHRASES.contains(&s.as_str()))
}

pub async fn api_audio_tts(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Json<Value> {
    let started = Instant::now();
    let text_len = body
        .get("input")
        .or_else(|| body.get("text"))
        .and_then(|v| v.as_str())
        .map(|s| s.chars().count())
        .unwrap_or(0);
    if text_len > MAX_TTS_STREAM_CHARS {
        return Json(json!({
            "ok": false,
            "error": format!("TTS metni en fazla {MAX_TTS_STREAM_CHARS} karakter olabilir.")
        }));
    }
    let body_bytes = serde_json::to_vec(&body).map(|v| v.len()).unwrap_or(usize::MAX);
    if body_bytes > 128 * 1024 {
        return Json(json!({
            "ok": false,
            "error": "TTS istek gövdesi 128 KB sınırını aşıyor."
        }));
    }
    let url = format!("http://127.0.0.1:{DEFAULT_AUDIO_TTS_PORT}/v1/audio/speech");
    match state.http.post(&url).json(&body).timeout(Duration::from_secs(120)).send().await {
        Ok(resp) => {
            let status = resp.status().as_u16();
            let ok = resp.status().is_success();
            let ms = started.elapsed().as_millis() as u64;
            if ok {
                eprintln!("[minus-audio] tts ok (status={status}, ms={ms})");
                Json(json!({ "ok": true, "status": status, "ms": ms }))
            } else {
                eprintln!("[minus-audio] tts hata (status={status}, ms={ms})");
                Json(json!({ "ok": false, "status": status, "ms": ms, "error": format!("TTS sunucusu HTTP {status} döndürdü.") }))
            }
        }
        Err(e) => {
            let ms = started.elapsed().as_millis() as u64;
            eprintln!("[minus-audio] tts bağlantı hatası (ms={ms}): {e}");
            Json(json!({ "ok": false, "ms": ms, "error": format!("TTS sunucusu kapalı veya erişilemiyor: {e}") }))
        }
    }
}

pub async fn api_audio_tts_stream_sentences(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Json<Value> {
    let started = Instant::now();
    let voice = body.get("voice").and_then(|v| v.as_str()).unwrap_or("alloy");
    let send_to_tts = body.get("send_to_tts").and_then(|v| v.as_bool()).unwrap_or(false);
    let mut total_chars = 0usize;
    let mut buf = SentenceStreamBuffer::default();
    let mut sentences: Vec<String> = Vec::new();
    if let Some(chunks) = body.get("chunks").and_then(|v| v.as_array()) {
        for c in chunks.iter().filter_map(|v| v.as_str()) {
            total_chars = total_chars.saturating_add(c.chars().count());
            if total_chars > MAX_TTS_STREAM_CHARS {
                return Json(json!({
                    "ok": false,
                    "error": format!("TTS metni en fazla {MAX_TTS_STREAM_CHARS} karakter olabilir.")
                }));
            }
            sentences.extend(buf.push(c));
        }
    } else if let Some(text) = body.get("text").and_then(|v| v.as_str()) {
        if text.chars().count() > MAX_TTS_STREAM_CHARS {
            return Json(json!({
                "ok": false,
                "error": format!("TTS metni en fazla {MAX_TTS_STREAM_CHARS} karakter olabilir.")
            }));
        }
        sentences.extend(buf.push(text));
    }
    if let Some(rem) = buf.flush() {
        sentences.push(rem);
    }

    let tts_running = tokio::task::spawn_blocking(|| port_open(DEFAULT_AUDIO_TTS_PORT))
        .await
        .unwrap_or(false);
    let mut tts_dispatched = 0usize;
    let mut tts_failed = 0usize;
    if send_to_tts && tts_running {
        let url = format!("http://127.0.0.1:{DEFAULT_AUDIO_TTS_PORT}/v1/audio/speech");
        for s in sentences.iter().take(MAX_TTS_DISPATCH_SENTENCES) {
            match state
                .http
                .post(&url)
                .json(&json!({ "input": s, "voice": voice }))
                .timeout(Duration::from_secs(120))
                .send()
                .await
            {
                Ok(resp) if resp.status().is_success() => tts_dispatched += 1,
                _ => tts_failed += 1,
            }
        }
    }
    let ms = started.elapsed().as_millis() as u64;
    eprintln!(
        "[minus-audio] tts stream-sentences (count={}, dispatched={}, failed={}, ms={ms})",
        sentences.len(),
        tts_dispatched,
        tts_failed
    );
    Json(json!({
        "ok": true,
        "sentences": sentences,
        "count": sentences.len(),
        "tts_dispatched": tts_dispatched,
        "tts_failed": tts_failed,
        "tts_server_running": tts_running,
        "ms": ms
    }))
}

pub async fn api_audio_stt_status() -> Json<Value> {
    let (whisper_running, tts_running) = tokio::task::spawn_blocking(|| {
        (port_open(DEFAULT_WHISPER_PORT), port_open(DEFAULT_AUDIO_TTS_PORT))
    })
    .await
    .unwrap_or((false, false));
    Json(json!({
        "ok": true,
        "whisper_running": whisper_running,
        "tts_running": tts_running,
        "whisper_port": DEFAULT_WHISPER_PORT,
        "tts_port": DEFAULT_AUDIO_TTS_PORT
    }))
}

fn sanitize_audio_mime(mime: &str) -> &'static str {
    let base = mime
        .split(';')
        .next()
        .unwrap_or("audio/webm")
        .trim()
        .to_ascii_lowercase();
    match base.as_str() {
        "audio/webm" => "audio/webm",
        "audio/wav" | "audio/x-wav" | "audio/wave" => "audio/wav",
        "audio/ogg" | "audio/opus" => "audio/ogg",
        "audio/mp4" | "audio/m4a" | "audio/x-m4a" => "audio/mp4",
        "audio/mpeg" | "audio/mp3" => "audio/mpeg",
        "audio/flac" => "audio/flac",
        "audio/aac" => "audio/aac",
        _ => "audio/webm",
    }
}

pub async fn api_audio_stt(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Json<Value> {
    let started = Instant::now();
    let allow_cloud_stt = body
        .get("allow_cloud_stt")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let clean_mime = sanitize_audio_mime(
        body.get("mime").and_then(|v| v.as_str()).unwrap_or("audio/webm"),
    );
    let lang = sanitize_audio_lang(body.get("language").and_then(|v| v.as_str()));
    let raw_b64 = body
        .get("audio_base64")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    let b64_slice = raw_b64.split_once(',').map(|(_, r)| r).unwrap_or(raw_b64);
    if b64_slice.len() > MAX_STT_BASE64_CHARS {
        return Json(json!({ "ok": false, "error": "Ses dosyası çok büyük (maksimum 25 MiB)." }));
    }
    let b64_owned = b64_slice.to_string();
    // Bulut STT kapalıysa base64 kopyası tutulmaz; ham JSON gövdesi erken bırakılır.
    let b64_for_cloud = if allow_cloud_stt {
        Some(b64_owned.clone())
    } else {
        None
    };
    drop(body);
    let bytes = match tokio::task::spawn_blocking(move || decode_base64_simple(&b64_owned)).await {
        Ok(Ok(b)) if b.len() > MAX_STT_AUDIO_BYTES => {
            return Json(json!({ "ok": false, "error": "Ses dosyası çok büyük (maksimum 25 MiB)." }));
        }
        Ok(Ok(b)) if !b.is_empty() => b,
        Ok(Ok(_)) => return Json(json!({ "ok": false, "error": "Ses verisi boş." })),
        Ok(Err(e)) => return Json(json!({ "ok": false, "error": e })),
        Err(e) => return Json(json!({ "ok": false, "error": format!("Ses çözme hatası: {e}") })),
    };
    let fname = if clean_mime.contains("wav") {
        "audio.wav"
    } else if clean_mime.contains("ogg") {
        "audio.ogg"
    } else if clean_mime.contains("mp4") || clean_mime.contains("m4a") {
        "audio.m4a"
    } else if clean_mime.contains("mpeg") {
        "audio.mp3"
    } else if clean_mime.contains("flac") {
        "audio.flac"
    } else {
        "audio.webm"
    };
    let mut last_err = String::new();

    // 1. Katman: Yerel whisper-server (:18082) açıksa onu kullan
    let whisper_up = tokio::task::spawn_blocking(|| port_open(DEFAULT_WHISPER_PORT))
        .await
        .unwrap_or(false);
    if whisper_up {
        let url = format!("http://127.0.0.1:{DEFAULT_WHISPER_PORT}/inference");
        let seq = STT_BOUNDARY_SEQ.fetch_add(1, Ordering::Relaxed);
        let boundary = format!("----MinusSttBoundary{}_{seq}", now_ms());
        let b_clone = boundary.clone();
        let fname_s = fname.to_string();
        let mime_s = clean_mime.to_string();
        let lang_s = lang.clone();
        let payload = match tokio::task::spawn_blocking(move || {
            let mut p = Vec::with_capacity(bytes.len() + 256);
            p.extend_from_slice(
                format!(
                    "--{b_clone}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{fname_s}\"\r\nContent-Type: {mime_s}\r\n\r\n"
                )
                .as_bytes(),
            );
            p.extend_from_slice(&bytes);
            p.extend_from_slice(
                format!(
                    "\r\n--{b_clone}\r\nContent-Disposition: form-data; name=\"response_format\"\r\n\r\njson\r\n--{b_clone}\r\nContent-Disposition: form-data; name=\"language\"\r\n\r\n{lang_s}\r\n--{b_clone}--\r\n"
                )
                .as_bytes(),
            );
            p
        })
        .await
        {
            Ok(p) => p,
            Err(e) => {
                return Json(json!({ "ok": false, "error": format!("STT gövdesi hazırlanamadı: {e}") }));
            }
        };
        match state
            .http
            .post(&url)
            .header(
                "Content-Type",
                format!("multipart/form-data; boundary={boundary}"),
            )
            .body(payload)
            .timeout(Duration::from_secs(180))
            .send()
            .await
        {
            Ok(resp) if resp.status().is_success() => {
                let raw_txt = minus_browser::read_response_text_limited(resp, 2 * 1024 * 1024)
                    .await
                    .unwrap_or_default();
                let val = serde_json::from_str::<Value>(&raw_txt).unwrap_or(json!({}));
                let text = val
                    .get("text")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let ms = started.elapsed().as_millis() as u64;
                if is_stt_silence_hallucination(&text) {
                    eprintln!("[minus-audio] stt whisper_local halüsinasyon filtrelendi (ms={ms})");
                    return Json(json!({ "ok": true, "engine": "whisper_local", "text": "", "filtered_hallucination": true, "ms": ms }));
                }
                eprintln!("[minus-audio] stt ok (engine=whisper_local, chars={}, ms={ms})", text.chars().count());
                return Json(json!({ "ok": true, "engine": "whisper_local", "text": text, "ms": ms }));
            }
            Ok(resp) => {
                last_err = format!("whisper_local HTTP {}", resp.status().as_u16());
            }
            Err(e) => {
                last_err = format!("whisper_local: {e}");
            }
        }
    }

    if !allow_cloud_stt {
        let ms = started.elapsed().as_millis() as u64;
        return Json(json!({
            "ok": false,
            "ms": ms,
            "error": if last_err.is_empty() {
                "Yerel whisper-server kapalı; bulut STT için allow_cloud_stt: true gerekir.".to_string()
            } else {
                format!("Yerel STT başarısız ({last_err}); bulut STT için allow_cloud_stt: true gerekir.")
            }
        }));
    }
    let b64_body = b64_for_cloud.unwrap_or_default();

    let data_dir = state.paths.data_dir.clone();
    let cfg = tokio::task::spawn_blocking(move || minus_rag::load_embed_config(&data_dir))
        .await
        .unwrap_or_default();

    // 2. Katman: Cloudflare Workers AI (@cf/openai/whisper-large-v3-turbo)
    for minus_rag::CloudflareAccount { account: acc, token: tok } in minus_rag::discover_cloudflare_accounts(&cfg) {
        let cf_url = format!(
            "https://api.cloudflare.com/client/v4/accounts/{}/ai/run/@cf/openai/whisper-large-v3-turbo",
            acc.trim()
        );
        match state
            .http
            .post(&cf_url)
            .bearer_auth(&tok)
            .json(&json!({
                "audio": b64_body,
                "language": lang
            }))
            .timeout(Duration::from_secs(180))
            .send()
            .await
        {
            Ok(resp) if resp.status().is_success() => {
                if let Ok(raw_txt) = minus_browser::read_response_text_limited(resp, 2 * 1024 * 1024).await
                    && let Ok(val) = serde_json::from_str::<Value>(&raw_txt)
                {
                    let text = val
                        .pointer("/result/text")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .trim()
                        .to_string();
                    if !text.is_empty() && !is_stt_silence_hallucination(&text) {
                        let ms = started.elapsed().as_millis() as u64;
                        eprintln!("[minus-audio] stt ok (engine=cloudflare_whisper, chars={}, ms={ms})", text.chars().count());
                        return Json(json!({
                            "ok": true,
                            "engine": "cloudflare_whisper",
                            "text": text,
                            "ms": ms
                        }));
                    }
                    last_err = if text.is_empty() {
                        "cloudflare_whisper: bos metin".to_string()
                    } else {
                        "cloudflare_whisper: sessizlik halüsinasyonu filtrelendi".to_string()
                    };
                }
                break;
            }
            Ok(resp) => {
                let code = resp.status().as_u16();
                let txt = minus_browser::read_response_text_limited(resp, 64 * 1024)
                    .await
                    .unwrap_or_default();
                let safe_snip: String = redact_error_secrets(&txt, &tok).chars().take(180).collect();
                last_err = format!("cloudflare_whisper HTTP {code}: {safe_snip}");
            }
            Err(e) => {
                last_err = format!("cloudflare_whisper: {}", redact_error_secrets(&e.to_string(), &tok));
            }
        }
    }

    // 3. Katman: Gemini gemini-3.1-flash-lite audio inline_data (anahtarlar sırayla denenir)
    const GEMINI_STT_URL: &str =
        "https://generativelanguage.googleapis.com/v1beta/models/gemini-3.1-flash-lite:generateContent";
    for key in minus_rag::discover_gemini_keys(&cfg) {
        let prompt_text = if lang == "tr" {
            "Bu ses kaydındaki konuşmayı yalnızca Türkçe metin olarak yaz. Konuşma yoksa boş döndür.".to_string()
        } else {
            format!("Transcribe the speech in this audio strictly in language '{lang}'. Return empty if there is no speech.")
        };
        let g_body = json!({
            "contents": [{
                "parts": [
                    { "text": prompt_text },
                    { "inline_data": { "mime_type": clean_mime, "data": b64_body } }
                ]
            }]
        });
        match state
            .http
            .post(GEMINI_STT_URL)
            .header("x-goog-api-key", key.trim())
            .json(&g_body)
            .timeout(Duration::from_secs(180))
            .send()
            .await
        {
            Ok(resp) if resp.status().is_success() => {
                if let Ok(raw_txt) = minus_browser::read_response_text_limited(resp, 2 * 1024 * 1024).await
                    && let Ok(val) = serde_json::from_str::<Value>(&raw_txt)
                {
                    let raw = val
                        .pointer("/candidates/0/content/parts/0/text")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .trim();
                    let is_ts_only = raw.len() <= 16
                        && !raw.is_empty()
                        && raw.chars().all(|c| c.is_ascii_digit() || c == ':' || c == '.' || c == '-' || c == ' ');
                    let cleaned = if raw.eq_ignore_ascii_case("<noise>") || is_ts_only {
                        String::new()
                    } else {
                        raw.to_string()
                    };
                    let ms = started.elapsed().as_millis() as u64;
                    eprintln!("[minus-audio] stt ok (engine=gemini_stt, chars={}, ms={ms})", cleaned.chars().count());
                    return Json(json!({
                        "ok": true,
                        "engine": "gemini_stt",
                        "text": cleaned,
                        "ms": ms
                    }));
                }
            }
            Ok(resp) => {
                let code = resp.status().as_u16();
                last_err = format!("gemini_stt HTTP {code}");
            }
            Err(e) => {
                last_err = format!("gemini_stt: {}", redact_error_secrets(&e.to_string(), &key));
            }
        }
    }

    let ms = started.elapsed().as_millis() as u64;
    eprintln!("[minus-audio] stt başarısız (ms={ms}): {last_err}");
    Json(json!({
        "ok": false,
        "ms": ms,
        "error": if last_err.is_empty() {
            "Hiçbir ses tanıma motoru yapılandırılmamış.".to_string()
        } else {
            format!("Ses tanıma başarısız ({last_err})")
        }
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_audio_lang_and_hallucination_filter_work() {
        assert_eq!(sanitize_audio_lang(Some("TR\r\n--evil")), "tr--evil");
        assert_eq!(sanitize_audio_lang(Some("  EN-US  ")), "en-us");
        assert_eq!(sanitize_audio_lang(Some("")), "tr");
        assert_eq!(sanitize_audio_lang(None), "tr");
        assert!(is_stt_silence_hallucination("İzlediğiniz için teşekkür ederiz."));
        assert!(is_stt_silence_hallucination("Abone olmayı unutmayın!"));
        assert!(is_stt_silence_hallucination("Altyazı M.K."));
        assert!(!is_stt_silence_hallucination("Bugün hava çok güzel."));
        assert!(is_stt_silence_hallucination("İZLEDİĞİNİZ İÇİN TEŞEKKÜRLER. Abone olmayı unutmayın."));
        assert!(!is_stt_silence_hallucination(""));
        // Kişinin dikte ettiği metnin içinde kalıp geçebilir.
        assert!(!is_stt_silence_hallucination("Yarınki sunumu bitirdim, izlediğiniz için teşekkür ederim diye kapatacağım."));
        assert!(!is_stt_silence_hallucination("Videonun son cümlesini yaz. İzlediğiniz için teşekkürler."));
    }

    #[test]
    fn sanitize_audio_mime_enforces_allowlist() {
        assert_eq!(sanitize_audio_mime("audio/wav; codecs=pcm"), "audio/wav");
        assert_eq!(sanitize_audio_mime("AUDIO/OGG"), "audio/ogg");
        assert_eq!(sanitize_audio_mime("audio/x-evil-payload"), "audio/webm");
        assert_eq!(sanitize_audio_mime("text/html"), "audio/webm");
    }
}


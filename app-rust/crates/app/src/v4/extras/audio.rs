use super::decode_base64_simple;
use axum::{extract::State, Json};
use minus_agent::AppState;
use minus_audio::{SentenceStreamBuffer, DEFAULT_AUDIO_TTS_PORT, DEFAULT_WHISPER_PORT};
use minus_core::{now_ms, port_open};
use serde_json::{json, Value};
use std::{sync::Arc, time::Duration};

const MAX_STT_AUDIO_BYTES: usize = 25 * 1024 * 1024;
const MAX_STT_BASE64_CHARS: usize = (MAX_STT_AUDIO_BYTES / 3 + 2) * 4;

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

fn is_stt_silence_hallucination(text: &str) -> bool {
    // Türkçe 'İ'.to_lowercase() 'i\u{0307}' ürettiği için birleştirici noktayı temizle
    let lower: String = text
        .trim()
        .to_lowercase()
        .chars()
        .filter(|&c| c != '\u{0307}')
        .collect();
    lower.contains("izlediğiniz için teşekkür")
        || lower.contains("izlediginiz icin tesekkur")
        || lower.contains("abone olmayı unutmayın")
        || lower.contains("abone olmayi unutmayin")
        || lower == "altyazı m.k."
        || lower == "altyazi m.k."
}

pub async fn api_audio_tts(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Json<Value> {
    let url = format!("http://127.0.0.1:{DEFAULT_AUDIO_TTS_PORT}/v1/audio/speech");
    match state.http.post(&url).json(&body).timeout(Duration::from_secs(120)).send().await {
        Ok(resp) => {
            let status = resp.status().as_u16();
            let ok = resp.status().is_success();
            if ok {
                Json(json!({ "ok": true, "status": status }))
            } else {
                Json(json!({ "ok": false, "status": status, "error": format!("TTS sunucusu HTTP {status} döndürdü.") }))
            }
        }
        Err(e) => Json(json!({ "ok": false, "error": format!("TTS sunucusu kapalı veya erişilemiyor: {e}") })),
    }
}

pub async fn api_audio_tts_stream_sentences(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Json<Value> {
    let voice = body.get("voice").and_then(|v| v.as_str()).unwrap_or("alloy");
    let send_to_tts = body.get("send_to_tts").and_then(|v| v.as_bool()).unwrap_or(false);
    let mut buf = SentenceStreamBuffer::default();
    let mut sentences: Vec<String> = Vec::new();
    if let Some(chunks) = body.get("chunks").and_then(|v| v.as_array()) {
        for c in chunks.iter().filter_map(|v| v.as_str()) {
            sentences.extend(buf.push(c));
        }
    } else if let Some(text) = body.get("text").and_then(|v| v.as_str()) {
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
        for s in &sentences {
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
    Json(json!({
        "ok": true,
        "sentences": sentences,
        "count": sentences.len(),
        "tts_dispatched": tts_dispatched,
        "tts_failed": tts_failed,
        "tts_server_running": tts_running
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

pub async fn api_audio_stt(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Json<Value> {
    let raw_b64 = body
        .get("audio_base64")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    let b64_body = raw_b64.split_once(',').map(|(_, r)| r).unwrap_or(raw_b64);
    if b64_body.len() > MAX_STT_BASE64_CHARS {
        return Json(json!({ "ok": false, "error": "Ses dosyası çok büyük (maksimum 25 MiB)." }));
    }
    let bytes = match decode_base64_simple(b64_body) {
        Ok(b) if b.len() > MAX_STT_AUDIO_BYTES => {
            return Json(json!({ "ok": false, "error": "Ses dosyası çok büyük (maksimum 25 MiB)." }));
        }
        Ok(b) if !b.is_empty() => b,
        Ok(_) => return Json(json!({ "ok": false, "error": "Ses verisi boş." })),
        Err(e) => return Json(json!({ "ok": false, "error": e })),
    };
    let mime = body
        .get("mime")
        .and_then(|v| v.as_str())
        .unwrap_or("audio/webm");
    let clean_mime_owned: String = mime
        .split(';')
        .next()
        .unwrap_or("audio/webm")
        .trim()
        .chars()
        .filter(|&c| c != '\r' && c != '\n' && c != '"')
        .collect();
    let clean_mime = if clean_mime_owned.is_empty() {
        "audio/webm"
    } else {
        clean_mime_owned.as_str()
    };
    let lang = sanitize_audio_lang(body.get("language").and_then(|v| v.as_str()));
    let fname = if clean_mime.contains("wav") {
        "audio.wav"
    } else if clean_mime.contains("ogg") {
        "audio.ogg"
    } else if clean_mime.contains("mp4") || clean_mime.contains("m4a") {
        "audio.m4a"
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
        let boundary = format!("----JarvisSttBoundary{}", now_ms());
        let mut payload = Vec::with_capacity(bytes.len() + 256);
        payload.extend_from_slice(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{fname}\"\r\nContent-Type: {clean_mime}\r\n\r\n"
            )
            .as_bytes(),
        );
        payload.extend_from_slice(&bytes);
        payload.extend_from_slice(
            format!(
                "\r\n--{boundary}\r\nContent-Disposition: form-data; name=\"response_format\"\r\n\r\njson\r\n--{boundary}\r\nContent-Disposition: form-data; name=\"language\"\r\n\r\n{lang}\r\n--{boundary}--\r\n"
            )
            .as_bytes(),
        );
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
                let val = resp.json::<Value>().await.unwrap_or(json!({}));
                let text = val
                    .get("text")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_string();
                if is_stt_silence_hallucination(&text) {
                    return Json(json!({ "ok": true, "engine": "whisper_local", "text": "", "filtered_hallucination": true }));
                }
                return Json(json!({ "ok": true, "engine": "whisper_local", "text": text }));
            }
            Ok(resp) => {
                last_err = format!("whisper_local HTTP {}", resp.status().as_u16());
            }
            Err(e) => {
                last_err = format!("whisper_local: {e}");
            }
        }
    }

    let cfg = minus_rag::load_embed_config(&state.paths.data_dir);

    // 2. Katman: Cloudflare Workers AI (@cf/openai/whisper-large-v3-turbo)
    if let Some((acc, tok)) = minus_rag::discover_cloudflare_creds(&cfg) {
        let cf_url = format!(
            "https://api.cloudflare.com/client/v4/accounts/{}/ai/run/@cf/openai/whisper-large-v3-turbo",
            acc.trim()
        );
        match state
            .http
            .post(&cf_url)
            .bearer_auth(tok)
            .json(&json!({
                "audio": b64_body,
                "language": lang
            }))
            .timeout(Duration::from_secs(180))
            .send()
            .await
        {
            Ok(resp) if resp.status().is_success() => {
                if let Ok(val) = resp.json::<Value>().await {
                    let text = val
                        .pointer("/result/text")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .trim()
                        .to_string();
                    if !text.is_empty() && !is_stt_silence_hallucination(&text) {
                        return Json(json!({
                            "ok": true,
                            "engine": "cloudflare_whisper",
                            "text": text
                        }));
                    }
                    last_err = if text.is_empty() {
                        "cloudflare_whisper: bos metin".to_string()
                    } else {
                        "cloudflare_whisper: sessizlik halüsinasyonu filtrelendi".to_string()
                    };
                }
            }
            Ok(resp) => {
                let code = resp.status().as_u16();
                let txt = resp.text().await.unwrap_or_default();
                last_err = format!("cloudflare_whisper HTTP {code}: {}", txt.chars().take(180).collect::<String>());
            }
            Err(e) => {
                last_err = format!("cloudflare_whisper: {e}");
            }
        }
    }

    // 3. Katman: Gemini gemini-2.5-flash audio inline_data (4 anahtar dönüşümlü)
    for key in minus_rag::discover_gemini_keys(&cfg) {
        let gem_url = format!(
            "https://generativelanguage.googleapis.com/v1beta/models/gemini-2.5-flash:generateContent?key={key}"
        );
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
            .post(&gem_url)
            .json(&g_body)
            .timeout(Duration::from_secs(180))
            .send()
            .await
        {
            Ok(resp) if resp.status().is_success() => {
                if let Ok(val) = resp.json::<Value>().await {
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
                    return Json(json!({
                        "ok": true,
                        "engine": "gemini_stt",
                        "text": cleaned
                    }));
                }
            }
            Ok(resp) => {
                let code = resp.status().as_u16();
                last_err = format!("gemini_stt HTTP {code}");
            }
            Err(e) => {
                last_err = format!("gemini_stt: {e}");
            }
        }
    }

    Json(json!({
        "ok": false,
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
    }
}


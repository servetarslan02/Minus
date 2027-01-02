use super::decode_base64_simple;
use axum::{extract::State, Json};
use base64::Engine;
use minus_agent::AppState;
use serde_json::{json, Value};
use std::{sync::Arc, time::Instant};

const MAX_STT_AUDIO_BYTES: usize = 25 * 1024 * 1024;
const MAX_STT_BASE64_CHARS: usize = (MAX_STT_AUDIO_BYTES / 3 + 2) * 4;
const MAX_TTS_CHARS: usize = 4_000;
const VOICE: &str = "Kore";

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

/// Metni bulutta okutur.
pub async fn api_audio_tts(State(state): State<Arc<AppState>>, Json(body): Json<Value>) -> Json<Value> {
    let started = Instant::now();
    let text = body.get("input").or_else(|| body.get("text")).and_then(Value::as_str).unwrap_or_default().trim().to_string();
    if text.is_empty() {
        return Json(json!({ "ok": false, "error": "Okunacak metin boş." }));
    }
    if text.chars().count() > MAX_TTS_CHARS {
        return Json(json!({ "ok": false, "error": format!("Bir kerede en fazla {MAX_TTS_CHARS} karakter okunur.") }));
    }
    match minus_rag::speak(&state.paths.data_dir, &text, VOICE).await {
        Ok((sound, engine)) => {
            let ms = started.elapsed().as_millis() as u64;
            eprintln!("[minus-audio] tts ok (model={engine}, bytes={}, ms={ms})", sound.len());
            let audio = base64::engine::general_purpose::STANDARD.encode(sound);
            Json(json!({ "ok": true, "engine": engine, "ms": ms, "mime": "audio/wav", "audio_base64": audio }))
        }
        Err(e) => {
            eprintln!("[minus-audio] tts başarısız: {e}");
            Json(json!({ "ok": false, "error": format!("Seslendirilemedi ({e})") }))
        }
    }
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

/// Mikrofon kaydını bulutta yazıya çevirir.
pub async fn api_audio_stt(State(state): State<Arc<AppState>>, Json(body): Json<Value>) -> Json<Value> {
    let started = Instant::now();
    let mime = sanitize_audio_mime(body.get("mime").and_then(Value::as_str).unwrap_or("audio/webm"));
    let lang = sanitize_audio_lang(body.get("language").and_then(Value::as_str));
    let raw = body.get("audio_base64").and_then(Value::as_str).unwrap_or("").trim();
    let b64 = raw.split_once(',').map(|(_, r)| r).unwrap_or(raw).to_string();
    drop(body);
    if b64.len() > MAX_STT_BASE64_CHARS {
        return Json(json!({ "ok": false, "error": "Ses dosyası çok büyük (en fazla 25 MB)." }));
    }
    match decode_base64_simple(&b64) {
        Ok(bytes) if bytes.is_empty() => return Json(json!({ "ok": false, "error": "Ses verisi boş." })),
        Ok(_) => {}
        Err(e) => return Json(json!({ "ok": false, "error": e })),
    }
    match minus_rag::transcribe(&state.paths.data_dir, &b64, mime, &lang).await {
        Ok((text, engine)) => {
            let ms = started.elapsed().as_millis() as u64;
            let invented = is_stt_silence_hallucination(&text);
            eprintln!("[minus-audio] stt ok (model={engine}, chars={}, ms={ms})", text.chars().count());
            Json(json!({ "ok": true, "engine": engine, "text": if invented { "" } else { text.as_str() }, "ms": ms }))
        }
        Err(e) => {
            eprintln!("[minus-audio] stt başarısız: {e}");
            Json(json!({ "ok": false, "error": format!("Ses tanıma başarısız ({e})") }))
        }
    }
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


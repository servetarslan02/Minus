//! Motor akışındaki hata türleri ve iletileri.

use super::*;

#[derive(Debug)]
pub(in super::super) enum StreamError {
    /// Motor yanıtın ortasında kapandı ya da bağlantı koptu; aynı istek yeniden denenebilir.
    EngineLost(String),
    Failed(String),
}

impl StreamError {
    pub(super) fn from_engine(message: String) -> Self {
        if engine_is_down(&message) {
            Self::EngineLost(message)
        } else {
            Self::Failed(message)
        }
    }

    pub(in super::super) fn into_message(self) -> String {
        match self {
            Self::EngineLost(detail) => {
                format!("Model motoruna ulaşılamıyor. Ayrıntı: {}", truncate_utf8_chars(&detail, 300))
            }
            Self::Failed(message) => message,
        }
    }
}

/// Akıştaki hata iletisi. OpenAI uyumlu sunucular `data: {"error": …}`, bazıları `event: error` gönderir.
pub(in super::super) fn sse_error(event: Option<&str>, data: &str) -> Option<String> {
    let parsed: Option<Value> = serde_json::from_str(data).ok();
    let error = parsed.as_ref().and_then(|v| v.get("error")).filter(|e| !e.is_null());
    if error.is_none() && event != Some("error") {
        return None;
    }
    let message = error
        .and_then(|e| e.get("message").unwrap_or(e).as_str())
        .or_else(|| parsed.as_ref()?.get("message")?.as_str());
    Some(message.unwrap_or(data).to_string())
}

pub(in super::super) const NO_VISION_ERROR: &str = "Açık olan model görsel okuyamıyor. Görsel desteği açık bir modelle deneyin.";

/// Motorun isteği geri çevirme nedeni; ham JSON yerine içindeki ileti gösterilir.
pub(super) fn refusal_text(code: u16, body: &str) -> String {
    let message = sse_error(None, body).unwrap_or_else(|| body.to_string());
    let lower = message.to_lowercase();
    if lower.contains("without the vision") || lower.contains("image input is not supported") {
        return NO_VISION_ERROR.into();
    }
    format!("HTTP {code}: {message}")
}

/// Yerel motor (llama-server / Strata) henüz ağırlıkları VRAM'e yüklerken dönen geçici 503/loading hatalarını tanır.
/// Strata'nın "motor öldü" bildirimleri: akış içinde ya da 503 yanıtında gelir, beklemekle geçmez.
pub(super) fn engine_is_down(text: &str) -> bool {
    let low = text.to_ascii_lowercase();
    [
        "engine stopped",
        "engine ended",
        "engine exited",
        "engine restarted while",
        "engine is not running",
        "engine is unavailable",
        "engine could not be started",
        "engine did not start",
        "gpu reported a fatal error",
    ]
    .iter()
    .any(|phrase| low.contains(phrase))
}

pub(in super::super) fn is_model_loading_error(code: u16, txt: &str) -> bool {
    if engine_is_down(txt) {
        return false;
    }
    if code == 503 {
        return true;
    }
    let low = txt.to_ascii_lowercase();
    low.contains("loading model")
        || low.contains("model is loading")
        || low.contains("model loading")
        || low.contains("unavailable_error")
}

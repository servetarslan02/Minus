//! Hataların iki protokoldeki biçimi. İstemciler hatayı durum koduna ve türüne göre ele alır: bağlam taşmasında
//! sohbeti sıkıştırır, yoğunlukta bekleyip yeniden dener.

use minus_agent::is_context_overflow_error;
use serde_json::{json, Value};

#[derive(Clone, Debug, PartialEq)]
pub struct ProxyError {
    pub status: u16,
    pub message: String,
    pub context_overflow: bool,
    /// Motorun istediği bekleme süresi (saniye).
    pub retry_after: Option<u64>,
}

impl ProxyError {
    pub fn new(status: u16, message: impl Into<String>) -> Self {
        let message = message.into();
        let context_overflow = is_context_overflow_error(status, &message);
        Self { status, message, context_overflow, retry_after: None }
    }

    pub fn bad_request(message: impl Into<String>) -> Self {
        Self { status: 400, message: message.into(), context_overflow: false, retry_after: None }
    }

    /// Motorun hata gövdesi: içindeki ileti çıkarılır, JSON metni istemciye ham gösterilmez.
    pub fn from_engine(status: u16, body: &str, retry_after: Option<u64>) -> Self {
        let parsed = serde_json::from_str::<Value>(body).ok();
        let message = parsed.as_ref().and_then(error_message).unwrap_or_else(|| body.trim().chars().take(2000).collect());
        let mut error = Self::new(status, if message.is_empty() { format!("Motor {status} hatası döndürdü.") } else { message });
        error.context_overflow |= is_context_overflow_error(status, body);
        if error.context_overflow {
            error.status = 400;
        }
        error.retry_after = retry_after;
        error
    }

    /// Akışın içinde gelen hata olayı; olay hata değilse `None`.
    pub fn from_event(event: Option<&str>, value: &Value) -> Option<Self> {
        let error = value.get("error").filter(|e| !e.is_null());
        if error.is_none() && event != Some("error") {
            return None;
        }
        let body = error.unwrap_or(value);
        let number = |v: Option<&Value>| v.and_then(Value::as_u64).filter(|c| (400..600).contains(c)).map(|c| c as u16);
        let status = number(body.get("code")).or_else(|| number(body.get("status"))).or_else(|| number(value.get("status"))).unwrap_or(500);
        Some(Self::from_engine(status, &value.to_string(), None))
    }

    fn anthropic_kind(&self) -> &'static str {
        match self.status {
            _ if self.context_overflow => "invalid_request_error",
            400 | 422 => "invalid_request_error",
            401 => "authentication_error",
            403 => "permission_error",
            404 => "not_found_error",
            413 => "request_too_large",
            429 => "rate_limit_error",
            503 | 529 => "overloaded_error",
            504 => "timeout_error",
            _ => "api_error",
        }
    }

    /// Claude Code bağlam taşmasını bu sözcüklerden tanır ve sohbeti sıkıştırıp yeniden dener.
    fn anthropic_message(&self) -> String {
        if !self.context_overflow || self.message.contains("prompt is too long") {
            return self.message.clone();
        }
        let numbers: Vec<u64> = self.message.split(|c: char| !c.is_ascii_digit()).filter_map(|n| n.parse().ok()).filter(|n| *n >= 256).collect();
        match (numbers.iter().max(), numbers.iter().min()) {
            (Some(asked), Some(limit)) if asked > limit => format!("prompt is too long: {asked} tokens > {limit} maximum"),
            _ => format!("prompt is too long: {}", self.message),
        }
    }

    pub fn anthropic_body(&self) -> Value {
        json!({ "type": "error", "error": { "type": self.anthropic_kind(), "message": self.anthropic_message() } })
    }

    pub fn openai_code(&self) -> &'static str {
        match self.status {
            _ if self.context_overflow => "context_length_exceeded",
            400 | 413 | 422 => "invalid_request",
            401 | 403 => "invalid_api_key",
            404 => "model_not_found",
            429 => "rate_limit_exceeded",
            503 | 529 => "server_is_overloaded",
            _ => "server_error",
        }
    }

    pub fn openai_body(&self) -> Value {
        let kind = if self.status < 500 { "invalid_request_error" } else { "server_error" };
        json!({ "error": { "message": self.message, "type": kind, "code": self.openai_code(), "param": Value::Null } })
    }
}

fn error_message(body: &Value) -> Option<String> {
    let error = body.get("error").unwrap_or(body);
    let text = error.as_str().or_else(|| error.get("message")?.as_str()).or_else(|| body.get("message")?.as_str()).or_else(|| body.get("detail")?.as_str())?;
    Some(text.trim().to_string()).filter(|t| !t.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn engine_errors_take_the_shape_each_client_understands() {
        let overflow = ProxyError::from_engine(
            400,
            r#"{"error":{"code":400,"message":"the request exceeds the available context size, n_prompt_tokens: 40210, n_ctx: 32768","type":"exceed_context_size_error"}}"#,
            None,
        );
        let body = overflow.anthropic_body();
        assert_eq!(body["error"]["type"], "invalid_request_error");
        assert_eq!(body["error"]["message"], "prompt is too long: 40210 tokens > 32768 maximum");
        assert_eq!(overflow.openai_body()["error"]["code"], "context_length_exceeded");

        let busy = ProxyError::from_engine(503, r#"{"error":{"message":"Loading model"}}"#, Some(3));
        assert_eq!(busy.anthropic_body(), json!({ "type": "error", "error": { "type": "overloaded_error", "message": "Loading model" } }));
        assert_eq!(busy.retry_after, Some(3));
        assert_eq!(ProxyError::from_engine(500, "düz metin", None).openai_body()["error"]["message"], "düz metin");
        assert_eq!(ProxyError::from_engine(502, "", None).message, "Motor 502 hatası döndürdü.");
    }

    #[test]
    fn stream_errors_are_recognised_and_normal_chunks_are_not() {
        let value = json!({ "error": { "code": 500, "message": "engine stopped" } });
        assert_eq!(ProxyError::from_event(None, &value).unwrap().message, "engine stopped");
        assert!(ProxyError::from_event(Some("error"), &json!({ "message": "dur" })).is_some());
        assert!(ProxyError::from_event(None, &json!({ "choices": [], "error": null })).is_none());
    }
}

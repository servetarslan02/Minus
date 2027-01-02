//! Motora gidecek isteği hazırlar.

use super::*;

/// Bir model turunun değişmeyen girdileri.
#[derive(Clone, Copy)]
pub(in super::super) struct RoundRequest<'a> {
    pub(in super::super) state_bg: &'a Arc<AppState>,
    pub(in super::super) job_bg: &'a Arc<StreamJob>,
    pub(in super::super) backend_base: &'a str,
    pub(in super::super) request_model: &'a str,
    pub(in super::super) cloud_provider: Option<&'a minus_agent::cloud::CloudProviderConfig>,
    pub(in super::super) messages: &'a [Value],
    pub(in super::super) tools_schema: &'a Value,
    /// `false` ise araç tanımları istemde kalır (önbellek bozulmaz) ama model araç çağıramaz.
    pub(in super::super) allow_tools: bool,
    pub(in super::super) reasoning_effort_bg: &'a str,
    /// En çok bu kadar belirteç düşünülür; istem metnini değiştirmez.
    pub(in super::super) thinking_budget: Option<u64>,
    pub(in super::super) max_tokens: Option<u64>,
    pub(in super::super) round: usize,
    pub(in super::super) round_prompt_tok: u64,
    pub(in super::super) prev_cached_ctx: u64,
    pub(in super::super) can_retry_overflow: bool,
}

/// Sohbet isteğinin gövdesi. Önek ısıtması da aynı gövdeyi gönderir ki motor aynı metni görsün.
pub(in super::super) fn chat_payload(model: &str, messages: &[Value], tools: &Value, effort: &str) -> Value {
    let thinking = effort != "off";
    json!({
        "model": model,
        "messages": messages,
        "stream": true,
        "stream_options": { "include_usage": true },
        "cache_prompt": true,
        "tools": tools,
        "tool_choice": "auto",
        "reasoning_effort": if thinking { effort } else { "none" },
        "chat_template_kwargs": {
            "enable_thinking": thinking,
            "preserve_thinking": thinking,
            "reasoning_effort": effort
        }
    })
}

/// Modelin Strata profilindeki örnekleme ayarlarını isteğe yazar.
pub(in super::super) fn apply_model_sampling(payload: &mut Value, model: &str) {
    const KEYS: [&str; 9] = [
        "temperature", "top_p", "top_k", "min_p", "repetition_penalty", "presence_penalty", "frequency_penalty", "penalty_last_n", "seed",
    ];
    let config = minus_agent::find_strata_config_for_model(model);
    let Some(sampling) = config.as_ref().and_then(|c| c["sampling"].as_object()) else {
        return;
    };
    for key in KEYS {
        if let Some(value) = sampling.get(key).filter(|v| key != "penalty_last_n" || v.as_u64() != Some(0)) {
            payload[key] = value.clone();
        }
    }
}

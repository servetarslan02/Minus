//! Örnekleme ayarları.

use super::*;

/// Örnekleme ayarları.
pub(super) fn apply_sampling(obj: &mut serde_json::Map<String, Value>, patch: &Value, get_str: &dyn Fn(&str) -> Option<String>) {
    // Sampling block (native-settings.mjs: temperature, top_p, top_k 1..64, min_p, repetition_penalty, presence_penalty, frequency_penalty, penalty_last_n, seed)
    {
        let mut samp = obj
            .get("sampling")
            .and_then(|v| v.as_object())
            .cloned()
            .unwrap_or_default();
        let mut samp_touched = false;
        if let Some(t) = get_str("temp").and_then(|s| s.parse::<f64>().ok()) {
            samp.insert("temperature".to_string(), json!(t.clamp(0.0, 10.0)));
            samp_touched = true;
        }
        if let Some(p) = get_str("top-p").and_then(|s| s.parse::<f64>().ok()) {
            samp.insert("top_p".to_string(), json!(p.clamp(0.01, 1.0)));
            samp_touched = true;
        }
        if let Some(k) = get_str("top-k").and_then(|s| s.parse::<u64>().ok()) {
            samp.insert("top_k".to_string(), json!(k.clamp(1, 64)));
            samp_touched = true;
        }
        if let Some(mp) = get_str("strata_min_p").and_then(|s| s.parse::<f64>().ok()) {
            samp.insert("min_p".to_string(), json!(mp.clamp(0.0, 1.0)));
            samp_touched = true;
        }
        if let Some(rp) = get_str("strata_repetition_penalty").and_then(|s| s.parse::<f64>().ok()) {
            samp.insert("repetition_penalty".to_string(), json!(rp.clamp(0.1, 10.0)));
            samp_touched = true;
        }
        if let Some(pp) = get_str("strata_presence_penalty").and_then(|s| s.parse::<f64>().ok()) {
            samp.insert("presence_penalty".to_string(), json!(pp.clamp(0.0, 10.0)));
            samp_touched = true;
        }
        if let Some(fp) = get_str("strata_frequency_penalty").and_then(|s| s.parse::<f64>().ok()) {
            samp.insert("frequency_penalty".to_string(), json!(fp.clamp(0.0, 10.0)));
            samp_touched = true;
        }
        if let Some(pln) = get_str("strata_penalty_last_n").and_then(|s| s.parse::<u64>().ok()) {
            samp.insert("penalty_last_n".to_string(), json!(pln.min(1048576)));
            samp_touched = true;
        }
        if patch.get("strata_seed").is_some() {
            if let Some(sd) = get_str("strata_seed").and_then(|s| s.parse::<u64>().ok()).filter(|&n| n >= 1) {
                samp.insert("seed".to_string(), json!(sd.min(2147483647)));
            } else {
                samp.remove("seed");
            }
            samp_touched = true;
        }
        if samp_touched {
            obj.insert("sampling".to_string(), Value::Object(samp));
        }
    }
}

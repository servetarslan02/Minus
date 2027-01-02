//! Bellek ve motor seçenekleri.

use super::*;

/// Bellek, önbellek ve motor seçenekleri.
#[allow(clippy::too_many_arguments)]
pub(super) fn apply_options(obj: &mut serde_json::Map<String, Value>, patch: &Value, before: &Value, vram_reserve: Option<String>, parallel: Option<String>, reasoning_budget: Option<String>, effort_position: Option<String>, anthropic_thinking: Option<String>, idle_unload_s: Option<String>, engine_silence_s: Option<String>, vision_tokens: Option<String>, vision_min_tokens: Option<String>, aliases_raw: Option<String>, _vision: Option<bool>, prompt_cache_spread: Option<bool>, vram_elastic: Option<bool>, batch_mtp: Option<bool>, fit_max_tokens: Option<bool>, lazy_load: Option<bool>, api_monitor: Option<bool>) {

    if let Some(ref vr) = vram_reserve
        && vr.parse::<u64>().is_ok() {
            let ua = obj
                .entry("user_args")
                .or_insert_with(|| json!([]))
                .as_array_mut();
            if let Some(arr) = ua {
                set_arg_val(arr, "--vram-reserve-mib", vr);
            }
        }
    strata_settings::apply_guessing(obj, before, patch);
    if let Some(pcs) = prompt_cache_spread {
        obj.insert("prompt_cache_spread".to_string(), json!(pcs));
    }
    if let Some(ve) = vram_elastic {
        obj.insert("vram_elastic".to_string(), json!(ve));
    }
    if let Some(bm) = batch_mtp {
        obj.insert("batchMtp".to_string(), json!(bm));
    }
    if let Some(ref par) = parallel
        && let Ok(n) = par.parse::<u64>() {
            let clamped = n.clamp(1, 8);
            if clamped == 1 {
                obj.remove("parallel");
            } else {
                obj.insert("parallel".to_string(), json!(clamped));
            }
        }
    if let Some(ref rb) = reasoning_budget
        && let Ok(n) = rb.parse::<u64>() {
            if n == 0 {
                obj.remove("reasoning_budget_tokens");
            } else {
                obj.insert("reasoning_budget_tokens".to_string(), json!(n));
            }
        }
    if let Some(fmt) = fit_max_tokens {
        obj.insert("fit_max_tokens".to_string(), json!(fmt));
    }
    if let Some(ref ep) = effort_position {
        let e = ep.to_ascii_lowercase();
        if e == "start" || e == "end" {
            obj.insert("effort_position".to_string(), json!(e));
        }
    }
    if let Some(ref at) = anthropic_thinking {
        let a = at.to_ascii_lowercase();
        if a == "model" || a == "on_request" {
            obj.insert("anthropic_thinking".to_string(), json!(a));
        }
    }
    if let Some(ref iu) = idle_unload_s
        && let Ok(n) = iu.parse::<u64>() {
            if n == 0 {
                obj.remove("idle_unload_s");
            } else {
                obj.insert("idle_unload_s".to_string(), json!(n));
            }
        }
    if let Some(ll) = lazy_load {
        obj.insert("lazy_load".to_string(), json!(ll));
    }
    if let Some(ref es) = engine_silence_s
        && let Ok(n) = es.parse::<u64>() {
            obj.insert("engine_silence_s".to_string(), json!(n));
        }
    if let Some(am) = api_monitor {
        obj.insert("api_monitor".to_string(), json!(am));
    }
    apply_vision_tokens(obj, vision_tokens, vision_min_tokens);
    if let Some(al) = aliases_raw {
        let list: Vec<String> = al
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        if list.is_empty() {
            obj.remove("aliases");
        } else {
            obj.insert("aliases".to_string(), json!(list));
        }
    }
}

fn apply_vision_tokens(obj: &mut serde_json::Map<String, Value>, vision_tokens: Option<String>, vision_min_tokens: Option<String>) {
    if let Some(ref vt) = vision_tokens
        && let Ok(n) = vt.parse::<u64>()
            && (1..=16384).contains(&n) {
                obj.insert("vision_tokens".to_string(), json!(n));
                strata_settings::set_image_tokens(obj, "max_tokens", n);
            }
    if let Some(ref vmt) = vision_min_tokens
        && let Ok(n) = vmt.parse::<u64>() {
            if n == 0 {
                obj.remove("vision_min_tokens");
                if let Some(vision) = obj.get_mut("vision").and_then(|v| v.as_object_mut()) {
                    vision.remove("min_tokens");
                }
            } else if n <= 16384 {
                obj.insert("vision_min_tokens".to_string(), json!(n));
                strata_settings::set_image_tokens(obj, "min_tokens", n);
            }
        }
}

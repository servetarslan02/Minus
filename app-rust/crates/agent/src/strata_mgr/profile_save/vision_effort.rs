//! Görme, düşünme düzeyi ve RAM.

use super::*;

/// Görme, düşünme düzeyi ve RAM payı.
// `patch` yalnız sınamada toplam RAM vermek için okunur.
#[cfg_attr(not(test), allow(unused_variables))]
pub(super) fn apply_vision_effort(obj: &mut serde_json::Map<String, Value>, patch: &Value, before: &Value, is_glimmer_cfg: bool, effort: Option<String>, ram_keep: Option<String>, vision: Option<bool>) {
    if let Some(vis) = vision {
        obj.insert("ui_vision_enabled".to_string(), json!(vis));
    }
    if let Some(ref ef) = effort {
        let low = ef.to_ascii_lowercase();
        if low == "off" || low == "none" {
            obj.insert("thinking".to_string(), json!("off"));
            obj.insert("ui_thinking_written".to_string(), json!("off"));
            obj.insert("effort".to_string(), json!("off"));
            if is_glimmer_cfg || obj.contains_key("reasoning_effort") {
                obj.insert("reasoning_effort".to_string(), json!("off"));
            }
        } else {
            obj.insert("thinking".to_string(), json!("on"));
            obj.insert("ui_thinking_written".to_string(), json!("on"));
            obj.insert("effort".to_string(), json!(low));
            if is_glimmer_cfg || obj.contains_key("reasoning_effort") {
                obj.insert("reasoning_effort".to_string(), json!(low));
            }
        }
    }
    let shown_ram_keep = before.pointer("/env/STRATA_RAM_KEEP_GIB").map(|v| v.as_str().map_or_else(|| v.to_string(), str::to_string));
    let has_budget = before["args"].as_array().is_some_and(|args| has_arg_flag(args, "--resident-budget-gib"));
    if let Some(ref rk) = ram_keep
        && !(has_budget && shown_ram_keep.as_deref() == Some(rk))
        && let Ok(rk_val) = rk.parse::<u64>() {
            let env_obj = obj
                .entry("env")
                .or_insert_with(|| json!({}))
                .as_object_mut();
            if let Some(eo) = env_obj {
                eo.insert("STRATA_RAM_KEEP_GIB".to_string(), json!(rk));
            }
            #[cfg(test)]
            let test_total_ram = patch
                .get("_test_total_ram_gib")
                .and_then(|v| v.as_f64())
                .filter(|f| f.is_finite() && *f > 0.0);
            #[cfg(not(test))]
            let test_total_ram: Option<f64> = None;
            let total_ram = test_total_ram.or_else(|| detect_ram_gib().map(|(t, _)| t)).unwrap_or(0.0);
            let budget = compute_resident_budget_gib(total_ram, rk_val);
            let min_free_mib = rk_val.saturating_mul(1024);
            for arr_key in ["args", "args_written", "user_args"] {
                if let Some(arr) = obj.get_mut(arr_key).and_then(|v| v.as_array_mut()) {
                    if let Some(b) = budget {
                        set_arg_val(arr, "--resident-budget-gib", &b.to_string());
                        set_arg_val(arr, "--ple-io", "direct");
                    } else if rk_val == 0 {
                        remove_arg_with_val(arr, "--resident-budget-gib");
                    }
                    // --resident-budget-gib Strata'nın RAM_OWN_FLAGS listesinde olduğu için
                    // ram_floor_args() otomatik --conversation-cache-min-free-mib eklemez;
                    // park edilmiş sohbet önbelleği için aynı RAM tabanını doğrudan yaz.
                    if rk_val > 0 && min_free_mib > 2560 {
                        set_arg_val(arr, "--conversation-cache-min-free-mib", &min_free_mib.to_string());
                    } else {
                        remove_arg_with_val(arr, "--conversation-cache-min-free-mib");
                    }
                }
            }
        }
}

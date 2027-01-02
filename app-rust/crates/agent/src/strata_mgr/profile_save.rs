//! Ayar değişikliğini doğrulayıp profile yazar.

use super::*;

mod run_args;
use run_args::*;
mod engine_options;
use engine_options::*;
mod sampling;
use sampling::*;
mod vision_effort;
use vision_effort::*;
mod file_roles;
use file_roles::*;

/// Strata `native-instances/*.json` içindeki motor ayarlarını `api_key` ve dosya yollarına dokunmadan günceller.
pub fn update_strata_native_config(config_path: &Path, patch: &Value) -> Result<Value, String> {
    let _writing = profile_write_lock();
    let shown = parse_strata_native_config_summary(config_path);
    strata_settings::validate_strata_patch(patch, shown.as_ref())?;
    let patch = &shown.map_or_else(|| patch.clone(), |shown| strata_settings::changed_only(patch, &shown));
    let raw = fs::read_to_string(config_path)
        .map_err(|e| format!("Strata yapılandırması okunamadı ({}): {e}", config_path.display()))?;
    let mut cfg: Value = serde_json::from_str(strip_utf8_bom(&raw))
        .map_err(|e| format!("Strata yapılandırması JSON hatası: {e}"))?;
    let before = cfg.clone();
    let Some(obj) = cfg.as_object_mut() else {
        return Err("Geçersiz Strata yapılandırma nesnesi".to_string());
    };

    let get_str = |k: &str| patch_text(patch, k);

    let ctx_size = get_str("ctx-size").or_else(|| get_str("max_context"));
    let kv = get_str("strata_kv").or_else(|| get_str("kv"));
    let expert_cache = get_str("strata_expert_cache").or_else(|| get_str("expert_cache"));
    let vram_reserve = get_str("strata_vram_reserve").or_else(|| get_str("vram_reserve_mib"));
    let prefill = get_str("strata_prefill").or_else(|| get_str("prefill"));
    let spec_min_p = get_str("strata_spec_min_p").or_else(|| get_str("spec_min_p"));
    let kv_resident = get_str("strata_kv_resident").or_else(|| get_str("kv_resident"));
    let resource_profile = get_str("strata_resource_profile").or_else(|| get_str("resource_profile"));
    let effort = get_str("reasoning-effort").or_else(|| get_str("effort"));
    let ram_keep = get_str("strata_ram_keep_gib").or_else(|| get_str("ram_keep_gib"));
    let vision = patch
        .get("strata_vision")
        .or_else(|| patch.get("vision"))
        .and_then(|v| v.as_bool());
    let kv_grow = patch
        .get("strata_kv_grow")
        .or_else(|| patch.get("kv_grow"))
        .and_then(|v| v.as_bool());
    let prompt_cache_spread = patch
        .get("strata_prompt_cache_spread")
        .or_else(|| patch.get("prompt_cache_spread"))
        .and_then(|v| v.as_bool());
    let vram_elastic = patch
        .get("strata_vram_elastic")
        .or_else(|| patch.get("vram_elastic"))
        .and_then(|v| v.as_bool());
    let batch_mtp = patch
        .get("strata_batch_mtp")
        .or_else(|| patch.get("batchMtp"))
        .and_then(|v| v.as_bool());
    let fit_max_tokens = patch
        .get("strata_fit_max_tokens")
        .or_else(|| patch.get("fit_max_tokens"))
        .and_then(|v| v.as_bool());
    let lazy_load = patch
        .get("strata_lazy_load")
        .or_else(|| patch.get("lazy_load"))
        .and_then(|v| v.as_bool());
    let api_monitor = patch
        .get("strata_api_monitor")
        .or_else(|| patch.get("api_monitor"))
        .and_then(|v| v.as_bool());
    let parallel = get_str("strata_parallel").or_else(|| get_str("parallel"));
    let reasoning_budget = get_str("strata_reasoning_budget_tokens").or_else(|| get_str("reasoning_budget_tokens"));
    let effort_position = get_str("strata_effort_position").or_else(|| get_str("effort_position"));
    let anthropic_thinking = get_str("strata_anthropic_thinking").or_else(|| get_str("anthropic_thinking"));
    let idle_unload_s = get_str("strata_idle_unload_s").or_else(|| get_str("idle_unload_s"));
    let engine_silence_s = get_str("strata_engine_silence_s").or_else(|| get_str("engine_silence_s"));
    let vision_tokens = get_str("strata_vision_tokens").or_else(|| get_str("vision_tokens"));
    let vision_min_tokens = get_str("strata_vision_min_tokens").or_else(|| get_str("vision_min_tokens"));
    let aliases_raw = patch.get("strata_aliases").or_else(|| patch.get("aliases")).and_then(|v| v.as_str()).map(|s| s.to_string());

    apply_port_and_profile(obj, patch, resource_profile.as_deref());

    let is_glimmer_cfg = is_glimmer(obj);

    apply_run_args(obj, is_glimmer_cfg, ctx_size.clone(), kv.clone(), expert_cache.clone(), vram_reserve.clone(), prefill.clone(), spec_min_p.clone(), kv_resident.clone(), vision, kv_grow, prompt_cache_spread, vram_elastic, batch_mtp);
    apply_options(obj, patch, &before, vram_reserve.clone(), parallel.clone(), reasoning_budget.clone(), effort_position.clone(), anthropic_thinking.clone(), idle_unload_s.clone(), engine_silence_s.clone(), vision_tokens.clone(), vision_min_tokens.clone(), aliases_raw.clone(), vision, prompt_cache_spread, vram_elastic, batch_mtp, fit_max_tokens, lazy_load, api_monitor);
    apply_sampling(obj, patch, &get_str);
    apply_vision_effort(obj, patch, &before, is_glimmer_cfg, effort.clone(), ram_keep.clone(), vision);
    apply_file_roles(obj, patch, is_glimmer_cfg)?;
    strata_settings::apply_advanced(obj, patch)?;
    strata_settings::release_old_pins(obj, &before, patch);
    strata_settings::align(obj);
    // Motor hâlâ açıldığı profille çalışır: önceki kayıttan kalan değişiklik de yeniden başlatma bekler.
    let restart = strata_settings::needs_restart(&engine_profile(config_path, Some(&before)).unwrap_or(before), &cfg);
    write_strata_profile(config_path, &cfg)?;

    let mut summary = parse_strata_native_config_summary(config_path)
        .ok_or_else(|| "Güncellenen yapılandırma tekrar okunamadı".to_string())?;
    summary["needs_restart"] = json!(restart);
    Ok(summary)
}

fn patch_text(patch: &Value, k: &str) -> Option<String> {
    let get_str = |k: &str| -> Option<String> {
        patch.get(k).and_then(|v| {
            let s = v
                .as_str()
                .map(|x| x.trim().to_string())
                .unwrap_or_else(|| v.to_string());
            if s.is_empty() || s == "null" {
                None
            } else {
                Some(s)
            }
        })
    };
    get_str(k)
}

fn apply_port_and_profile(obj: &mut serde_json::Map<String, Value>, patch: &Value, resource_profile: Option<&str>) {
    if let Some(p) = patch
        .get("port")
        .or_else(|| patch.get("strata_port"))
        .and_then(|v| v.as_u64())
        .filter(|&p| (1024..=65535).contains(&p))
    {
        obj.insert("port".to_string(), json!(p));
    } else if obj.get("port").and_then(|v| v.as_u64()).is_none() {
        obj.insert("port".to_string(), json!(18500));
    }
    if let Some(rp) = resource_profile {
        let norm_rp = if rp.eq_ignore_ascii_case("performance") {
            "performance"
        } else {
            "work"
        };
        obj.insert("ui_resource_profile".to_string(), json!(norm_rp));
    }
}

fn is_glimmer(obj: &serde_json::Map<String, Value>) -> bool {
    
    obj
        .get("arch")
        .and_then(|v| v.as_str())
        .map(|s| s.to_ascii_lowercase().contains("glimmer"))
        .unwrap_or(false)
        || obj
            .get("family")
            .and_then(|v| v.as_str())
            .map(|s| s.eq_ignore_ascii_case("glimmer"))
            .unwrap_or(false)
}

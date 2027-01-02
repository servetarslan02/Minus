//! Dışarıdan sahiplenilen Strata profilleri.

use super::*;

/// `hf_dir/models` dışında duran, sahiplenilmiş Strata profilleri.
#[allow(clippy::too_many_arguments)]
pub(super) fn add_external_profiles(model_config: &ModelConfig, strata_starting: bool, state: &AppState, active_model: &str, active_strata_cfg_path: &str, active_strata_model_id: &str, strata_running: bool, llama_running: bool, models: &mut Vec<Value>) {
    // 1b. Özel/harici klasörden adopt edilmiş Strata profilleri (hf_dir/models dışında duranlar)
    {
        let existing_cfg_paths: std::collections::HashSet<String> = models
            .iter()
            .filter_map(|m| m.pointer("/strata_config/config_path").and_then(|v| v.as_str()))
            .map(&norm_path)
            .collect();
        let existing_model_names: std::collections::HashSet<String> = models
            .iter()
            .filter_map(|m| m.pointer("/strata_config/model_name").and_then(|v| v.as_str()))
            .map(|s| s.to_ascii_lowercase())
            .collect();
        // Deterministik sıralama: model_name'e göre tekilleştir (port 18500 öncelikli) ve alfabetik sırala
        let mut dedup_extra: BTreeMap<String, Value> = BTreeMap::new();
        for cfg in list_strata_native_configs() {
            let cfg_path = norm_path(cfg.get("config_path").and_then(|v| v.as_str()).unwrap_or(""));
            let model_name = cfg.get("model_name").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let mn_low = model_name.to_ascii_lowercase();
            if model_name.is_empty()
                || existing_cfg_paths.contains(&cfg_path)
                || existing_model_names.contains(&mn_low)
            {
                continue;
            }
            let is_18500 = cfg.get("port").and_then(|v| v.as_u64()) == Some(18500);
            let replace = match dedup_extra.get(&mn_low) {
                None => true,
                Some(prev) => {
                    let prev_18500 = prev.get("port").and_then(|v| v.as_u64()) == Some(18500);
                    // Çalışan profil listenin başında gelir ve aynı adlı ikizine yerini bırakmaz.
                    let prev_runs = prev["config_path"].as_str().is_some_and(|p| minus_agent::strata_mgr::is_active_strata_config(Path::new(p)));
                    is_18500 && !prev_18500 && !prev_runs
                }
            };
            if replace {
                dedup_extra.insert(mn_low, cfg);
            }
        }
        let running_cfg_norm = norm_path(active_strata_cfg_path);
        let running_id_low = active_strata_model_id.trim().to_ascii_lowercase();
        for (mn_low, cfg) in dedup_extra {
            let model_name = cfg.get("model_name").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let this_cfg_norm = norm_path(cfg.get("config_path").and_then(|v| v.as_str()).unwrap_or(""));
            let shape_title = cfg.get("shape_title").and_then(|v| v.as_str()).unwrap_or(&model_name);
            let native_path = cfg.get("native_path").and_then(|v| v.as_str()).unwrap_or("");
            let quant = detect_quant_from_name(if !native_path.is_empty() { native_path } else { &model_name });
            let size_bytes = if !native_path.is_empty() {
                fs::metadata(native_path).map(|m| m.len()).unwrap_or(0)
            } else {
                0
            };
            let active_match = if !running_cfg_norm.is_empty() && !this_cfg_norm.is_empty() {
                this_cfg_norm == running_cfg_norm
            } else if !running_id_low.is_empty() {
                mn_low == running_id_low || format!("strata-{mn_low}") == running_id_low
            } else {
                let active_low = active_model.to_ascii_lowercase();
                active_low == mn_low || active_low == format!("strata-{mn_low}")
            };
            models.push(json!({
                "id": format!("strata-{model_name}"),
                "name": format!("Strata — {shape_title}"),
                "quant": quant,
                "repo": format!("Strata · {}", cfg.get("config_source").and_then(|v| v.as_str()).unwrap_or("profile")),
                "provider": "strata",
                "base_url": format!("{}/v1", state.paths.strata_base()),
                "in_ini": Value::Null,
                "path": Path::new(native_path).parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_else(|| native_path.to_string()),
                "missing_on_disk": false,
                "is_complete": true,
                "size_gb": round2(size_bytes as f64 / (1024.0 * 1024.0 * 1024.0)),
                "shards": "1/1",
                "kind": "strata",
                "active_strata": active_match && strata_running && !llama_running,
                "starting_strata": active_match && strata_starting,
                "has_strata_config": true,
                "ini_config": strata_model_opts(model_config, &mn_low),
                "yaml_config": strata_model_opts(model_config, &mn_low),
                "strata_config": cfg
            }));
        }
    }
}

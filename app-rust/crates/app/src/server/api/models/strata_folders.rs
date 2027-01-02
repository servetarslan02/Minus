//! Strata model klasörlerinin taranması.

use super::*;

/// 1. Strata modelleri: `<hf_dir>/models/<alt_klasor>`.
#[allow(clippy::too_many_arguments)]
pub(super) fn add_strata_folders(model_config: &ModelConfig, strata_starting: bool, state: &AppState, hf_dir: &Path, active_model: &str, active_strata_cfg_path: &str, active_strata_model_id: &str, strata_running: bool, llama_running: bool, models: &mut Vec<Value>, mmprojs: &mut Vec<Value>, drafts: &mut Vec<Value>) {
    // 1. Strata modelleri: <hf_dir>/models/<alt_klasor>
    let strata_root = hf_dir.join("models");
    if strata_root.is_dir() {
        let mut subdirs: Vec<PathBuf> = fs::read_dir(&strata_root)
            .ok()
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| !is_symlink_or_junction(p) && p.is_dir())
            .collect();
        subdirs.sort();

        for dir in subdirs {
            let folder_name = dir
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("strata")
                .to_string();
            let mut files = Vec::new();
            collect_files_recursive_bounded(&dir, &mut files, 0, MODEL_SCAN_MAX_DEPTH, MODEL_SCAN_MAX_FILES);

            let (total_bytes, mut main_ggufs) = sort_folder_files(&files, mmprojs, drafts);

            if main_ggufs.is_empty() && total_bytes == 0 {
                continue;
            }
            main_ggufs.sort_by_key(|(p, _)| p.to_string_lossy().to_string());
            let model_bytes: u64 = main_ggufs.iter().map(|(_, sz)| *sz).sum();
            let primary_name = main_ggufs
                .iter()
                .find(|(p, _)| {
                    let s = p.to_string_lossy().to_ascii_lowercase();
                    s.contains("00001-of-")
                })
                .or_else(|| main_ggufs.first())
                .map(|(p, _)| p.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string())
                .unwrap_or_else(|| folder_name.clone());
            let quant = detect_quant_from_name(&primary_name);
            let folder_low = folder_name.to_ascii_lowercase();
            let display_name = format!("Strata — {folder_name}");
            let id = format!("strata-{folder_name}");
            let strata_yaml_cfg = strata_model_opts(model_config, &folder_name);
            let shard_cnt = main_ggufs.len().max(1);
            let mut shard_ok = !main_ggufs.is_empty();
            // Strata karışık önekli shard'ları (ör. GSQ-RCO-...-00001-of-00002 + UD-Q6_K_XL-...-00002-of-00002)
            // ve eki olmayan trunk*.gguf dosyalarını aynı klasörde eşleştirebilir; önek yerine
            // toplam parça sayısına göre benzersiz indeks kümesini (1..=total) doğrula.
            let mut shards_by_total: HashMap<usize, std::collections::HashSet<usize>> = HashMap::new();
            for (p, _) in &main_ggufs {
                let fnm = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
                if let Some((_prefix, idx, total)) = parse_gguf_shard_name(fnm) {
                    shards_by_total.entry(total).or_default().insert(idx);
                }
            }
            for (total, indices) in &shards_by_total {
                if !(1..=*total).all(|i| indices.contains(&i)) {
                    shard_ok = false;
                }
            }
            let strata_native_cfg = find_strata_config_for_folder(&dir, &folder_name);
            let active_match = is_running_folder(strata_native_cfg.as_ref(), &folder_low, active_model, active_strata_cfg_path, active_strata_model_id);
            models.push(json!({
                "id": id,
                "name": display_name,
                "quant": quant,
                "repo": format!("Strata · models/{folder_name}"),
                "provider": "strata",
                "base_url": format!("{}/v1", state.paths.strata_base()),
                "in_ini": Value::Null,
                "path": dir.to_string_lossy(),
                "missing_on_disk": false,
                "is_complete": shard_ok,
                "size_gb": round2(model_bytes as f64 / (1024.0 * 1024.0 * 1024.0)),
                "shards": format!("{shard_cnt}/{shard_cnt}"),
                "kind": "strata",
                "active_strata": active_match && strata_running && !llama_running,
                "starting_strata": active_match && strata_starting,
                "has_strata_config": strata_native_cfg.is_some(),
                "ini_config": strata_yaml_cfg.clone(),
                "yaml_config": strata_yaml_cfg,
                "strata_config": strata_native_cfg
            }));
        }
    }
}

fn sort_folder_files(files: &[(PathBuf, u64)], mmprojs: &mut Vec<Value>, drafts: &mut Vec<Value>) -> (u64, Vec<(PathBuf, u64)>) {
    let mut total_bytes: u64 = 0;
    let mut main_ggufs: Vec<(PathBuf, u64)> = Vec::new();
    let mut seen_mmproj = std::collections::HashSet::new();

    for (p, sz) in files {
        let fname = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let flower = fname.to_ascii_lowercase();
        if flower.ends_with(".done") {
            continue;
        }
        total_bytes = total_bytes.saturating_add(*sz);
        if flower.ends_with(".gguf") {
            if flower.contains("mmproj") {
                if seen_mmproj.insert(flower) {
                    mmprojs.push(json!({
                        "name": fname,
                        "path": p.to_string_lossy(),
                        "size_mb": round2(*sz as f64 / (1024.0 * 1024.0))
                    }));
                }
            } else if flower.starts_with("dflash") || flower.contains("draft") {
                drafts.push(json!({
                    "name": fname,
                    "path": p.to_string_lossy(),
                    "size_mb": round2(*sz as f64 / (1024.0 * 1024.0))
                }));
            } else {
                main_ggufs.push((p.clone(), *sz));
            }
        }
    }
    (total_bytes, main_ggufs)
}

/// Bu klasör o an çalışan (ya da seçili) Strata modeli mi.
fn is_running_folder(strata_native_cfg: Option<&Value>, folder_low: &str, active_model: &str, active_strata_cfg_path: &str, active_strata_model_id: &str) -> bool {
    let running_cfg_norm = norm_path(active_strata_cfg_path);
    let running_id_low = active_strata_model_id.trim().to_ascii_lowercase();
    let this_cfg_norm = strata_native_cfg
        .as_ref()
        .and_then(|c| c.get("config_path").and_then(|v| v.as_str()))
        .map(norm_path)
        .unwrap_or_default();
    let this_mn_low = strata_native_cfg
        .as_ref()
        .and_then(|c| c.get("model_name").and_then(|v| v.as_str()))
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    
    if !running_cfg_norm.is_empty() && !this_cfg_norm.is_empty() {
        this_cfg_norm == running_cfg_norm
    } else if !running_id_low.is_empty() {
        (!this_mn_low.is_empty() && this_mn_low == running_id_low)
            || running_id_low == folder_low
            || running_id_low == format!("strata-{folder_low}")
    } else {
        let active_low = active_model.to_ascii_lowercase();
        (!this_mn_low.is_empty()
            && (active_low == this_mn_low || active_low == format!("strata-{this_mn_low}")))
            || active_low == format!("strata-{folder_low}")
            || active_low == folder_low
    }
}

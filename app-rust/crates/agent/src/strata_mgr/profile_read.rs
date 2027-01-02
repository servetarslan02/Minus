//! Strata profillerini okur, listeler ve modele göre seçer.

use super::*;

/// Bir `native-instances/*.json` dosyasından UI'a güvenli (api_key hariç!) yapılandırma özetini çıkarır.
pub fn parse_strata_native_config_summary(path: &Path) -> Option<Value> {
    let raw = fs::read_to_string(path).ok()?;
    let v: Value = serde_json::from_str(strip_utf8_bom(&raw)).ok()?;
    let args = strata_settings::effective_args(&v);
    let mut out = serde_json::Map::new();
    identity_fields(&v, path, &mut out);
    speed_fields(&v, &args, &mut out);
    serving_fields(&v, &args, &mut out);
    files_fields(&v, &args, &mut out);
    out.insert("config_path".into(), json!(path.to_string_lossy()));
    out.insert("advanced".into(), strata_settings::advanced(&v));
    out.insert("kv_formats".into(), json!(strata_settings::kv_formats(&v)));
    out.insert("fastest".into(), strata_settings::fastest(&v));
    out.insert("restart_pending".into(), json!(is_active_strata_config(path) && engine_profile(path, None).is_some_and(|engine| strata_settings::needs_restart(&engine, &v))));
    Some(Value::Object(out))
}


/// Profilin kimliği, düşünme ayarı ve kaynak profili.
fn identity_fields(v: &Value, path: &Path, out: &mut serde_json::Map<String, Value>) {
    let model_name = v
        .get("model_name")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    let shape_title = v
        .get("shape_title")
        .and_then(|x| x.as_str())
        .unwrap_or(&model_name)
        .to_string();
    let port = v.get("port").and_then(|x| x.as_u64()).unwrap_or(18500);
    let thinking = v
        .get("thinking")
        .and_then(|x| x.as_str())
        .unwrap_or("on")
        .to_string();
    let effort = if thinking.eq_ignore_ascii_case("off") {
        "off".to_string()
    } else {
        v.get("effort")
            .or_else(|| v.get("reasoning_effort"))
            .and_then(|x| x.as_str())
            .unwrap_or("high")
            .to_string()
    };
    let ram_keep_gib = v
        .get("env")
        .and_then(|e| e.get("STRATA_RAM_KEEP_GIB"))
        .and_then(|x| x.as_str().map(|s| s.to_string()).or_else(|| x.as_u64().map(|n| n.to_string())))
        .unwrap_or_else(|| "5".to_string());
    let arch = v.get("arch").and_then(|x| x.as_str()).unwrap_or("strata").to_string();
    let resource_profile = match v
        .get("ui_resource_profile")
        .and_then(|x| x.as_str())
        .unwrap_or("work")
        .to_ascii_lowercase()
        .as_str()
    {
        "performance" => "performance".to_string(),
        _ => "work".to_string(),
    };
    let config_id = path.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_string();
    let config_source = if path.to_string_lossy().to_ascii_lowercase().contains("native-instances") {
        "native-instance"
    } else {
        "install"
    };
    out.insert("config_id".into(), json!(config_id));
    out.insert("config_source".into(), json!(config_source));
    out.insert("model_name".into(), json!(model_name));
    out.insert("shape_title".into(), json!(shape_title));
    out.insert("arch".into(), json!(arch));
    out.insert("port".into(), json!(port));
    out.insert("resource_profile".into(), json!(resource_profile));
    out.insert("thinking".into(), json!(thinking));
    out.insert("effort".into(), json!(effort));
    out.insert("ram_keep_gib".into(), json!(ram_keep_gib));
}

/// Bağlam, bellek ve spekülatif hızlandırma ayarları.
fn speed_fields(v: &Value, args: &[Value], out: &mut serde_json::Map<String, Value>) {
    let max_context = get_arg_val(args, "--max-context")
        .or_else(|| get_arg_val(args, "--ctx"))
        .unwrap_or_else(|| "262144".to_string());
    let kv = get_arg_val(args, "--kv").unwrap_or_else(|| "int8".to_string());
    let expert_cache = get_arg_val(args, "--expert-cache").unwrap_or_else(|| "auto".to_string());
    let vram_reserve_mib =
        get_arg_val(args, "--vram-reserve-mib").unwrap_or_else(|| "512".to_string());
    let prefill = get_arg_val(args, "--prefill").unwrap_or_else(|| "4096".to_string());
    let spec = strata_settings::spec(v);
    let spec_min_p = strata_settings::spec_min_p(v);
    let kv_grow = has_arg_flag(args, "--kv-grow");
    let kv_resident = get_arg_val(args, "--kv-resident").unwrap_or_else(|| "0".to_string());
    let prompt_cache_spread = v
        .get("prompt_cache_spread")
        .and_then(|x| x.as_bool())
        .unwrap_or_else(|| has_arg_flag(args, "--prompt-cache-spread"));
    let vram_elastic = v
        .get("vram_elastic")
        .and_then(|x| x.as_bool())
        .unwrap_or_else(|| has_arg_flag(args, "--vram-elastic"));
    let mtp_mode = if v.get("mtp").and_then(|x| x.as_bool()) == Some(false) {
        "off".to_string()
    } else if v.get("mtp").and_then(|x| x.as_bool()) == Some(true)
        || v.get("qwen4_mtp_mode").and_then(|x| x.as_str()) == Some("on")
    {
        "on".to_string()
    } else {
        "auto".to_string()
    };
    let drafting = strata_settings::drafting(v);
    let batch_mtp = v
        .get("batchMtp")
        .and_then(|x| x.as_bool())
        .unwrap_or_else(|| has_arg_flag(args, "--batch-mtp"));
    let q4_loop = v
        .get("qwen4_loop")
        .and_then(|x| x.as_str())
        .map(|s| !s.is_empty())
        .unwrap_or_else(|| has_arg_flag(args, "--loop-passes") || has_arg_flag(args, "--loop"));
    out.insert("max_context".into(), json!(max_context));
    out.insert("kv".into(), json!(kv));
    out.insert("kv_grow".into(), json!(kv_grow));
    out.insert("kv_resident".into(), json!(kv_resident));
    out.insert("prompt_cache_spread".into(), json!(prompt_cache_spread));
    out.insert("vram_elastic".into(), json!(vram_elastic));
    out.insert("mtp_mode".into(), json!(mtp_mode));
    out.insert("drafting".into(), json!(drafting));
    out.insert("batch_mtp".into(), json!(batch_mtp));
    out.insert("q4_loop".into(), json!(q4_loop));
    out.insert("expert_cache".into(), json!(expert_cache));
    out.insert("vram_reserve_mib".into(), json!(vram_reserve_mib));
    out.insert("prefill".into(), json!(prefill));
    out.insert("spec".into(), json!(spec));
    out.insert("spec_min_p".into(), json!(spec_min_p));
}

/// İstek sunma, boşta kalma ve örnekleme ayarları.
fn serving_fields(v: &Value, args: &[Value], out: &mut serde_json::Map<String, Value>) {
    let parallel = v
        .get("parallel")
        .and_then(|x| x.as_u64())
        .map(|n| n.to_string())
        .or_else(|| get_arg_val(args, "--parallel"))
        .unwrap_or_else(|| "1".to_string());
    let reasoning_budget_tokens = v
        .get("reasoning_budget_tokens")
        .and_then(|x| x.as_u64())
        .map(|n| n.to_string())
        .unwrap_or_else(|| "0".to_string());
    let fit_max_tokens = v
        .get("fit_max_tokens")
        .and_then(|x| x.as_bool())
        .unwrap_or(true);
    let effort_position = v
        .get("effort_position")
        .and_then(|x| x.as_str())
        .unwrap_or("start")
        .to_string();
    let anthropic_thinking = v
        .get("anthropic_thinking")
        .and_then(|x| x.as_str())
        .unwrap_or("model")
        .to_string();
    let idle_unload_s = v
        .get("idle_unload_s")
        .and_then(|x| {
            x.as_u64().or_else(|| {
                x.as_f64()
                    .filter(|f| f.is_finite() && *f >= 0.0)
                    .map(|f| f as u64)
            })
        })
        .map(|n| n.to_string())
        .unwrap_or_else(|| "0".to_string());
    let lazy_load = v.get("lazy_load").and_then(|x| x.as_bool()).unwrap_or(false);
    let engine_silence_s = v
        .get("engine_silence_s")
        .and_then(|x| {
            x.as_u64().or_else(|| {
                x.as_f64()
                    .filter(|f| f.is_finite() && *f >= 0.0)
                    .map(|f| f as u64)
            })
        })
        .map(|n| n.to_string())
        .unwrap_or_else(|| "300".to_string());
    let api_monitor = v.get("api_monitor").and_then(|x| x.as_bool()).unwrap_or(false);
    let aliases = v
        .get("aliases")
        .and_then(|x| x.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|i| i.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        })
        .unwrap_or_default();
    let sampling = v.get("sampling").cloned().unwrap_or_else(|| json!({}));
    out.insert("parallel".into(), json!(parallel));
    out.insert("reasoning_budget_tokens".into(), json!(reasoning_budget_tokens));
    out.insert("fit_max_tokens".into(), json!(fit_max_tokens));
    out.insert("effort_position".into(), json!(effort_position));
    out.insert("anthropic_thinking".into(), json!(anthropic_thinking));
    out.insert("idle_unload_s".into(), json!(idle_unload_s));
    out.insert("lazy_load".into(), json!(lazy_load));
    out.insert("engine_silence_s".into(), json!(engine_silence_s));
    out.insert("api_monitor".into(), json!(api_monitor));
    out.insert("aliases".into(), json!(aliases));
    out.insert("sampling".into(), sampling);
    let user_args: Vec<String> = v
        .get("user_args")
        .and_then(|x| x.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|i| i.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();
    out.insert("user_args".into(), json!(user_args));
}

/// Model dosyaları ve görsel desteği.
fn files_fields(v: &Value, args: &[Value], out: &mut serde_json::Map<String, Value>) {
    let vision = v
        .get("ui_vision_enabled")
        .and_then(|x| x.as_bool())
        .unwrap_or_else(|| has_arg_flag(args, "--vision") || get_arg_val(args, "--mmproj").is_some());
    let pack_path = get_arg_val(args, "--pack").unwrap_or_default();
    let native_path = get_arg_val(args, "--native")
        .or_else(|| get_arg_val(args, "--model"))
        .unwrap_or_default();
    let ple_path = get_arg_val(args, "--ple-gguf").unwrap_or_default();
    let expert_profile_path = get_arg_val(args, "--expert-profile").unwrap_or_default();
    let mmproj_path = v
        .pointer("/vision/mmproj")
        .and_then(|x| x.as_str())
        .map(|s| s.to_string())
        .or_else(|| v.get("glimmer_mmproj").and_then(|x| x.as_str()).map(|s| s.to_string()))
        .or_else(|| get_arg_val(args, "--mmproj"))
        .unwrap_or_default();
    let mtp_path = v
        .get("qwen4_mtp")
        .and_then(|x| x.as_str())
        .map(|s| s.to_string())
        .unwrap_or_default();
    let loop_path = v
        .get("qwen4_loop")
        .and_then(|x| x.as_str())
        .map(|s| s.to_string())
        .or_else(|| get_arg_val(args, "--loop"))
        .unwrap_or_default();
    let vision_tokens = strata_settings::image_tokens(v).to_string();
    let vision_min_tokens = v
        .pointer("/vision/min_tokens")
        .or_else(|| v.get("vision_min_tokens"))
        .and_then(|x| x.as_u64())
        .map(|n| n.to_string())
        .unwrap_or_else(|| "0".to_string());
    let has_vision_mmproj = !mmproj_path.is_empty();
    let has_mtp = !mtp_path.is_empty() || v.get("mtp").and_then(|x| x.as_bool()) == Some(true);
    let mut files_map = serde_json::Map::new();
    if !native_path.is_empty() { files_map.insert("model".into(), json!(native_path)); }
    if !ple_path.is_empty() { files_map.insert("ple".into(), json!(ple_path)); }
    if !pack_path.is_empty() { files_map.insert("pack".into(), json!(pack_path)); }
    if !mmproj_path.is_empty() { files_map.insert("mmproj".into(), json!(mmproj_path)); }
    if !mtp_path.is_empty() { files_map.insert("mtp".into(), json!(mtp_path)); }
    if !expert_profile_path.is_empty() { files_map.insert("expert_profile".into(), json!(expert_profile_path)); }
    if !loop_path.is_empty() { files_map.insert("loop".into(), json!(loop_path)); }
    out.insert("vision_tokens".into(), json!(vision_tokens));
    out.insert("vision_min_tokens".into(), json!(vision_min_tokens));
    out.insert("vision".into(), json!(vision));
    out.insert("has_vision_mmproj".into(), json!(has_vision_mmproj));
    out.insert("has_mtp".into(), json!(has_mtp));
    out.insert("pack_path".into(), json!(pack_path));
    out.insert("native_path".into(), json!(native_path));
    out.insert("files".into(), Value::Object(files_map));
}

/// `%USERPROFILE%\.strata\data\native-instances\*.json` ve `%LOCALAPPDATA%\Strata\install\strata-*.json`
/// profillerini listeler (`native-instances` öncelikli, her grupta en yeniden en eskiye).
pub fn list_strata_native_configs() -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    let collect_dir = |dir: &Path, prefix_filter: Option<&str>| -> Vec<Value> {
        let Ok(rd) = fs::read_dir(dir) else {
            return Vec::new();
        };
        let mut files: Vec<(std::time::SystemTime, PathBuf)> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.extension().and_then(|e| e.to_str()) == Some("json")
                    && prefix_filter
                        .map(|pref| {
                            p.file_name()
                                .and_then(|n| n.to_str())
                                .map(|s| s.starts_with(pref))
                                .unwrap_or(false)
                        })
                        .unwrap_or(true)
            })
            .map(|p| {
                let mtime = fs::metadata(&p)
                    .and_then(|m| m.modified())
                    .unwrap_or(std::time::UNIX_EPOCH);
                (mtime, p)
            })
            .collect();
        files.sort_by_key(|a| std::cmp::Reverse(a.0));
        files
            .into_iter()
            .filter_map(|(_, p)| parse_strata_native_config_summary(&p))
            .collect()
    };
    if let Some(home) = user_home_dir() {
        let ni_dir = home.join(".strata").join("data").join("native-instances");
        out.extend(collect_dir(&ni_dir, None));
    }
    if let Some(local) = local_appdata_dir() {
        let inst_dir = local.join("Strata").join("install");
        out.extend(collect_dir(&inst_dir, Some("strata-")));
    }
    // Aynı modelin iki profilinden ekranda çalışanı görünsün.
    if let Some(at) = out.iter().position(|c| c["config_path"].as_str().is_some_and(|p| is_active_strata_config(Path::new(p)))) {
        out[..=at].rotate_right(1);
    }
    out
}

/// `name`, `hint` adının sonuna yalnızca niceleme ya da dosya eki almış hâli mi? "-abliterated" gibi bir ek başka
/// bir modeldir; onun profili bu model için açılmaz.
pub(super) fn is_same_model_name(name: &str, hint: &str) -> bool {
    let Some(rest) = name.strip_prefix(hint) else { return false };
    let is_format = |part: &str| {
        matches!(part, "" | "gguf" | "strata" | "safetensors" | "pack" | "ud" | "of" | "k" | "m" | "s" | "l" | "xl" | "xs" | "xxs" | "bin" | "json")
            || part.trim_start_matches(['i', 'b', 'q', 'f']).trim_start_matches("nt").chars().all(|c| c.is_ascii_digit())
    };
    rest.starts_with(['-', '_', '.', ' ', ':', '@']) && rest.split(['-', '_', '.', ' ', ':', '@']).all(is_format)
}

/// Verilen model adına (ör. `strata-qwen4-35b-a3b` veya `qwen4-35b-a3b`) en uygun Strata config dosyasını bulur.
/// Belirli bir model adı verildiyse yalnızca o modele ait profili döner (başka modelin profiline düşmez) ve `:18500` portlu profili önceliklendirir.
pub fn find_strata_config_for_model(model_hint: &str) -> Option<Value> {
    pick_strata_config(list_strata_native_configs(), model_hint)
}

pub(super) fn pick_strata_config(configs: Vec<Value>, model_hint: &str) -> Option<Value> {
    if configs.is_empty() {
        return None;
    }
    let hint = model_hint
        .trim()
        .strip_prefix("strata-")
        .unwrap_or(model_hint.trim())
        .to_ascii_lowercase();
    if !hint.is_empty() && hint != "strata" {
        let names = |c: &Value| -> Vec<String> {
            let fields = ["model_name", "native_path", "pack_path"].into_iter().filter_map(|key| c[key].as_str());
            fields.flat_map(|text| text.split(['\\', '/'])).map(str::to_ascii_lowercase).collect()
        };
        let matching = |fits: &dyn Fn(&str) -> bool| -> Vec<&Value> { configs.iter().filter(|c| names(c).iter().any(|name| fits(name))).collect() };
        let mut matches = matching(&|name| name == hint);
        if matches.is_empty() {
            matches = matching(&|name| is_same_model_name(name, &hint));
        }
        // Aynı adı taşıyan iki profilden çalışanı geçerlidir.
        if let Some(active) = matches.iter().find(|c| c["config_path"].as_str().is_some_and(|p| is_active_strata_config(Path::new(p)))) {
            return Some((*active).clone());
        }
        if let Some(m18500) = matches.iter().find(|c| c.get("port").and_then(|v| v.as_u64()) == Some(18500)) {
            return Some((*m18500).clone());
        }
        return matches.first().map(|c| (*c).clone());
    }
    configs
        .iter()
        .find(|c| c.get("port").and_then(|v| v.as_u64()) == Some(18500))
        .cloned()
        .or_else(|| configs.into_iter().next())
}

/// Belirli bir yerel model klasörü için yalnızca o klasördeki dosya yolunu kullanan
/// (veya klasör adıyla birebir eşleşen) Strata profilini bulur.
/// Farklı klasördeki benzer isimli varyantların bu klasöre yanlış bağlanmasını engeller.
pub fn find_strata_config_for_folder(folder_dir: &Path, folder_name: &str) -> Option<Value> {
    let configs = list_strata_native_configs();
    if configs.is_empty() {
        return None;
    }
    let norm = |s: &str| -> String {
        s.trim()
            .replace('/', "\\")
            .trim_end_matches('\\')
            .to_ascii_lowercase()
    };
    let dir_norm = norm(&folder_dir.to_string_lossy());
    let dir_prefix = format!("{dir_norm}\\");

    // 1. Öncelik: native_path veya files.model bu klasörün içinde olan profiller
    let path_matches: Vec<&Value> = configs
        .iter()
        .filter(|c| {
            let np = norm(c.get("native_path").and_then(|v| v.as_str()).unwrap_or(""));
            let fm = norm(
                c.pointer("/files/model")
                    .and_then(|v| v.as_str())
                    .unwrap_or(""),
            );
            (!np.is_empty() && (np == dir_norm || np.starts_with(&dir_prefix)))
                || (!fm.is_empty() && (fm == dir_norm || fm.starts_with(&dir_prefix)))
        })
        .collect();
    if !path_matches.is_empty() {
        if let Some(m18500) = path_matches
            .iter()
            .find(|c| c.get("port").and_then(|v| v.as_u64()) == Some(18500))
        {
            return Some((*m18500).clone());
        }
        return path_matches.first().map(|c| (*c).clone());
    }

    // 2. Öncelik: model_name klasör adıyla birebir eşleşen profiller
    let folder_low = folder_name.trim().to_ascii_lowercase();
    let exact_matches: Vec<&Value> = configs
        .iter()
        .filter(|c| {
            let mn = c
                .get("model_name")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            mn == folder_low || mn == format!("strata-{folder_low}")
        })
        .collect();
    if let Some(m18500) = exact_matches
        .iter()
        .find(|c| c.get("port").and_then(|v| v.as_u64()) == Some(18500))
    {
        return Some((*m18500).clone());
    }
    exact_matches.first().map(|c| (*c).clone())
}

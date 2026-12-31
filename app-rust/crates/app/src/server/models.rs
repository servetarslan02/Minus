use super::*;

const MODEL_SCAN_MAX_DEPTH: usize = 6;
const MODEL_SCAN_MAX_FILES: usize = 4096;

fn is_symlink_or_junction(path: &Path) -> bool {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return true;
    };
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        if (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
            return true;
        }
    }
    false
}

fn collect_files_recursive_bounded(
    dir: &Path,
    out: &mut Vec<(PathBuf, u64)>,
    depth: usize,
    max_depth: usize,
    max_files: usize,
) {
    if depth > max_depth || out.len() >= max_files || is_symlink_or_junction(dir) {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if out.len() >= max_files {
            break;
        }
        let path = entry.path();
        if is_symlink_or_junction(&path) {
            continue;
        }
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.is_dir() {
            collect_files_recursive_bounded(&path, out, depth + 1, max_depth, max_files);
        } else if meta.is_file() {
            out.push((path, meta.len()));
        }
    }
}

fn read_strata_model_opts_from_yaml(yaml_path: &Path, folder_low: &str) -> Value {
    let mut cfg = serde_json::Map::new();
    cfg.insert("provider".into(), json!("strata"));
    cfg.insert("ctx-size".into(), json!("262144"));
    let Ok(raw) = fs::read_to_string(yaml_path) else {
        return Value::Object(cfg);
    };
    let mut exact_cfg = serde_json::Map::new();
    let mut fuzzy_cfg = serde_json::Map::new();
    let mut in_models = false;
    let mut in_exact = false;
    let mut in_fuzzy = false;
    for line in raw.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        if indent == 0 {
            in_models = t == "models:";
            in_exact = false;
            in_fuzzy = false;
            continue;
        }
        if in_models && indent == 2 && t.ends_with(':') {
            let sec = t.trim_end_matches(':').trim().to_ascii_lowercase();
            in_exact = sec == format!("strata-{folder_low}") || sec == folder_low;
            in_fuzzy = !in_exact && !folder_low.is_empty() && sec.contains(folder_low);
            continue;
        }
        if (in_exact || in_fuzzy)
            && let Some((k, v)) = t.split_once(':') {
                let val = v.split('#').next().unwrap_or(v).trim().trim_matches('"').trim_matches('\'');
                let target = if in_exact { &mut exact_cfg } else { &mut fuzzy_cfg };
                match k.trim() {
                    "context_size" => { target.insert("ctx-size".into(), json!(val)); }
                    "temperature" => { target.insert("temp".into(), json!(val)); }
                    "top_p" => { target.insert("top-p".into(), json!(val)); }
                    "top_k" => { target.insert("top-k".into(), json!(val)); }
                    "reasoning_effort" => { target.insert("reasoning-effort".into(), json!(val)); }
                    "max_tokens" => { target.insert("max_tokens".into(), json!(val)); }
                    "compaction_threshold" => { target.insert("compaction_threshold".into(), json!(val)); }
                    _ => {}
                }
            }
    }
    let chosen = if !exact_cfg.is_empty() { exact_cfg } else { fuzzy_cfg };
    for (k, v) in chosen {
        cfg.insert(k, v);
    }
    Value::Object(cfg)
}
pub(super) async fn api_models(State(state): State<Arc<AppState>>) -> Json<Value> {
    // Harici Strata çalışıyorsa ve aktif config bilinmiyorsa canlı /v1/models kimliğini al
    let live_strata_model_id: String = if port_open(state.paths.strata_port) {
        let mut req = state
            .http
            .get(format!("{}/v1/models", state.paths.strata_base()))
            .timeout(Duration::from_millis(800));
        if let Some(key) = get_strata_api_key() {
            req = req.bearer_auth(key);
        }
        match req.send().await.ok().and_then(|r| r.error_for_status().ok()) {
            Some(r) => {
                let v = r.json::<Value>().await.unwrap_or(Value::Null);
                v.get("data")
                    .and_then(|d| d.as_array())
                    .and_then(|a| a.first())
                    .and_then(|m| m.get("id"))
                    .and_then(|s| s.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_string()
            }
            None => String::new(),
        }
    } else {
        String::new()
    };

    let state_scan = state.clone();
    let live_strata_id_clone = live_strata_model_id.clone();
    let (
        hf_dir,
        strata_running,
        strata_starting,
        active_strata_cfg_path,
        active_strata_model_id,
        active_strata_model_name,
        llama_running,
        active_model,
        agent_name,
        ctx_size,
        ini_raw,
        ini_sections,
        models,
        mmprojs,
        drafts,
        other_repos,
    ) = tokio::task::spawn_blocking(move || {
    let state = state_scan;
    let ini_raw = fs::read_to_string(&state.paths.modeller_ini).unwrap_or_default();
    let ini_sections = parse_ini_sections(&ini_raw);
    let (active_model, agent_name, ctx_size) = read_active_model_from_yaml(&state.paths.qwen_yaml);
    let llama_running = port_open(state.paths.llama_port);
    let strata_running = port_open(state.paths.strata_port);
    let strata_starting = is_strata_managed_by_minus(&state) && !strata_running;
    let active_strata_info = get_active_strata_info(&state);
    let active_strata_cfg_path = active_strata_info
        .as_ref()
        .and_then(|v| v.get("config_path").and_then(|x| x.as_str()))
        .unwrap_or("")
        .to_string();
    let mut active_strata_model_id = active_strata_info
        .as_ref()
        .and_then(|v| v.get("model_id").and_then(|x| x.as_str()))
        .unwrap_or("")
        .to_string();
    if active_strata_model_id.is_empty() && !live_strata_id_clone.is_empty() {
        active_strata_model_id = live_strata_id_clone.clone();
    }
    let active_strata_model_name = active_strata_info
        .as_ref()
        .and_then(|v| v.get("shape_title").and_then(|x| x.as_str()))
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .unwrap_or_else(|| active_strata_model_id.clone());
    let hf_dir = find_hf_hub_dir();

    let norm_path = |s: &str| -> String {
        s.trim().replace('/', "\\").to_ascii_lowercase()
    };

    let mut models: Vec<Value> = Vec::new();
    let mut mmprojs: Vec<Value> = Vec::new();
    let mut drafts: Vec<Value> = Vec::new();
    let mut other_repos: Vec<Value> = Vec::new();
    let mut matched_ini_sections: std::collections::HashSet<String> = std::collections::HashSet::new();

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

            let mut total_bytes: u64 = 0;
            let mut main_ggufs: Vec<(PathBuf, u64)> = Vec::new();
            let mut seen_mmproj = std::collections::HashSet::new();

            for (p, sz) in &files {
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
            let strata_yaml_cfg = read_strata_model_opts_from_yaml(&state.paths.qwen_yaml, &folder_low);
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
            let running_cfg_norm = norm_path(&active_strata_cfg_path);
            let running_id_low = active_strata_model_id.trim().to_ascii_lowercase();
            let this_cfg_norm = strata_native_cfg
                .as_ref()
                .and_then(|c| c.get("config_path").and_then(|v| v.as_str()))
                .map(&norm_path)
                .unwrap_or_default();
            let this_mn_low = strata_native_cfg
                .as_ref()
                .and_then(|c| c.get("model_name").and_then(|v| v.as_str()))
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();
            let active_match = if !running_cfg_norm.is_empty() && !this_cfg_norm.is_empty() {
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
            };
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
                    is_18500 && !prev_18500
                }
            };
            if replace {
                dedup_extra.insert(mn_low, cfg);
            }
        }
        let running_cfg_norm = norm_path(&active_strata_cfg_path);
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
                "ini_config": read_strata_model_opts_from_yaml(&state.paths.qwen_yaml, &mn_low),
                "yaml_config": read_strata_model_opts_from_yaml(&state.paths.qwen_yaml, &mn_low),
                "strata_config": cfg
            }));
        }
    }

    // 2. llama.cpp uyumlu modeller: <hf_dir>/models--*
    if hf_dir.is_dir() {
        let mut repos: Vec<PathBuf> = fs::read_dir(&hf_dir)
            .ok()
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                !is_symlink_or_junction(p)
                    && p.is_dir()
                    && p.file_name()
                        .and_then(|n| n.to_str())
                        .map(|s| s.starts_with("models--"))
                        .unwrap_or(false)
            })
            .collect();
        repos.sort();

        for repo_dir in repos {
            let raw_name = repo_dir
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_string();
            let repo_id = raw_name
                .strip_prefix("models--")
                .unwrap_or(&raw_name)
                .replace("--", "/");
            let scan_dir = {
                let snap = repo_dir.join("snapshots");
                if !is_symlink_or_junction(&snap) && snap.is_dir() {
                    snap
                } else {
                    repo_dir.clone()
                }
            };
            let mut files = Vec::new();
            collect_files_recursive_bounded(&scan_dir, &mut files, 0, MODEL_SCAN_MAX_DEPTH, MODEL_SCAN_MAX_FILES);

            // Aynı dosya adını tekilleştir (symlink/snapshot tekrarı).
            let mut seen_fnames: std::collections::HashSet<String> = std::collections::HashSet::new();
            let mut total_repo_bytes: u64 = 0;
            let mut gguf_files: Vec<(PathBuf, String, u64)> = Vec::new();
            let mut has_shared_engram = false;
            for (p, sz) in files {
                let fname = p.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
                let flower = fname.to_ascii_lowercase();
                let plower = p.to_string_lossy().to_ascii_lowercase();
                if !seen_fnames.insert(flower.clone()) {
                    continue;
                }
                total_repo_bytes = total_repo_bytes.saturating_add(sz);
                // Ortak engram dosyalari (ör. engram/*.gguf_file veya *engram*.gguf) ayri/eksik model sayilmaz.
                if flower.contains("engram") || plower.contains("\\engram\\") || plower.contains("/engram/") {
                    has_shared_engram = true;
                    other_repos.push(json!({
                        "kind": "engram (ortak)",
                        "repo": fname,
                        "path": p.to_string_lossy(),
                        "size_gb": round2(sz as f64 / (1024.0 * 1024.0 * 1024.0))
                    }));
                    continue;
                }
                if flower.ends_with(".gguf") {
                    if flower.contains("mmproj") {
                        mmprojs.push(json!({
                            "name": fname,
                            "path": p.to_string_lossy(),
                            "size_mb": round2(sz as f64 / (1024.0 * 1024.0))
                        }));
                    } else if flower.starts_with("dflash") || flower.contains("draft") || plower.contains("\\mtp\\") || plower.contains("/mtp/") {
                        drafts.push(json!({
                            "name": fname,
                            "path": p.to_string_lossy(),
                            "size_mb": round2(sz as f64 / (1024.0 * 1024.0))
                        }));
                    } else {
                        gguf_files.push((p, fname, sz));
                    }
                }
            }

            let is_embed_repo = repo_id.to_ascii_lowercase().contains("bge-")
                || repo_id.to_ascii_lowercase().contains("embed");
            if gguf_files.is_empty() || is_embed_repo {
                other_repos.push(json!({
                    "kind": if is_embed_repo { "embedding" } else { "repo" },
                    "repo": repo_id,
                    "path": repo_dir.to_string_lossy(),
                    "size_gb": round2(total_repo_bytes as f64 / (1024.0 * 1024.0 * 1024.0))
                }));
                continue;
            }

            // Parçalı GGUF'leri grupla (ör. Qwen4-35B-A3B-UD-IQ1_S-00001-of-00002.gguf)
            type GgufShardGroups = BTreeMap<String, (usize, Vec<(usize, PathBuf, String, u64)>)>;
            let mut groups: GgufShardGroups = BTreeMap::new();
            for (p, fname, sz) in gguf_files {
                if let Some((prefix, idx, total)) = parse_gguf_shard_name(&fname) {
                    let entry = groups.entry(prefix).or_insert_with(|| (total, Vec::new()));
                    entry.0 = entry.0.max(total);
                    entry.1.push((idx, p, fname, sz));
                } else {
                    let prefix = fname.strip_suffix(".gguf").unwrap_or(&fname).to_string();
                    let entry = groups.entry(prefix).or_insert_with(|| (1, Vec::new()));
                    entry.1.push((1, p, fname, sz));
                }
            }

            for (prefix, (total_shards, mut shard_list)) in groups {
                shard_list.sort_by_key(|(idx, _, _, _)| *idx);
                let present = shard_list.len();
                let uses_shared_engram = present == 1 && total_shards == 2 && has_shared_engram;
                let is_complete = present >= total_shards || uses_shared_engram;
                let group_bytes: u64 = shard_list.iter().map(|(_, _, _, sz)| *sz).sum();
                let first_path = shard_list[0].1.to_string_lossy().to_string();
                let first_norm = norm_path(&first_path);
                let first_fname = Path::new(&first_path)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                let quant = detect_quant_from_name(&prefix);

                let mut in_ini: Option<String> = None;
                let mut ini_cfg: Value = json!({});
                for (sec, kv) in &ini_sections {
                    if sec == "*" || sec.eq_ignore_ascii_case("strata") {
                        continue;
                    }
                    let mp = kv.get("model").map(|s| s.as_str()).unwrap_or("");
                    let mp_fname = Path::new(mp)
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("")
                        .to_ascii_lowercase();
                    if !mp.is_empty()
                        && (norm_path(mp) == first_norm
                            || (!first_fname.is_empty() && mp_fname == first_fname))
                    {
                        in_ini = Some(sec.clone());
                        ini_cfg = json!(kv);
                        matched_ini_sections.insert(sec.clone());
                        break;
                    }
                }

                let shards_label = if uses_shared_engram {
                    "1/1 + ortak engram".to_string()
                } else {
                    format!("{present}/{total_shards}")
                };

                models.push(json!({
                    "id": in_ini.clone().unwrap_or_else(|| prefix.clone()),
                    "name": prefix,
                    "quant": quant,
                    "repo": format!("llama.cpp · {repo_id}"),
                    "provider": "llama.cpp",
                    "in_ini": in_ini,
                    "path": first_path,
                    "missing_on_disk": false,
                    "is_complete": is_complete,
                    "size_gb": round2(group_bytes as f64 / (1024.0 * 1024.0 * 1024.0)),
                    "shards": shards_label,
                    "kind": "llm",
                    "ini_config": ini_cfg
                }));
            }
        }
    }

    // 3. modeller.ini'de olup yukarıda eşleşmeyen yerel girdiler ([*] ve [strata] hariç)
    for (sec, kv) in &ini_sections {
        if sec == "*"
            || sec.eq_ignore_ascii_case("strata")
            || sec.eq_ignore_ascii_case("global")
            || matched_ini_sections.contains(sec)
        {
            continue;
        }
        let model_path = kv.get("model").cloned().unwrap_or_default();
        if model_path.is_empty()
            || model_path.starts_with("http://")
            || model_path.starts_with("https://")
        {
            continue;
        }
        let p = Path::new(&model_path);
        let exists = p.exists();
        let sz_gb = if exists {
            fs::metadata(p)
                .map(|m| round2(m.len() as f64 / (1024.0 * 1024.0 * 1024.0)))
                .unwrap_or(0.0)
        } else {
            0.0
        };
        models.push(json!({
            "id": sec,
            "name": sec,
            "quant": detect_quant_from_name(&model_path),
            "repo": "modeller.ini",
            "provider": "llama.cpp",
            "in_ini": sec,
            "path": model_path,
            "missing_on_disk": !exists,
            "is_complete": exists,
            "size_gb": sz_gb,
            "shards": if exists { "1/1" } else { "0/1" },
            "kind": "llm",
            "ini_config": kv
        }));
    }
    (
        hf_dir,
        strata_running,
        strata_starting,
        active_strata_cfg_path,
        active_strata_model_id,
        active_strata_model_name,
        llama_running,
        active_model,
        agent_name,
        ctx_size,
        ini_raw,
        ini_sections,
        models,
        mmprojs,
        drafts,
        other_repos,
    )
    })
    .await
    .unwrap_or_else(|_| (
        PathBuf::new(),
        false,
        false,
        String::new(),
        String::new(),
        String::new(),
        false,
        String::new(),
        String::new(),
        0,
        String::new(),
        Default::default(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
    ));

    let llama_models: Value = if llama_running {
        match state
            .http
            .get(format!("{}/models", state.paths.llama_base()))
            .timeout(Duration::from_millis(1200))
            .send()
            .await
            .ok()
            .and_then(|r| r.error_for_status().ok())
        {
            Some(r) => {
                let v = r.json::<Value>().await.unwrap_or(Value::Null);
                v.get("data").cloned().unwrap_or_else(|| if v.is_array() { v } else { json!([]) })
            }
            None => json!([]),
        }
    } else {
        json!([])
    };

    Json(json!({
        "ok": true,
        "hf_dir": hf_dir.to_string_lossy(),
        "strata_running": strata_running,
        "strata_starting": strata_starting,
        "strata_managed": is_strata_managed_by_minus(&state),
        "strata_installed": find_strata_runtime().is_some(),
        "strata_port": state.paths.strata_port,
        "active_strata_config_path": active_strata_cfg_path,
        "active_strata_model_id": active_strata_model_id,
        "active_strata_model_name": active_strata_model_name,
        "llama_running": llama_running,
        "llama_models": llama_models,
        "active": { "model": active_model, "agent": agent_name, "ctx_size": ctx_size },
        "ini_raw": ini_raw,
        "ini_sections": ini_sections,
        "models": models,
        "mmprojs": mmprojs,
        "drafts": drafts,
        "other_repos": other_repos
    }))
}

#[cfg(test)]
mod model_scan_tests {
    use super::collect_files_recursive_bounded;

    #[test]
    fn collect_files_recursive_bounded_respects_depth_and_file_cap() {
        let dir = std::env::temp_dir().join(format!("minus_model_scan_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let deep = dir.join("a").join("b").join("c");
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::write(dir.join("root.gguf"), b"1").unwrap();
        std::fs::write(dir.join("a").join("d1.gguf"), b"2").unwrap();
        std::fs::write(deep.join("d3.gguf"), b"3").unwrap();

        let mut out = Vec::new();
        collect_files_recursive_bounded(&dir, &mut out, 0, 1, 100);
        let names: Vec<String> = out
            .iter()
            .filter_map(|(p, _)| p.file_name().and_then(|n| n.to_str()).map(String::from))
            .collect();
        assert!(names.contains(&"root.gguf".to_string()));
        assert!(names.contains(&"d1.gguf".to_string()));
        assert!(!names.contains(&"d3.gguf".to_string()), "depth > max_depth should be skipped");

        let mut capped = Vec::new();
        collect_files_recursive_bounded(&dir, &mut capped, 0, 5, 1);
        assert_eq!(capped.len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}


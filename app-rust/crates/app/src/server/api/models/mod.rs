use super::*;

mod strata_folders;
use strata_folders::*;
mod external_profiles;
use external_profiles::*;
mod llama_repos;
use llama_repos::*;
mod ini_entries;
use ini_entries::*;

const MODEL_SCAN_MAX_DEPTH: usize = 6;

const MODEL_SCAN_MAX_FILES: usize = 4096;

/// Modelin görsel dosyası: önce aynı klasördeki, yoksa aynı depodaki.
fn mmproj_for(model: &Path, repo: &[PathBuf]) -> Option<String> {
    let found = repo.iter().find(|p| p.parent() == model.parent()).or_else(|| repo.first());
    found.map(|p| p.to_string_lossy().into_owned())
}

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
        if (meta.file_attributes() & minus_core::limits::FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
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
        // Hugging Face önbelleğinde model dosyaları bağlantıdır: dosya bağlantısı izlenir, klasör bağlantısı izlenmez.
        let Ok(meta) = fs::metadata(&path) else {
            continue;
        };
        if meta.is_dir() && is_symlink_or_junction(&path) {
            continue;
        }
        if meta.is_dir() {
            collect_files_recursive_bounded(&path, out, depth + 1, max_depth, max_files);
        } else if meta.is_file() {
            out.push((path, meta.len()));
        }
    }
}

/// Strata klasörünün `qwen4.yaml` kaydı, arayüzün beklediği `modeller.ini` adlarıyla.
fn strata_model_opts(config: &ModelConfig, folder: &str) -> Value {
    let folder = folder.to_ascii_lowercase();
    let find = |matches: &dyn Fn(&str) -> bool| {
        config.models.iter().find(|(name, _)| matches(&name.to_ascii_lowercase())).map(|(_, entry)| entry)
    };
    let entry = find(&|name| name.strip_prefix("strata-").unwrap_or(name) == folder)
        .or_else(|| find(&|name| !folder.is_empty() && name.contains(&folder)));
    let mut opts = json!({ "provider": "strata", "ctx-size": "262144" });
    for (field, key) in [
        ("context_size", "ctx-size"),
        ("temperature", "temp"),
        ("top_p", "top-p"),
        ("top_k", "top-k"),
        ("reasoning_effort", "reasoning-effort"),
        ("max_tokens", "max_tokens"),
        ("compaction_threshold", "compaction_threshold"),
    ] {
        match entry.and_then(|e| minus_core::find_field(e, field)) {
            Some(Value::String(text)) => opts[key] = json!(text),
            Some(value) => opts[key] = json!(value.to_string()),
            None => {}
        }
    }
    opts
}

pub(super) async fn api_models(State(state): State<Arc<AppState>>) -> Json<Value> {
    let model_config = ModelConfig::load(&state.paths.qwen_yaml);
    let live_strata_model_id = live_strata_id(&state).await;

    let state_scan = state.clone();
    let live_id = live_strata_model_id.clone();
    let ModelScan {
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
    } = tokio::task::spawn_blocking(move || scan_models(&state_scan, &model_config, &live_id)).await.unwrap_or_default();

    let llama_models = if llama_running { llama_model_list(&state).await } else { json!([]) };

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

/// Diskteki modeller ve o anki etkin motor bilgisi.
#[derive(Default)]
struct ModelScan {
    hf_dir: PathBuf,
    strata_running: bool,
    strata_starting: bool,
    active_strata_cfg_path: String,
    active_strata_model_id: String,
    active_strata_model_name: String,
    llama_running: bool,
    active_model: String,
    agent_name: String,
    ctx_size: u64,
    ini_raw: String,
    ini_sections: minus_core::IniSections,
    models: Vec<Value>,
    mmprojs: Vec<Value>,
    drafts: Vec<Value>,
    other_repos: Vec<Value>,
}

/// Harici Strata çalışıyor ve etkin ayarı bilinmiyorsa canlı `/v1/models` kimliği.
async fn live_strata_id(state: &AppState) -> String {
    if !port_open(state.paths.strata_port) {
        return String::new();
    }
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
}

/// Disk taraması; engelleyici iş parçacığında çalışır.
fn scan_models(state: &Arc<AppState>, model_config: &ModelConfig, live_id: &str) -> ModelScan {
    let ini_raw = fs::read_to_string(&state.paths.modeller_ini).unwrap_or_default();
    let ini_sections = parse_ini_sections(&ini_raw);
    let (active_model, agent_name, ctx_size) = read_active_model_from_yaml(&state.paths.qwen_yaml);
    let llama_running = port_open(state.paths.llama_port);
    let strata_running = port_open(state.paths.strata_port);
    let strata_starting = is_strata_managed_by_minus(state) && !strata_running;
    let active_strata_info = get_active_strata_info(state);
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
    if active_strata_model_id.is_empty() && !live_id.is_empty() {
        active_strata_model_id = live_id.to_string();
    }
    let active_strata_model_name = active_strata_info
        .as_ref()
        .and_then(|v| v.get("shape_title").and_then(|x| x.as_str()))
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .unwrap_or_else(|| active_strata_model_id.clone());
    let hf_dir = find_hf_hub_dir();

    let mut models: Vec<Value> = Vec::new();
    let mut mmprojs: Vec<Value> = Vec::new();
    let mut drafts: Vec<Value> = Vec::new();
    let mut other_repos: Vec<Value> = Vec::new();
    let mut matched_ini_sections: std::collections::HashSet<String> = std::collections::HashSet::new();

    add_strata_folders(model_config, strata_starting, state, &hf_dir, &active_model, &active_strata_cfg_path, &active_strata_model_id, strata_running, llama_running, &mut models, &mut mmprojs, &mut drafts);
    add_external_profiles(model_config, strata_starting, state, &active_model, &active_strata_cfg_path, &active_strata_model_id, strata_running, llama_running, &mut models);
    add_llama_repos(&hf_dir, &ini_sections, &mut models, &mut mmprojs, &mut drafts, &mut other_repos, &mut matched_ini_sections);
    add_ini_entries(&ini_sections, &mut models, &mut matched_ini_sections);
    ModelScan {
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
    }
}

async fn llama_model_list(state: &AppState) -> Value {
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
}

fn norm_path(s: &str) -> String {
    s.trim().trim_start_matches(r"\\?\").replace('/', "\\").to_ascii_lowercase()
}

#[cfg(test)]
mod model_scan_tests;

#[cfg(test)]
mod tests;

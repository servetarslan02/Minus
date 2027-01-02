//! Eski sürümleri siler ve profili yeni görüntü motoruna bağlar.

use super::*;

/// Bir sürüm dizininde yalnızca aktif/en yeni sürüm ile 1 önceki (rollback) sürümü tutup daha eskilerini siler.
pub(super) fn prune_version_dir(dir: &Path, keep_names: &[String], max_keep: usize) -> Vec<String> {
    let Ok(rd) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut dirs: Vec<(String, PathBuf)> = rd
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            if !p.is_dir() {
                return None;
            }
            let name = p.file_name()?.to_str()?.to_string();
            if !name.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false) {
                return None;
            }
            Some((name, p))
        })
        .collect();
    if dirs.len() <= max_keep {
        return Vec::new();
    }
    dirs.sort_by(|(a, _), (b, _)| parse_semver_key(b).cmp(&parse_semver_key(a)).then_with(|| b.cmp(a)));

    let mut keep: std::collections::HashSet<String> = std::collections::HashSet::new();
    for k in keep_names {
        let t = k.trim();
        if !t.is_empty() && dirs.iter().any(|(n, _)| n == t) {
            keep.insert(t.to_string());
        }
    }
    for (name, _) in &dirs {
        if keep.len() >= max_keep {
            break;
        }
        keep.insert(name.clone());
    }

    let mut removed = Vec::new();
    for (name, path) in dirs {
        if !keep.contains(&name) && fs::remove_dir_all(&path).is_ok() {
            removed.push(path.to_string_lossy().into_owned());
        }
    }
    removed
}

/// Strata `control`, ana `engine` ve `shapes/*/engine` klasörlerinde yalnızca aktif + 1 önceki sürümü bırakır.
pub(super) fn prune_old_strata_components(components_dir: &Path) -> Vec<String> {
    let mut removed = Vec::new();
    let state_json = read_json(&components_dir.join(".updates").join("state.json"));

    // 1) control
    let mut ctrl_keep = Vec::new();
    if let Ok(raw) = fs::read_to_string(components_dir.join("control").join("active.json"))
        && let Ok(v) = serde_json::from_str::<Value>(&raw)
            && let Some(f) = v.get("folder").or_else(|| v.get("version")).and_then(|x| x.as_str()) {
                ctrl_keep.push(f.to_string());
            }
    if let Some(prev) = state_json.pointer("/control/previous/folder").and_then(|v| v.as_str()) {
        ctrl_keep.push(prev.to_string());
    }
    removed.extend(prune_version_dir(&components_dir.join("control"), &ctrl_keep, 2));

    // 2) ana engine
    let mut eng_keep = Vec::new();
    if let Some(pin) = state_json.pointer("/engine/pinned").and_then(|v| v.as_str()) {
        eng_keep.push(pin.to_string());
    }
    if let Some(act) = state_json.pointer("/engine/active").and_then(|v| v.as_str()) {
        eng_keep.push(act.to_string());
    }
    if let Some(prev) = state_json.pointer("/engine/previous").and_then(|v| v.as_str()) {
        eng_keep.push(prev.to_string());
    }
    removed.extend(prune_version_dir(&components_dir.join("engine"), &eng_keep, 2));

    // 3) shapes/*/engine
    let shapes_dir = components_dir.join("shapes");
    if let Ok(rd) = fs::read_dir(&shapes_dir) {
        for entry in rd.flatten() {
            let sp = entry.path();
            if !sp.is_dir() {
                continue;
            }
            let mut sh_keep = Vec::new();
            if let Ok(raw) = fs::read_to_string(sp.join(".updates").join("state.json"))
                && let Ok(v) = serde_json::from_str::<Value>(strip_utf8_bom(&raw)) {
                    for ptr in [
                        "/engine/pinned",
                        "/engine/active",
                        "/engine/unproven/folder",
                        "/engine/proven_folder",
                        "/engine/previous",
                    ] {
                        if let Some(folder) = v.pointer(ptr).and_then(|x| x.as_str()) {
                            let s = folder.trim().to_string();
                            if !s.is_empty() && !sh_keep.contains(&s) {
                                sh_keep.push(s);
                            }
                        }
                    }
                }
            removed.extend(prune_version_dir(&sp.join("engine"), &sh_keep, 2));
        }
    }
    removed
}

pub(super) fn find_active_vision_exe_in_engine_dir(engine_dir: &Path, active_hint: Option<&str>) -> Option<PathBuf> {
    if let Some(hint) = active_hint.map(str::trim).filter(|s| !s.is_empty()) {
        let cand = engine_dir.join(hint).join("strata-vision.exe");
        if cand.is_file() {
            return Some(cand);
        }
    }
    let Ok(rd) = fs::read_dir(engine_dir) else {
        return None;
    };
    let mut dirs: Vec<(String, PathBuf)> = rd
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            if !p.is_dir() {
                return None;
            }
            let name = p.file_name()?.to_str()?.to_string();
            if !name.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false) {
                return None;
            }
            let vis = p.join("strata-vision.exe");
            if vis.is_file() {
                Some((name, vis))
            } else {
                None
            }
        })
        .collect();
    dirs.sort_by(|(a, _), (b, _)| parse_semver_key(b).cmp(&parse_semver_key(a)).then_with(|| b.cmp(a)));
    dirs.into_iter().next().map(|(_, p)| p)
}

/// Güncelleme/budama sonrası Strata profillerindeki eski veya silinmiş `vision.exe` yollarını
/// ilgili şeklin/ana motorun aktif `strata-vision.exe` yoluna senkronize eder.
pub(super) fn sync_strata_profile_vision_exe_in_dirs(
    components_dir: &Path,
    profile_roots: &[(PathBuf, Option<&str>)],
) -> Vec<String> {
    let mut updated_profiles = Vec::new();
    let state_json = read_json(&components_dir.join(".updates").join("state.json"));
    let main_active = state_json.pointer("/engine/pinned").or_else(|| state_json.pointer("/engine/active")).and_then(|v| v.as_str());
    let main_vision = find_active_vision_exe_in_engine_dir(&components_dir.join("engine"), main_active);

    let mut shape_visions: std::collections::HashMap<String, PathBuf> = std::collections::HashMap::new();
    if let Ok(rd) = fs::read_dir(components_dir.join("shapes")) {
        for entry in rd.flatten() {
            let sp = entry.path();
            if !sp.is_dir() {
                continue;
            }
            let Some(shape_name) = sp.file_name().and_then(|n| n.to_str()).map(|s| s.to_ascii_lowercase()) else {
                continue;
            };
            let st_val: Value = fs::read_to_string(sp.join(".updates").join("state.json"))
                .ok()
                .and_then(|s| serde_json::from_str(strip_utf8_bom(&s)).ok())
                .unwrap_or(Value::Null);
            let sh_active = st_val
                .pointer("/engine/pinned")
                .or_else(|| st_val.pointer("/engine/active"))
                .or_else(|| st_val.pointer("/engine/unproven/folder"))
                .or_else(|| st_val.pointer("/engine/proven_folder"))
                .and_then(|v| v.as_str());
            if let Some(vis) = find_active_vision_exe_in_engine_dir(&sp.join("engine"), sh_active) {
                shape_visions.insert(shape_name, vis);
            }
        }
    }

    for (root, prefix_opt) in profile_roots {
        let Ok(rd) = fs::read_dir(root) else {
            continue;
        };
        for entry in rd.flatten() {
            let path = entry.path();
            if !path.is_file() || path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            if let Some(pref) = prefix_opt {
                let fname = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
                if !fname.starts_with(pref) {
                    continue;
                }
            }
            let _writing = crate::strata_mgr::profile_write_lock();
            let Ok(raw) = fs::read_to_string(&path) else {
                continue;
            };
            let Ok(mut cfg) = serde_json::from_str::<Value>(strip_utf8_bom(&raw)) else {
                continue;
            };
            let Some(cur_exe) = cfg.pointer("/vision/exe").and_then(|v| v.as_str()).map(|s| s.trim().to_string()) else {
                continue;
            };
            if cur_exe.is_empty() {
                continue;
            }
            let cur_norm = cur_exe.replace('/', "\\").to_ascii_lowercase();
            let target_vis: Option<&PathBuf> = if let Some(idx) = cur_norm.find("\\shapes\\") {
                let rest = &cur_norm[idx + "\\shapes\\".len()..];
                let shape = rest.split('\\').next().unwrap_or("");
                shape_visions.get(shape).or(main_vision.as_ref())
            } else if cur_norm.contains("\\components\\engine\\") {
                main_vision.as_ref()
            } else {
                None
            };
            let Some(new_vis) = target_vis else {
                continue;
            };
            let new_exe_str = new_vis.to_string_lossy().into_owned();
            if cur_exe.eq_ignore_ascii_case(&new_exe_str) {
                continue;
            }
            if let Some(vis_obj) = cfg.get_mut("vision").and_then(|v| v.as_object_mut()) {
                vis_obj.insert("exe".to_string(), json!(new_exe_str));
            } else {
                continue;
            }
            if let Ok(formatted) = serde_json::to_string_pretty(&cfg) {
                let tmp = path.with_file_name(format!(".{}.vis.tmp", path.file_name().and_then(|n| n.to_str()).unwrap_or("strata")));
                if fs::write(&tmp, &formatted).is_ok() {
                    if fs::rename(&tmp, &path).is_err() {
                        let _ = fs::write(&path, &formatted);
                        let _ = fs::remove_file(&tmp);
                    }
                    updated_profiles.push(path.to_string_lossy().into_owned());
                }
            }
        }
    }
    updated_profiles
}

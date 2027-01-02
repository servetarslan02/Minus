//! Model dosya yolları.

use super::*;

/// Model dosya yollarının düzenlenmesi.
pub(super) fn apply_file_roles(obj: &mut serde_json::Map<String, Value>, patch: &Value, is_glimmer_cfg: bool) -> Result<(), String> {
    // İsteğe bağlı dosya yolu düzenleme (`file_roles`: shard1/model, shard2/ple, mmproj, mtp, loop, pack)
    if let Some(roles) = patch.get("file_roles").and_then(|v| v.as_object()) {
        let get_role = |k1: &str, k2: Option<&str>| -> Result<Option<String>, String> {
            let raw = roles.get(k1).or_else(|| k2.and_then(|k| roles.get(k)));
            match raw.and_then(|v| v.as_str()) {
                Some(s) => Ok(Some(sanitize_profile_path_input(s)?)),
                None => Ok(None),
            }
        };

        let shard1 = get_role("shard1", Some("model"))?;
        let shard2 = get_role("shard2", Some("ple"))?;
        let mmproj = get_role("mmproj", Some("vision"))?;
        let mtp = get_role("mtp", None)?;
        let loop_path = get_role("loop", None)?;
        let pack = get_role("pack", None)?;

        for arr_key in ["args", "args_written"] {
            if let Some(arr) = obj.get_mut(arr_key).and_then(|v| v.as_array_mut()) {
                if let Some(ref s1) = shard1
                    && !s1.is_empty() {
                        if get_arg_val(arr, "--model").is_some()
                            || (is_glimmer_cfg && get_arg_val(arr, "--native").is_none())
                        {
                            set_arg_val(arr, "--model", s1);
                        } else {
                            set_arg_val(arr, "--native", s1);
                        }
                    }
                if let Some(ref s2) = shard2 {
                    if s2.is_empty() {
                        remove_arg_val(arr, "--ple-gguf");
                    } else {
                        set_arg_val(arr, "--ple-gguf", s2);
                    }
                }
                if let Some(ref mp) = mmproj {
                    if mp.is_empty() {
                        remove_arg_val(arr, "--mmproj");
                    } else if is_glimmer_cfg || get_arg_val(arr, "--mmproj").is_some() {
                        set_arg_val(arr, "--mmproj", mp);
                    }
                }
                if let Some(ref lp) = loop_path {
                    if lp.is_empty() {
                        remove_arg_val(arr, "--loop");
                    } else if get_arg_val(arr, "--loop").is_some() {
                        set_arg_val(arr, "--loop", lp);
                    }
                }
                if let Some(ref pk) = pack {
                    if pk.is_empty() {
                        remove_arg_val(arr, "--pack");
                    } else {
                        set_arg_val(arr, "--pack", pk);
                    }
                }
            }
        }

        if let Some(ref mp) = mmproj {
            if mp.is_empty() {
                obj.remove("glimmer_mmproj");
                if let Some(vis_obj) = obj.get_mut("vision").and_then(|v| v.as_object_mut()) {
                    vis_obj.remove("mmproj");
                }
            } else if is_glimmer_cfg || obj.contains_key("glimmer_mmproj") {
                obj.insert("glimmer_mmproj".to_string(), json!(mp));
                if let Some(vis_obj) = obj.get_mut("vision").and_then(|v| v.as_object_mut()) {
                    vis_obj.insert("mmproj".to_string(), json!(mp));
                }
            } else {
                let vis_obj = obj.entry("vision".to_string()).or_insert_with(|| json!({}));
                if let Some(vo) = vis_obj.as_object_mut() {
                    vo.insert("mmproj".to_string(), json!(mp));
                }
            }
        }
        if let Some(ref m) = mtp {
            if m.is_empty() {
                obj.remove("qwen4_mtp");
            } else {
                obj.insert("qwen4_mtp".to_string(), json!(m));
            }
        }
        if let Some(ref lp) = loop_path {
            if lp.is_empty() {
                obj.remove("qwen4_loop");
            } else {
                obj.insert("qwen4_loop".to_string(), json!(lp));
            }
        }
    }
    Ok(())
}

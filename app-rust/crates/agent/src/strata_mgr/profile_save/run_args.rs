//! Motor argümanları.

use super::*;

/// Motorun komut satırı argümanları.
#[allow(clippy::too_many_arguments)]
pub(super) fn apply_run_args(obj: &mut serde_json::Map<String, Value>, is_glimmer_cfg: bool, ctx_size: Option<String>, kv: Option<String>, expert_cache: Option<String>, vram_reserve: Option<String>, prefill: Option<String>, spec_min_p: Option<String>, kv_resident: Option<String>, vision: Option<bool>, kv_grow: Option<bool>, prompt_cache_spread: Option<bool>, vram_elastic: Option<bool>, batch_mtp: Option<bool>) {
    for arr_key in ["args", "args_written"] {
        if let Some(arr) = obj.get_mut(arr_key).and_then(|v| v.as_array_mut()) {
            if let Some(ref c) = ctx_size
                && c.parse::<u64>().is_ok() {
                    if is_glimmer_cfg || get_arg_val(arr, "--ctx").is_some() {
                        set_arg_val(arr, "--ctx", c);
                    } else {
                        set_arg_val(arr, "--max-context", c);
                    }
                }
            if let Some(ref k) = kv {
                set_arg_val(arr, "--kv", k);
            }
            let kr_positive: Option<u64> = kv_resident.as_ref().and_then(|kr| {
                let low = kr.to_ascii_lowercase();
                if low == "0" || low == "off" || low == "none" {
                    None
                } else {
                    kr.parse::<u64>().ok().filter(|&n| n > 0).map(|n| n.max(20480))
                }
            });
            if let Some(kg) = kv_grow {
                if kr_positive.is_some() {
                    // Strata motoru --kv-resident aktifken --kv-grow'u kapatır; çakışan bayrak bırakma
                    set_arg_bool_flag(arr, "--kv-grow", false);
                } else {
                    set_arg_bool_flag(arr, "--kv-grow", kg);
                    if kg {
                        remove_arg_with_val(arr, "--kv-resident");
                    }
                }
            }
            if let Some(pcs) = prompt_cache_spread {
                set_arg_bool_flag(arr, "--prompt-cache-spread", pcs);
            }
            if let Some(ve) = vram_elastic {
                set_arg_bool_flag(arr, "--vram-elastic", ve);
            }
            if let Some(bm) = batch_mtp {
                set_arg_bool_flag(arr, "--batch-mtp", bm);
            }
            if let Some(ref kr) = kv_resident {
                let kr_low = kr.to_ascii_lowercase();
                if kr_low == "0" || kr_low == "off" || kr_low == "none" {
                    remove_arg_with_val(arr, "--kv-resident");
                } else if let Some(clamped_kr) = kr_positive {
                    set_arg_val(arr, "--kv-resident", &clamped_kr.to_string());
                    set_arg_bool_flag(arr, "--kv-grow", false);
                }
            }
            if let Some(ref ec) = expert_cache {
                set_arg_val(arr, "--expert-cache", ec);
            }
            if let Some(ref vr) = vram_reserve
                && vr.parse::<u64>().is_ok() {
                    set_arg_val(arr, "--vram-reserve-mib", vr);
                }
            if let Some(ref pf) = prefill {
                let pf_low = pf.to_ascii_lowercase();
                if pf_low == "auto" || pf_low.starts_with("auto:") || pf.parse::<u64>().is_ok() {
                    set_arg_val(arr, "--prefill", pf);
                }
            }
            if let Some(ref smp) = spec_min_p
                && smp.parse::<f64>().is_ok() {
                    set_arg_val(arr, "--spec-min-p", smp);
                }
            if let Some(vis) = vision {
                set_arg_bool_flag(arr, "--vision", vis);
            }
        }
    }
}

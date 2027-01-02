//! Model türüne göre izin verilen ayar değerleri.

use super::*;

/// Bir ayarın tek bayrağı; `user_args` içinde de varsa motor onu değil elle yazılanı kullanır.
pub(super) const MANAGED: [(&str, &[&str]); 11] = [
    ("--max-context", &["ctx-size", "max_context"]),
    ("--ctx", &["ctx-size", "max_context"]),
    ("--kv", &["strata_kv", "kv"]),
    ("--kv-resident", &["strata_kv_resident", "kv_resident", "strata_kv_grow", "kv_grow"]),
    ("--kv-grow", &["strata_kv_grow", "kv_grow", "strata_kv_resident", "kv_resident"]),
    ("--expert-cache", &["strata_expert_cache", "expert_cache"]),
    ("--prefill", &["strata_prefill", "prefill"]),
    ("--prompt-cache-spread", &["strata_prompt_cache_spread", "prompt_cache_spread"]),
    ("--vram-elastic", &["strata_vram_elastic", "vram_elastic"]),
    ("--vision", &["strata_vision", "vision"]),
    ("--spec-min-p", &["strata_spec_min_p", "spec_min_p"]),
];

/// Motorun tahmin penceresi (`--spec`): 2'den azını ve 8'den çoğunu görünce açılmadan çıkar.
pub(super) const SPEC_RANGE: std::ops::RangeInclusive<u64> = 2..=8;

/// Ekran kartı payını kişinin Minus'ta seçtiğini gösterir; eski sürümler her kayıtta 512'yi kendiliğinden sabitliyordu.
pub(super) const RESERVE_CHOSEN: &str = "minus_vram_reserve_chosen";

pub(crate) fn is_glimmer(cfg: &Value) -> bool {
    ["arch", "family"].iter().any(|key| cfg[*key].as_str().is_some_and(|v| v.to_ascii_lowercase().contains("glimmer")))
}

/// Motorun kabul ettiği sohbet belleği biçimleri (`--kv`). Glimmer motoru ayrıdır, tanımadığı biçimde açılmaz.
pub(crate) fn kv_formats(cfg: &Value) -> &'static [&'static str] {
    if is_glimmer(cfg) {
        &["auto", "fp16", "q8_0", "q5_0", "q4_1", "q4_0", "nvfp4"]
    } else if is_qwen4(cfg) {
        &["int8", "fp8", "k8v4", "q4_0", "fp16"]
    } else {
        &["int8", "fp8", "k8v4", "q4_0", "fp16", "bf16"]
    }
}

pub(crate) fn is_qwen4(cfg: &Value) -> bool {
    let exe = cfg["exe"].as_str().unwrap_or("").replace('\\', "/").to_ascii_lowercase();
    cfg["arch"] == "qwen4exp_q4_lite"
        || exe == "component:strata-q4-lite"
        || exe.starts_with("component:strata-q4-lite/")
        || exe.rsplit('/').next().is_some_and(|name| name.starts_with("strata-q4-lite"))
}

/// Bayrak ve ardından gelen değerleri.
pub(super) fn groups(args: Option<&Value>) -> Vec<Vec<Value>> {
    let mut out: Vec<Vec<Value>> = Vec::new();
    for arg in args.and_then(Value::as_array).into_iter().flatten() {
        match out.last_mut() {
            Some(last) if !arg.as_str().is_some_and(|a| a.starts_with("--")) => last.push(arg.clone()),
            _ => out.push(vec![arg.clone()]),
        }
    }
    out
}

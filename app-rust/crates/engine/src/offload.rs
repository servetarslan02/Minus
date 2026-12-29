//! Tek GPU VRAM/RAM bütçesi (`offload_cost_model`) & MTP yapılandırması.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MtpConfig {
    pub supported: bool,
    pub enabled: bool,
    pub draft_depth: u8,
    pub vram_overhead_mib: u64,
}

impl MtpConfig {
    pub fn detect_for_model(model_name: &str, free_vram_mib: u64) -> Self {
        let low = model_name.to_ascii_lowercase();
        let supported = low.contains("qwen4")
            || low.contains("qwen3.6")
            || low.contains("gemma-4")
            || low.contains("gemma4");
        let draft_depth = if low.contains("qwen4") { 2 } else { 1 };
        let vram_overhead_mib = if supported { 2048 } else { 0 };
        let enabled = supported && free_vram_mib >= vram_overhead_mib + 1024;
        Self { supported, enabled, draft_depth, vram_overhead_mib }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HardwareBudget {
    pub vram_total_mib: u64,
    pub vram_free_mib: u64,
    pub ram_free_mib: u64,
    pub cpu_cores: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OffloadPlan {
    pub model_family: String,
    pub n_gpu_layers: String,
    pub ctx_size: u64,
    pub cache_type_k: String,
    pub cache_type_v: String,
    pub flash_attn: bool,
    pub batch_size: u32,
    pub ubatch_size: u32,
    pub threads: usize,
    pub temperature: f32,
    pub top_p: f32,
    pub top_k: u32,
    pub driver_headroom_mib: u64,
    pub mtp: MtpConfig,
    pub notes: Vec<String>,
}

pub fn plan_offload(model_name: &str, model_size_mib: u64, hw: &HardwareBudget) -> OffloadPlan {
    const MIN_DRIVER_HEADROOM_MIB: u64 = 512;
    let low = model_name.to_ascii_lowercase();
    let family = if low.contains("qwen4") {
        "qwen4"
    } else if low.contains("gemma4") || low.contains("gemma-4") {
        "gemma4"
    } else if low.contains("deepseek") {
        "deepseek"
    } else if low.contains("qwen3") {
        "qwen3"
    } else {
        "generic"
    }
    .to_string();

    let mut notes = Vec::new();
    let cpu_only = hw.vram_total_mib == 0;
    let usable_vram = if cpu_only {
        0
    } else {
        hw.vram_free_mib.saturating_sub(MIN_DRIVER_HEADROOM_MIB)
    };
    let mtp = MtpConfig::detect_for_model(model_name, usable_vram.saturating_sub(model_size_mib));
    let vram_after_mtp = if mtp.enabled {
        usable_vram.saturating_sub(mtp.vram_overhead_mib)
    } else {
        usable_vram
    };

    let total_mem_mib = usable_vram.saturating_add(hw.ram_free_mib);
    if total_mem_mib < model_size_mib {
        notes.push(format!(
            "Bellek uyarısı: toplam kullanılabilir VRAM+RAM ({total_mem_mib} MiB) model boyutundan ({model_size_mib} MiB) düşük; daha küçük quant (Q4_K_M/IQ4_XS) önerilir."
        ));
    }

    let (cache_k, cache_v, ctx_size, n_gpu_layers, flash_attn) = if cpu_only {
        notes.push("CPU-only mod: GPU VRAM yok, tüm katmanlar RAM/CPU üzerinde çalıştırılacak.".into());
        ("q4_0".into(), "q4_0".into(), 16_384, "0".into(), false)
    } else if vram_after_mtp >= model_size_mib + 6144 {
        ("q8_0".into(), "q8_0".into(), 131_072, "999".into(), true)
    } else if vram_after_mtp >= model_size_mib + 2048 {
        ("q4_0".into(), "q4_0".into(), 65_536, "999".into(), true)
    } else {
        notes.push("VRAM sıkı: KV cache q4_0 + hibrit CPU/MoE offload önerilir.".into());
        let ngl = if vram_after_mtp >= model_size_mib + 1024 {
            "999".into()
        } else {
            "auto".into()
        };
        ("q4_0".into(), "q4_0".into(), 32_768, ngl, true)
    };

    let (temperature, top_p, top_k) = match family.as_str() {
        "qwen4" => (0.8, 0.95, 64),
        "gemma4" => (0.7, 0.95, 64),
        "deepseek" => (0.6, 0.95, 40),
        _ => (0.7, 0.9, 40),
    };
    let threads = ((hw.cpu_cores * 3) / 4).clamp(2, 16);

    OffloadPlan {
        model_family: family,
        n_gpu_layers,
        ctx_size,
        cache_type_k: cache_k,
        cache_type_v: cache_v,
        flash_attn,
        batch_size: 512,
        ubatch_size: 512,
        threads,
        temperature,
        top_p,
        top_k,
        driver_headroom_mib: if cpu_only { 0 } else { MIN_DRIVER_HEADROOM_MIB },
        mtp,
        notes,
    }
}

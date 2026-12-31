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

pub fn estimate_kv_cache_mib(model_size_mib: u64, ctx_size: u64, cache_type: &str) -> u64 {
    let ctx_k = ctx_size.div_ceil(1024).max(1);
    let size_gib = model_size_mib.div_ceil(1024).clamp(4, 64);
    let mib_per_k_q8 = size_gib.saturating_mul(3);
    let raw_kv = match cache_type {
        "q4_0" | "q4_1" => mib_per_k_q8.saturating_mul(ctx_k) / 2,
        "f16" => mib_per_k_q8.saturating_mul(ctx_k).saturating_mul(2),
        _ => mib_per_k_q8.saturating_mul(ctx_k),
    };
    raw_kv.saturating_add(512)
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
    let clamped_vram_free = hw.vram_free_mib.min(hw.vram_total_mib);
    let usable_vram = if cpu_only {
        0
    } else {
        clamped_vram_free.saturating_sub(MIN_DRIVER_HEADROOM_MIB)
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

    let req_131k_q8 = model_size_mib.saturating_add(estimate_kv_cache_mib(model_size_mib, 131_072, "q8_0"));
    let req_65k_q4 = model_size_mib.saturating_add(estimate_kv_cache_mib(model_size_mib, 65_536, "q4_0"));
    let req_32k_q4 = model_size_mib.saturating_add(estimate_kv_cache_mib(model_size_mib, 32_768, "q4_0"));

    let (cache_k, cache_v, mut ctx_size, n_gpu_layers, flash_attn) = if cpu_only {
        notes.push("CPU-only mod: GPU VRAM yok, tüm katmanlar RAM/CPU üzerinde çalıştırılacak.".into());
        ("q4_0".into(), "q4_0".into(), 16_384, "0".into(), false)
    } else if vram_after_mtp >= req_131k_q8 {
        ("q8_0".into(), "q8_0".into(), 131_072, "999".into(), true)
    } else if vram_after_mtp >= req_65k_q4 {
        ("q4_0".into(), "q4_0".into(), 65_536, "999".into(), true)
    } else {
        notes.push("VRAM sıkı: KV cache q4_0 + hibrit CPU/MoE offload önerilir.".into());
        let ngl = if vram_after_mtp >= req_32k_q4 {
            "999".into()
        } else {
            "auto".into()
        };
        ("q4_0".into(), "q4_0".into(), 32_768, ngl, true)
    };

    if total_mem_mib < model_size_mib {
        ctx_size = if total_mem_mib.saturating_mul(2) < model_size_mib {
            4_096
        } else {
            8_192
        };
    }

    let (temperature, top_p, top_k) = match family.as_str() {
        "qwen4" => (0.6, 0.95, 20),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plan_offload_clamps_vram_free_to_total_and_scales_kv_margin() {
        let hw = HardwareBudget {
            vram_total_mib: 8_192,
            vram_free_mib: 99_999,
            ram_free_mib: 32_768,
            cpu_cores: 8,
        };
        let plan = plan_offload("Generic-14B", 10_000, &hw);
        assert_eq!(plan.n_gpu_layers, "auto");
        assert!(
            estimate_kv_cache_mib(20_000, 131_072, "q8_0")
                > estimate_kv_cache_mib(4_000, 131_072, "q8_0")
        );

        let oom_hw = HardwareBudget {
            vram_total_mib: 0,
            vram_free_mib: 0,
            ram_free_mib: 8_192,
            cpu_cores: 8,
        };
        let oom_plan = plan_offload("Qwen4-35B-A3B", 20_000, &oom_hw);
        assert_eq!(oom_plan.ctx_size, 4_096);
        assert_eq!(oom_plan.top_k, 20);
        assert!((oom_plan.temperature - 0.6).abs() < 0.01);
    }
}

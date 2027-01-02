//! Gelen ayar değişikliğini denetler ve en hızlı değerleri verir.

use super::*;

/// Motorun başlarken reddedeceği değer profile hiç yazılmaz. Dönen metin ekranda görünür.
/// `shown` profilin özetidir: form her kayıtta bütün değerleri yollar, zaten kayıtlı olan değer sorgulanmaz.
pub fn validate_strata_patch(patch: &Value, shown: Option<&Value>) -> Result<(), String> {
    let patch = &shown.map_or_else(|| patch.clone(), |shown| changed_only(patch, shown));
    let text = |keys: [&str; 2]| {
        let value = keys.iter().find_map(|k| patch.get(*k))?;
        let value = value.as_str().map_or_else(|| value.to_string(), |s| s.trim().to_string());
        (!value.is_empty() && value != "null").then(|| value.to_ascii_lowercase())
    };
    let whole = |v: &str, max: u64| v.parse::<u64>().is_ok_and(|n| n <= max);
    // Özeti olmayan model llama.cpp'nindir; formunda Strata alanları varsayılan değerleriyle durur.
    if let Some(shown) = shown {
        let formats: Vec<&str> = shown["kv_formats"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        if let Some(kv) = text(["strata_kv", "kv"]).filter(|v| !formats.contains(&v.as_str())) {
            return Err(format!("Bu model {kv} sohbet belleği biçimiyle açılmaz. Seçenekler: {}.", formats.join(", ")));
        }
    }
    if shown.is_some() && text(["ctx-size", "max_context"]).is_some_and(|v| !v.parse::<u64>().is_ok_and(|n| (1024..=1_048_576).contains(&n))) {
        return Err("Bağlam uzunluğu 1024 ile 1048576 arasında bir tam sayı olmalı.".into());
    }
    if text(["strata_expert_cache", "expert_cache"]).is_some_and(|v| v != "auto" && !whole(&v, 1_048_576)) {
        return Err("Ekran kartındaki uzman katmanlar: auto ya da bir sayı yazın.".into());
    }
    if text(["strata_prefill", "prefill"]).is_some_and(|v| v != "auto" && !v.strip_prefix("auto:").unwrap_or(&v).parse::<u64>().is_ok_and(|n| (1..=1_048_576).contains(&n))) {
        return Err("Okuma parçası: auto, auto:16384 ya da bir sayı yazın.".into());
    }
    if text(["strata_spec_min_p", "spec_min_p"]).is_some_and(|v| !v.parse::<f64>().is_ok_and(|n| (0.0..=1.0).contains(&n))) {
        return Err("Tahmini kabul eşiği 0 ile 1 arasında olmalı.".into());
    }
    if let Some(line) = patch.get("strata_extra_args").and_then(Value::as_str) {
        parse_free_flags(line)?;
    }
    if text(["strata_loop_recovery"; 2]).is_some_and(|v| !matches!(v.as_str(), "off" | "stop" | "recover")) {
        return Err("Düşünme döngüsü: off, stop ya da recover olmalı.".into());
    }
    let counts: [([&str; 2], u64, &str); 12] = [
        (["strata_repeat_stop_tokens"; 2], 1_048_576, "Aynı parçayı yineleyince durdur"),
        (["strata_chat_cache_mib"; 2], 1_048_576, "RAM'de bekleyen sohbetler"),
        (["strata_chat_cache_slots"; 2], 64, "RAM'de bekleyen sohbet sayısı"),
        (["strata_vram_reserve", "vram_reserve_mib"], 131_072, "Ekran kartında boş bırak"),
        (["strata_ram_keep_gib", "ram_keep_gib"], 1024, "RAM'de boş bırak"),
        (["strata_reasoning_budget_tokens", "reasoning_budget_tokens"], 1_048_576, "Düşünme sınırı"),
        (["strata_vision_tokens", "vision_tokens"], 16_384, "Görsel ayrıntısı"),
        (["strata_vision_min_tokens", "vision_min_tokens"], 16_384, "En az görsel ayrıntısı"),
        (["strata_idle_unload_s", "idle_unload_s"], 86_400, "Boştayken belleği boşalt"),
        (["strata_engine_silence_s", "engine_silence_s"], 86_400, "Sessiz kalırsa durdur"),
        (["strata_spec", "spec"], *SPEC_RANGE.end(), "Adım başına tahmin"),
        (["strata_parallel", "parallel"], 64, "Aynı anda yanıtlanan istek"),
    ];
    for (keys, max, label) in counts {
        // `parallel` llama.cpp alanıyla aynı adı taşır ve orada "auto" olabilir.
        if let Some(value) = text(keys).filter(|v| v != "auto" && !whole(v, max)) {
            return Err(format!("{label}: 0 ile {max} arasında bir tam sayı olmalı ({value} yazıldı)."));
        }
    }
    Ok(())
}

/// En hızlı okuyan ve yazan ayarlar; anahtarlar ekranın alan adlarıdır. 12 GB'lık kartta yayımlanmış en iyi sonuçtan
/// (DFlash2, k8v4, büyüyen bellek) ve Strata'nın kendi varsayılanlarından (6 tahmin, 4096 parça) gelir.
/// 256 MiB'lık pay bu bilgisayarda ölçüldü: sıfırken yazma yavaşlıyor ve beklemeye alınan sohbet karta geri yüklenemiyor.
/// Yalnızca ölçülen aile (Qwen4) için vardır.
pub(crate) fn fastest(cfg: &Value) -> Value {
    if !is_qwen4(cfg) {
        return Value::Null;
    }
    json!({
        "strata_resource_profile": "performance",
        "strata_kv": "k8v4",
        "strata_kv_resident": "0",
        "strata_kv_grow": true,
        "strata_vram_elastic": true,
        "strata_expert_cache": "auto",
        "strata_vram_reserve": "256",
        "strata_ram_keep_gib": "1",
        "strata_prefill": "4096",
        "strata_drafting": "dflash2",
        "strata_mtp_mode": "auto",
        "strata_spec": "6",
    })
}

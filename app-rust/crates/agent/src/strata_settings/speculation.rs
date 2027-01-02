//! Tahminle hızlandırma ve resim token ayarı.

use super::*;

/// Motorun açılmadan çıkacağı `--spec` değerlerini kabul ettiği aralığa getirir.
pub(super) fn heal_spec(obj: &mut Map<String, Value>) {
    let fit = |text: &str| text.parse::<u64>().ok().filter(|n| !SPEC_RANGE.contains(n)).map(|n| n.clamp(*SPEC_RANGE.start(), *SPEC_RANGE.end()));
    for key in ["args", "args_written", "user_args"] {
        for word in 1..obj.get(key).and_then(Value::as_array).map_or(0, Vec::len) {
            if obj[key][word - 1] == "--spec" && let Some(n) = obj[key][word].as_str().and_then(fit) {
                obj[key][word] = json!(n.to_string());
            }
        }
    }
    match obj.get("qwen4_mtp_spec").and_then(Value::as_u64) {
        Some(0) => { obj.remove("qwen4_mtp_spec"); }
        Some(n) if !SPEC_RANGE.contains(&n) => { obj.insert("qwen4_mtp_spec".into(), json!(n.clamp(*SPEC_RANGE.start(), *SPEC_RANGE.end()))); }
        _ => {}
    }
}

/// Resim başına parça sayısını resim okuyucunun baktığı yere yazar; `image_token_budget` varsa Strata önce ona bakar.
pub(crate) fn set_image_tokens(obj: &mut Map<String, Value>, field: &str, tokens: u64) {
    if let Some(vision) = obj.get_mut("vision").and_then(Value::as_object_mut) {
        vision.insert(field.into(), json!(tokens));
        if field == "max_tokens" && vision.contains_key("image_token_budget") {
            vision.insert("image_token_budget".into(), json!(tokens));
        }
    }
}

/// Resim okuyucunun gerçekte kullanacağı sayı.
pub(crate) fn image_tokens(cfg: &Value) -> u64 {
    let section = &cfg["vision"];
    section["image_token_budget"].as_u64()
        // Motor kurulumun eski varsayılanı 300'ü 1024 sayar.
        .or_else(|| section["max_tokens"].as_u64().filter(|n| *n != 300))
        .or_else(|| cfg["vision_tokens"].as_u64())
        .unwrap_or(1024)
}

/// Eşiğin motorda geçerli değeri: elle sabitlenen, ölçülen, profil anahtarı, bayrak.
pub(crate) fn spec_min_p(cfg: &Value) -> String {
    let text = |v: &Value| v.as_str().map(str::to_string).or_else(|| v.as_f64().map(|n| n.to_string()));
    pinned_value(cfg, "--spec-min-p")
        .or_else(|| match cfg.pointer("/calibrated/settings")? {
            list @ Value::Array(_) => groups(Some(list)).iter().find(|g| flag(g) == "--spec-min-p").and_then(|g| text(g.get(1)?)),
            table => text(table.get("--spec-min-p")?),
        })
        .or_else(|| text(cfg.get("qwen4_mtp_min_p")?))
        .or_else(|| groups(cfg.get("args")).iter().find(|g| flag(g) == "--spec-min-p").and_then(|g| text(g.get(1)?)))
        .unwrap_or_else(|| "0.5".into())
}

/// Qwen4 profilinde `"drafting": "off"` kurulumun yazdığı varsayılandır ve Otomatik demektir; kapalı olan `"mtp": false`.
pub(crate) fn drafting(cfg: &Value) -> String {
    let named = cfg["drafting"].as_str().unwrap_or("auto").to_ascii_lowercase();
    match named.as_str() {
        "mtp" | "dflash2" => named,
        _ if is_qwen4(cfg) => if cfg["mtp"] == false { "off" } else { "auto" }.into(),
        _ => named,
    }
}

pub(super) fn guessing_is_off(cfg: &Value) -> bool {
    cfg["mtp"] == false && (is_qwen4(cfg) || cfg["drafting"] == "off")
}

/// Profilde yazan adım sayısı, tahmin kapalıyken de.
pub(super) fn stored_spec(cfg: &Value) -> String {
    pinned_value(cfg, "--spec")
        .or_else(|| cfg["qwen4_mtp_spec"].as_u64().filter(|n| *n > 0).map(|n| n.to_string()))
        .or_else(|| groups(cfg.get("args")).iter().find(|g| flag(g) == "--spec").and_then(|g| g.get(1)?.as_str().map(str::to_string)))
        .filter(|n| n != "0")
        .unwrap_or_else(|| "3".into())
}

/// Adım başına tahmin. Motorun 0'ı yoktur; kapalı olan tahminin kendisidir ve ekranda 0 görünür.
pub(crate) fn spec(cfg: &Value) -> String {
    if guessing_is_off(cfg) { "0".into() } else { stored_spec(cfg) }
}

/// Tahmini yöneten üç ekran ayarı (yöntem, hızlı yazım, adım sayısı) aynı anahtarlara yazar. `patch` yalnızca değişenleri taşır.
pub(crate) fn apply_guessing(obj: &mut Map<String, Value>, before: &Value, patch: &Value) {
    let text = |keys: [&str; 2]| keys.iter().find_map(|k| patch.get(*k)).map(|v| v.as_str().map_or_else(|| v.to_string(), str::to_string)).filter(|v| !v.is_empty() && v != "null");
    let (drafting, mode, steps) = (text(["strata_drafting", "drafting"]), text(["strata_mtp_mode", "mtp_mode"]), text(["strata_spec", "spec"]));
    let qwen4 = is_qwen4(before);
    if let Some(steps) = steps.as_deref().and_then(|v| v.parse::<u64>().ok()).filter(|n| *n > 0) {
        // Motorun en küçük penceresi 2'dir; 1 yazan eski ekran da modeli açabilmeli.
        let steps = steps.clamp(*SPEC_RANGE.start(), *SPEC_RANGE.end()).to_string();
        // Elle sabitlenen sayı, Strata'nın karta göre seçtiğinin yerine geçer; yalnızca sayı değişince sabitlenir.
        if steps != stored_spec(before) {
            for key in ["args", "args_written"] {
                if obj.get(key).is_some_and(Value::is_array) {
                    let mut list = groups(obj.get(key));
                    list.retain(|g| flag(g) != "--spec");
                    list.push(vec![json!("--spec"), json!(steps)]);
                    obj.insert(key.into(), Value::Array(list.concat()));
                }
            }
            set_pinned(obj, "--spec", Some(vec![json!(steps)]));
            obj.insert("qwen4_mtp_spec".into(), json!(steps.parse::<u64>().unwrap_or(3)));
        }
    }
    match mode.as_deref() {
        Some("off") => {
            obj.insert("mtp".into(), json!(false));
            obj.remove("qwen4_mtp_mode");
        }
        Some("on") => {
            obj.insert("mtp".into(), json!(true));
            obj.insert("qwen4_mtp_mode".into(), json!("on"));
        }
        Some(_) => {
            obj.remove("mtp");
            obj.remove("qwen4_mtp_mode");
        }
        None => {}
    }
    match drafting.as_deref() {
        Some("auto") => { obj.remove("drafting"); }
        Some(name @ ("mtp" | "dflash2" | "off")) => { obj.insert("drafting".into(), json!(name)); }
        _ => {}
    }
    if steps.as_deref() == Some("0") || (qwen4 && drafting.as_deref() == Some("off")) {
        obj.insert("mtp".into(), json!(false));
        obj.remove("qwen4_mtp_mode");
        if !qwen4 {
            obj.insert("drafting".into(), json!("off"));
        }
    } else if mode.is_none() && guessing_is_off(before) && (steps.is_some() || drafting.is_some()) {
        obj.remove("mtp");
        if !qwen4 && drafting.is_none() {
            obj.remove("drafting");
        }
    }
}

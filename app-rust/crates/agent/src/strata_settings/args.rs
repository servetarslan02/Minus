//! Profil argümanlarını sabitler ve serbest bayrakları yönetir.

use super::*;

pub(super) fn flag(group: &[Value]) -> &str {
    group.first().and_then(Value::as_str).filter(|f| f.starts_with("--")).unwrap_or("")
}

/// Motorun göreceği bayraklar: `args`, üstünde kişinin `user_args` ile sabitledikleri.
pub(crate) fn effective_args(cfg: &Value) -> Vec<Value> {
    let args = groups(cfg.get("args"));
    let written = groups(cfg.get("args_written"));
    let has = |list: &[Vec<Value>], f: &str| list.iter().any(|g| flag(g) == f);
    // `args` içinden elle silinmiş bayrak artık istenmiyordur.
    let pinned: Vec<Vec<Value>> = groups(cfg.get("user_args"))
        .into_iter()
        .filter(|g| has(&args, flag(g)) || !has(&written, flag(g)))
        .collect();
    args.into_iter().filter(|g| !has(&pinned, flag(g))).chain(pinned.iter().cloned()).flatten().collect()
}

pub(crate) fn pinned_value(cfg: &Value, name: &str) -> Option<String> {
    groups(cfg.get("user_args")).iter().find(|g| flag(g) == name)?.get(1)?.as_str().map(str::to_string)
}

pub(super) fn set_pinned(obj: &mut Map<String, Value>, name: &str, values: Option<Vec<Value>>) {
    let mut list: Vec<Vec<Value>> = groups(obj.get("user_args")).into_iter().filter(|g| flag(g) != name).collect();
    if let Some(values) = values {
        list.push(std::iter::once(json!(name)).chain(values).collect());
    }
    if list.is_empty() {
        obj.remove("user_args");
    } else {
        obj.insert("user_args".into(), Value::Array(list.concat()));
    }
}

/// Ekran her kayıtta bütün değerleri yollar. Ekranda zaten görünen değer ayıklanır: yoksa kurulumun ve Strata'nın
/// kendi seçtiği sayılar, kişi seçmiş gibi sabitlenir. Kalan seçenek sözcükleri küçük harfe çevrilir.
pub(crate) fn changed_only(patch: &Value, shown: &Value) -> Value {
    let Some(mut form) = patch.as_object().cloned() else { return patch.clone() };
    // Aynı ayarın iki adı birden geldiyse Strata'ya özel olan geçerlidir (`parallel` llama.cpp alanıdır).
    for key in patch.as_object().into_iter().flat_map(Map::keys) {
        if let Some(plain) = key.strip_prefix("strata_") {
            form.remove(if plain == "vram_reserve" { "vram_reserve_mib" } else { plain });
        }
    }
    for (key, twin) in [("ctx-size", "max_context"), ("reasoning-effort", "effort")] {
        if form.contains_key(key) {
            form.remove(twin);
        }
    }
    let text = |v: &Value| v.as_str().map_or_else(|| v.to_string(), |s| s.trim().to_string());
    form.retain(|key, value| {
        let free_text = matches!(key.as_str(), "strata_aliases" | "aliases" | "strata_extra_args");
        let name = match key.as_str() {
            "ctx-size" => "max_context",
            "reasoning-effort" => "effort",
            "strata_vram_reserve" => "vram_reserve_mib",
            "batchMtp" => "batch_mtp",
            other => other.strip_prefix("strata_").unwrap_or(other),
        };
        let old = shown.get(name).filter(|v| !v.is_object()).or_else(|| shown["advanced"].get(name));
        if !free_text && value.is_string() {
            *value = json!(text(value).to_ascii_lowercase());
        }
        let Some(old) = old else { return true };
        let (new, old) = (text(value), text(old));
        let same_number = || matches!((new.parse::<f64>(), old.parse::<f64>()), (Ok(a), Ok(b)) if a == b);
        new != old && !same_number()
    });
    Value::Object(form)
}

/// Minus'tan değişen ayar, profilde elle sabitlenmiş ya da Strata'nın ölçtüğü eski değere yenilmesin.
pub(crate) fn release_old_pins(obj: &mut Map<String, Value>, before: &Value, patch: &Value) {
    let min_p = ["strata_spec_min_p", "spec_min_p"].iter().find_map(|key| patch.get(*key)?.as_str().map(str::trim));
    if let Some(min_p) = min_p.filter(|p| !p.is_empty()) {
        set_pinned(obj, "--spec-min-p", Some(vec![json!(min_p)]));
    }
    if patch.get("strata_vram_reserve").or_else(|| patch.get("vram_reserve_mib")).is_some() {
        obj.insert(RESERVE_CHOSEN.into(), json!(true));
    }
    // Strata, sabitlenmemiş 4096'yı 12 GB ve üstü kartta Otomatik'e çevirir.
    if is_qwen4(before) && ["strata_prefill", "prefill"].iter().any(|key| patch.get(*key).is_some_and(|v| v == "4096" || v == 4096)) {
        set_pinned(obj, "--prefill", Some(vec![json!("4096")]));
    }
    let (args, pins) = (groups(obj.get("args")), groups(obj.get("user_args")));
    for (name, keys) in MANAGED {
        if pins.iter().any(|g| flag(g) == name) && keys.iter().any(|key| patch.get(*key).is_some_and(|v| !v.is_null() && v != "")) {
            let now = args.iter().find(|g| flag(g) == name).map(|g| g[1..].to_vec());
            set_pinned(obj, name, now);
        }
    }
}

pub(super) fn is_half_default(value: &str) -> bool {
    value.parse::<f64>().is_ok_and(|n| (n - 0.5).abs() < 1e-9)
}

/// Kaydedilmiş ama başlatıcının okumadığı değerleri okuduğu yere de yazar. Eski sürümün profilleri de açılırken
/// düzelsin diye her başlatmadan önce çalışır.
pub(crate) fn align(obj: &mut Map<String, Value>) {
    let cfg = Value::Object(obj.clone());
    for (key, field) in [("vision_tokens", "max_tokens"), ("vision_min_tokens", "min_tokens")] {
        if let Some(tokens) = obj.get(key).filter(|v| v.as_u64().is_some()).cloned()
            && let Some(vision) = obj.get_mut("vision").and_then(Value::as_object_mut)
            // Resim okuyucunun bölümünde başka bir sayı varsa onu Strata sonradan yazmıştır. 300 kurulumun eski varsayılanıdır.
            && (!vision.contains_key(field) || (field == "max_tokens" && vision[field] == 300)) && !vision.contains_key("image_token_budget")
        {
            vision.insert(field.into(), tokens);
        }
    }
    if is_qwen4(&cfg) && !cfg.get(RESERVE_CHOSEN).is_some_and(|v| v == true) && pinned_value(&cfg, "--vram-reserve-mib").as_deref() == Some("512") {
        set_pinned(obj, "--vram-reserve-mib", None);
    }
    if !is_glimmer(&cfg) {
        heal_spec(obj);
    }
    let args = groups(obj.get("args"));
    let pinned = |name: &str| groups(obj.get("user_args")).iter().any(|g| flag(g) == name);
    let per_request = obj.get("batchMtp").and_then(Value::as_bool).unwrap_or_else(|| pinned("--batch-mtp") || args.iter().any(|g| flag(g) == "--batch-mtp"));
    let (batch_pinned, min_p_pinned) = (pinned("--batch-mtp"), pinned("--spec-min-p"));
    if per_request != batch_pinned {
        set_pinned(obj, "--batch-mtp", per_request.then(Vec::new));
    }
    // Qwen4 başlatıcısı `args` içindeki eşiği atar ve 0,5 koyar. Strata'nın bu bilgisayarda ölçtüğü değer varsa o geçerlidir.
    let min_p = args.iter().find(|g| flag(g) == "--spec-min-p").and_then(|g| g.get(1)?.as_str().map(str::to_string));
    let measured = obj.get("calibrated").is_some_and(|c| c.to_string().contains("--spec-min-p"));
    if let Some(min_p) = min_p.filter(|p| !min_p_pinned && !measured && !is_half_default(p)) {
        set_pinned(obj, "--spec-min-p", Some(vec![json!(min_p)]));
    }
}

/// Ekranda ayarı olan ya da Minus'un kendi yazdığı bayraklar; serbest satırdan verilemez.
pub(super) const OWN_FLAGS: [&str; 11] = [
    "--vram-reserve-mib", "--spec", "--batch", "--batch-mtp", "--parallel", "--resident-budget-gib", "--ple-io",
    "--conversation-cache-min-free-mib", "--conversation-cache-mib", "--conversation-cache-slots", "--deterministic",
];

/// Model dosyasını, kapıyı ya da yazılacak yeri değiştiren bayraklar.
pub(super) const CLOSED_FLAGS: [&str; 12] = [
    "--native", "--model", "--pack", "--ple-gguf", "--mmproj", "--mtp", "--serve", "--host", "--port", "--expert-profile", "--draft-model", "--info",
];

pub(super) fn is_free_flag(name: &str) -> bool {
    !OWN_FLAGS.contains(&name) && !MANAGED.iter().any(|(f, _)| *f == name)
}

/// Kişinin ekranda karşılığı olmayan bayrakları, tek satır hâlinde.
pub(super) fn free_flags(cfg: &Value) -> String {
    let words = groups(cfg.get("user_args")).into_iter().filter(|g| is_free_flag(flag(g))).flatten();
    words.filter_map(|w| w.as_str().map(str::to_string)).collect::<Vec<_>>().join(" ")
}

pub(super) fn parse_free_flags(line: &str) -> Result<Vec<Vec<Value>>, String> {
    let words: Vec<Value> = line.split_whitespace().map(|w| json!(w)).collect();
    let list = groups(Some(&Value::Array(words)));
    for group in &list {
        let name = flag(group);
        let plain = name.strip_prefix("--").is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'));
        if !plain {
            return Err(format!("Ek motor seçenekleri \"--ad değer\" biçiminde olmalı: {}", group[0].as_str().unwrap_or("")));
        }
        if !is_free_flag(name) {
            return Err(format!("{name} seçeneğinin ekranda kendi ayarı var; oradan değiştirin."));
        }
        if CLOSED_FLAGS.contains(&name) || name.starts_with("--dump-") || name.starts_with("--tokens") || name.ends_with("-gguf") || name.ends_with("-dir") || name.ends_with("-save") {
            return Err(format!("{name} dosya ya da bağlantı değiştirdiği için buradan verilemez."));
        }
    }
    Ok(list)
}

/// Strata'da bulunup eskiden Minus'tan yönetilemeyen seçeneklerin profildeki değerleri.
pub(crate) fn advanced(cfg: &Value) -> Value {
    let args = Value::Array(effective_args(cfg));
    let value = |name: &str| groups(Some(&args)).iter().find(|g| flag(g) == name).map(|g| g.get(1).and_then(Value::as_str).unwrap_or("").to_string());
    let recovery = match &cfg["reasoning_loop_recovery"] {
        Value::Bool(true) => "recover",
        Value::String(mode) if mode == "stop" || mode == "recover" => mode,
        // Anahtar yokken Strata Qwen4'te düşünmeyi cevaba geçirir, ötekilerde karışmaz.
        Value::Null if is_qwen4(cfg) => "recover",
        _ => "off",
    };
    json!({
        "answer_room": cfg["answer_room"] != false,
        "loop_recovery": recovery,
        "repeat_stop_tokens": cfg["repeat_stop_tokens"].as_u64().unwrap_or(256).to_string(),
        "level_at_end": cfg["effort_position"] == "end" && cfg.pointer("/env/STRATA_Q4_TAIL_EFFORT").is_some_and(|v| v == "1"),
        "deterministic": value("--deterministic").is_some(),
        "chat_cache_mib": value("--conversation-cache-mib").unwrap_or_else(|| "auto".into()),
        "chat_cache_slots": value("--conversation-cache-slots").unwrap_or_else(|| "4".into()),
        "extra_args": free_flags(cfg),
    })
}

/// Ekrandan gelen gelişmiş seçenekleri Strata'nın okuduğu yere yazar; gönderilmeyen seçenek değişmez.
pub(crate) fn apply_advanced(obj: &mut Map<String, Value>, patch: &Value) -> Result<(), String> {
    let text = |key: &str| patch.get(key).filter(|v| !v.is_null()).map(|v| v.as_str().map_or_else(|| v.to_string(), |s| s.trim().to_string()));
    let on = |key: &str| patch.get(key).and_then(Value::as_bool);
    if let Some(keep) = on("strata_answer_room") {
        if keep { obj.remove("answer_room"); } else { obj.insert("answer_room".into(), json!(false)); }
    }
    match text("strata_loop_recovery").as_deref() {
        Some("off") => { obj.insert("reasoning_loop_recovery".into(), json!(false)); }
        Some(mode @ ("stop" | "recover")) => { obj.insert("reasoning_loop_recovery".into(), json!(mode)); }
        _ => {}
    }
    if let Some(n) = text("strata_repeat_stop_tokens").and_then(|v| v.parse::<u64>().ok()) {
        if n == 256 { obj.remove("repeat_stop_tokens"); } else { obj.insert("repeat_stop_tokens".into(), json!(n)); }
    }
    if let Some(at_end) = on("strata_level_at_end") {
        let env = obj.entry("env").or_insert_with(|| json!({}));
        if let Some(env) = env.as_object_mut() {
            if at_end { env.insert("STRATA_Q4_TAIL_EFFORT".into(), json!("1")); } else { env.remove("STRATA_Q4_TAIL_EFFORT"); }
        }
        obj.insert("effort_position".into(), json!(if at_end { "end" } else { "start" }));
    }
    let drop_everywhere = |obj: &mut Map<String, Value>, name: &str| {
        for key in ["args", "args_written"] {
            if obj.contains_key(key) {
                let kept: Vec<Value> = groups(obj.get(key)).into_iter().filter(|g| flag(g) != name).flatten().collect();
                obj.insert(key.into(), Value::Array(kept));
            }
        }
        set_pinned(obj, name, None);
    };
    if let Some(fixed) = on("strata_deterministic") {
        drop_everywhere(obj, "--deterministic");
        if fixed {
            set_pinned(obj, "--deterministic", Some(Vec::new()));
        }
    }
    for (key, name, standard) in [("strata_chat_cache_mib", "--conversation-cache-mib", "auto"), ("strata_chat_cache_slots", "--conversation-cache-slots", "4")] {
        if let Some(value) = text(key).filter(|v| !v.is_empty()) {
            drop_everywhere(obj, name);
            if value != standard {
                set_pinned(obj, name, Some(vec![json!(value)]));
            }
        }
    }
    if let Some(line) = text("strata_extra_args") {
        let wanted = parse_free_flags(&line)?;
        for old in groups(obj.get("user_args")).iter().map(|g| flag(g).to_string()).filter(|f| is_free_flag(f)) {
            set_pinned(obj, &old, None);
        }
        for group in wanted {
            set_pinned(obj, flag(&group), Some(group[1..].to_vec()));
        }
    }
    Ok(())
}

/// Motor bu değişikliği ancak yeniden başlayınca görür mü? Örnekleme ve düşünme düzeyi her istekle gider.
pub(crate) fn needs_restart(before: &Value, after: &Value) -> bool {
    let engine_part = |cfg: &Value| {
        let mut cfg = cfg.clone();
        if let Some(obj) = cfg.as_object_mut() {
            for key in ["sampling", "effort", "thinking", "reasoning_effort", "ui_thinking_written", "args", "args_written", "user_args", RESERVE_CHOSEN] {
                obj.remove(key);
            }
        }
        cfg
    };
    let sorted = |cfg: &Value| {
        let args = Value::Array(effective_args(cfg));
        let mut list: Vec<String> = groups(Some(&args)).iter().map(|g| Value::Array(g.clone()).to_string()).collect();
        list.sort();
        list
    };
    engine_part(before) != engine_part(after) || sorted(before) != sorted(after)
}

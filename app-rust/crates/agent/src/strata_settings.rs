//! Profildeki ayarın motora gerçekten ulaşması.
//!
//! Strata'nın başlatıcısı profilin her anahtarını okumaz: kimini yalnızca kendi masaüstü uygulaması taşır, kimini
//! Qwen4 kuralları ezer, `user_args` ise hepsinin üstüne yazılır. Buradaki kurallar o başlatıcıya göre yazıldı
//! (`serve/server.py`, `serve/qwen4_kind.py`, `strata_control/user_args.py`; Strata 0.2.48).

use serde_json::{json, Map, Value};

/// Bir ayarın tek bayrağı; `user_args` içinde de varsa motor onu değil elle yazılanı kullanır.
const MANAGED: [(&str, &[&str]); 11] = [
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

/// Motorun tanıdığı sohbet belleği biçimleri (`--kv`), Glimmer'ınkiler dahil.
const KV_FORMATS: [&str; 11] = ["auto", "fp16", "bf16", "int8", "fp8", "k8v4", "q8_0", "q5_0", "q4_1", "q4_0", "nvfp4"];

pub(crate) fn is_qwen4(cfg: &Value) -> bool {
    let exe = cfg["exe"].as_str().unwrap_or("").replace('\\', "/").to_ascii_lowercase();
    cfg["arch"] == "qwen4exp_q4_lite"
        || exe == "component:strata-q4-lite"
        || exe.starts_with("component:strata-q4-lite/")
        || exe.rsplit('/').next().is_some_and(|name| name.starts_with("strata-q4-lite"))
}

/// Bayrak ve ardından gelen değerleri.
fn groups(args: Option<&Value>) -> Vec<Vec<Value>> {
    let mut out: Vec<Vec<Value>> = Vec::new();
    for arg in args.and_then(Value::as_array).into_iter().flatten() {
        match out.last_mut() {
            Some(last) if !arg.as_str().is_some_and(|a| a.starts_with("--")) => last.push(arg.clone()),
            _ => out.push(vec![arg.clone()]),
        }
    }
    out
}

fn flag(group: &[Value]) -> &str {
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

fn set_pinned(obj: &mut Map<String, Value>, name: &str, values: Option<Vec<Value>>) {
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

/// Minus'tan değişen ayar, profilde elle sabitlenmiş ya da Strata'nın ölçtüğü eski değere yenilmesin.
pub(crate) fn release_old_pins(obj: &mut Map<String, Value>, before: &Value, patch: &Value) {
    let min_p = ["strata_spec_min_p", "spec_min_p"].iter().find_map(|key| patch.get(*key)?.as_str().map(str::trim));
    if let Some(min_p) = min_p.filter(|p| !p.is_empty() && *p != spec_min_p(before)) {
        set_pinned(obj, "--spec-min-p", Some(vec![json!(min_p)]));
    }
    let (args, pins) = (groups(obj.get("args")), groups(obj.get("user_args")));
    for (name, keys) in MANAGED {
        if pins.iter().any(|g| flag(g) == name) && keys.iter().any(|key| patch.get(*key).is_some_and(|v| !v.is_null() && v != "")) {
            let now = args.iter().find(|g| flag(g) == name).map(|g| g[1..].to_vec());
            set_pinned(obj, name, now);
        }
    }
}

fn is_half_default(value: &str) -> bool {
    value.parse::<f64>().is_ok_and(|n| (n - 0.5).abs() < 1e-9)
}

/// Kaydedilmiş ama başlatıcının okumadığı değerleri okuduğu yere de yazar. Eski sürümün profilleri de açılırken
/// düzelsin diye her başlatmadan önce çalışır.
pub(crate) fn align(obj: &mut Map<String, Value>) {
    for (key, field) in [("vision_tokens", "max_tokens"), ("vision_min_tokens", "min_tokens")] {
        if let Some(tokens) = obj.get(key).filter(|v| v.as_u64().is_some()).cloned()
            && let Some(vision) = obj.get_mut("vision").and_then(Value::as_object_mut)
        {
            vision.insert(field.into(), tokens);
        }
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

/// Adım başına tahmin. Qwen4'te hızlı yazım açıkken motor 0'ı kabul etmez, 3 kullanır.
pub(crate) fn spec(cfg: &Value) -> String {
    let steps = pinned_value(cfg, "--spec")
        .or_else(|| cfg["qwen4_mtp_spec"].as_u64().map(|n| n.to_string()))
        .or_else(|| groups(cfg.get("args")).iter().find(|g| flag(g) == "--spec").and_then(|g| g.get(1)?.as_str().map(str::to_string)))
        .unwrap_or_else(|| "3".into());
    if steps == "0" && is_qwen4(cfg) && cfg["mtp"] != false { "3".into() } else { steps }
}

/// Motorun başlarken reddedeceği değer profile hiç yazılmaz. Dönen metin ekranda görünür.
/// `shown` profilin özetidir: form her kayıtta bütün değerleri yollar, zaten kayıtlı olan değer sorgulanmaz.
pub fn validate_strata_patch(patch: &Value, shown: Option<&Value>) -> Result<(), String> {
    let text = |keys: [&str; 2]| {
        let value = keys.iter().find_map(|k| patch.get(*k))?;
        let value = value.as_str().map_or_else(|| value.to_string(), |s| s.trim().to_string());
        let kept = shown.is_some_and(|s| s[keys[1]] == value.as_str());
        (!value.is_empty() && value != "null" && !kept).then(|| value.to_ascii_lowercase())
    };
    let whole = |v: &str, max: u64| v.parse::<u64>().is_ok_and(|n| n <= max);
    if let Some(kv) = text(["strata_kv", "kv"]).filter(|v| !KV_FORMATS.contains(&v.as_str())) {
        return Err(format!("Sohbet belleği biçimi bilinmiyor: {kv}"));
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
        (["strata_spec", "spec"], 64, "Adım başına tahmin"),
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

/// Ekranda ayarı olan ya da Minus'un kendi yazdığı bayraklar; serbest satırdan verilemez.
const OWN_FLAGS: [&str; 11] = [
    "--vram-reserve-mib", "--spec", "--batch", "--batch-mtp", "--parallel", "--resident-budget-gib", "--ple-io",
    "--conversation-cache-min-free-mib", "--conversation-cache-mib", "--conversation-cache-slots", "--deterministic",
];
/// Model dosyasını, kapıyı ya da yazılacak yeri değiştiren bayraklar.
const CLOSED_FLAGS: [&str; 12] = [
    "--native", "--model", "--pack", "--ple-gguf", "--mmproj", "--mtp", "--serve", "--host", "--port", "--expert-profile", "--draft-model", "--info",
];

fn is_free_flag(name: &str) -> bool {
    !OWN_FLAGS.contains(&name) && !MANAGED.iter().any(|(f, _)| *f == name)
}

/// Kişinin ekranda karşılığı olmayan bayrakları, tek satır hâlinde.
fn free_flags(cfg: &Value) -> String {
    let words = groups(cfg.get("user_args")).into_iter().filter(|g| is_free_flag(flag(g))).flatten();
    words.filter_map(|w| w.as_str().map(str::to_string)).collect::<Vec<_>>().join(" ")
}

fn parse_free_flags(line: &str) -> Result<Vec<Vec<Value>>, String> {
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
        Some("off") => { obj.remove("reasoning_loop_recovery"); }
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
            for key in ["sampling", "effort", "thinking", "reasoning_effort", "ui_thinking_written", "args", "args_written", "user_args"] {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{parse_strata_native_config_summary, update_strata_native_config};
    use std::{fs, path::PathBuf};

    struct Profile(PathBuf);
    impl Profile {
        fn new(name: &str, extra: Value) -> Self {
            let path = std::env::temp_dir().join(format!("minus_ayar_{name}_{}.json", std::process::id()));
            let args = json!(["--native", "m.gguf", "--kv", "int8", "--vision", "--spec", "2", "--expert-cache", "auto", "--prefill", "4096", "--max-context", "65536"]);
            let mut cfg = json!({
                "arch": "qwen4exp_q4_lite", "model_name": "qwen4", "port": 18500, "args": args, "args_written": args,
                "drafting": "off", "qwen4_mtp": "mtp", "qwen4_mtp_mode": "auto", "qwen4_mtp_spec": 3,
                "vision": { "mmproj": "mmproj.gguf", "max_tokens": 300 }, "env": { "STRATA_RAM_KEEP_GIB": "4" }
            });
            for (key, value) in extra.as_object().unwrap() {
                cfg[key] = value.clone();
            }
            fs::write(&path, cfg.to_string()).unwrap();
            Self(path)
        }
        /// Ekran gibi: bütün değerler okunur, istenenler değiştirilip hepsi geri yollanır.
        fn save(&self, changes: Value) -> Value {
            let shown = self.shown();
            let mut form = json!({
                "ctx-size": shown["max_context"], "strata_kv": shown["kv"], "strata_kv_grow": shown["kv_grow"], "strata_kv_resident": shown["kv_resident"],
                "strata_expert_cache": shown["expert_cache"], "strata_prefill": shown["prefill"], "strata_spec": shown["spec"],
                "strata_spec_min_p": shown["spec_min_p"], "strata_mtp_mode": shown["mtp_mode"], "strata_drafting": shown["drafting"],
                "strata_batch_mtp": shown["batch_mtp"], "strata_parallel": shown["parallel"], "strata_vision_tokens": shown["vision_tokens"],
                "strata_vision_min_tokens": shown["vision_min_tokens"], "strata_ram_keep_gib": shown["ram_keep_gib"]
            });
            for (key, value) in changes.as_object().unwrap() {
                form[key] = value.clone();
            }
            update_strata_native_config(&self.0, &form).unwrap()
        }
        fn shown(&self) -> Value {
            parse_strata_native_config_summary(&self.0).unwrap()
        }
        fn file(&self) -> Value {
            serde_json::from_str(&fs::read_to_string(&self.0).unwrap()).unwrap()
        }
    }
    impl Drop for Profile {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.0);
        }
    }

    #[test]
    fn image_detail_is_written_where_the_launcher_reads_it() {
        let p = Profile::new("gorsel", json!({}));
        assert_eq!(p.shown()["vision_tokens"], "1024");
        p.save(json!({ "strata_vision_tokens": "2048", "strata_vision_min_tokens": "128" }));
        assert_eq!((&p.file()["vision"]["max_tokens"], &p.file()["vision"]["min_tokens"]), (&json!(2048), &json!(128)));
        p.save(json!({ "strata_vision_min_tokens": "0" }));
        assert!(p.file()["vision"].get("min_tokens").is_none());
    }

    #[test]
    fn values_an_older_version_saved_reach_the_engine_at_the_next_start() {
        let p = Profile::new("eski", json!({ "vision_tokens": 2048, "batchMtp": true, "args": ["--spec-min-p", "0.7", "--batch-mtp"], "args_written": ["--spec-min-p", "0.7", "--batch-mtp"] }));
        crate::strata_mgr::align_strata_profile(&p.0).unwrap();
        let file = p.file();
        assert_eq!(file["vision"]["max_tokens"], 2048);
        assert_eq!(pinned_value(&file, "--spec-min-p").as_deref(), Some("0.7"));
        assert!(file["user_args"].as_array().unwrap().contains(&json!("--batch-mtp")));
    }

    #[test]
    fn qwen4_guessing_settings_reach_the_engine() {
        let p = Profile::new("tahmin", json!({}));
        p.save(json!({}));
        assert!(pinned_value(&p.file(), "--spec").is_none(), "değişmeyen sayı Strata'nın kendi seçimini kilitlemez");
        p.save(json!({ "strata_spec_min_p": "0.7", "strata_batch_mtp": true, "strata_parallel": "4" }));
        assert_eq!(pinned_value(&p.file(), "--spec-min-p").as_deref(), Some("0.7"));
        assert!(p.file()["user_args"].as_array().unwrap().contains(&json!("--batch-mtp")));
        p.save(json!({ "strata_spec_min_p": "0.5", "strata_batch_mtp": false }));
        assert_eq!(p.shown()["spec_min_p"], "0.5");
        assert!(!p.file()["user_args"].to_string().contains("batch"));
    }

    #[test]
    fn turning_guessing_off_really_turns_it_off_on_qwen4() {
        let p = Profile::new("kapali", json!({}));
        assert_eq!((&p.shown()["drafting"], &p.shown()["mtp_mode"]), (&json!("auto"), &json!("auto")), "kurulumun yazdığı off, Otomatik demektir");
        p.save(json!({}));
        assert!(p.file().get("mtp").is_none(), "değişmeden kaydetmek tahmini kapatmaz");
        p.save(json!({ "strata_drafting": "off" }));
        assert_eq!((&p.file()["mtp"], &p.shown()["drafting"], &p.shown()["mtp_mode"]), (&json!(false), &json!("off"), &json!("off")));
        p.save(json!({ "strata_drafting": "auto" }));
        assert_eq!((p.file().get("mtp"), &p.shown()["mtp_mode"]), (None, &json!("auto")));
        p.save(json!({ "strata_spec": "0" }));
        assert_eq!((&p.file()["mtp"], &p.shown()["spec"]), (&json!(false), &json!("0")));
        p.save(json!({ "strata_mtp_mode": "on" }));
        assert_eq!((&p.file()["mtp"], &p.shown()["spec"], &p.shown()["drafting"]), (&json!(true), &json!("3"), &json!("auto")));
    }

    #[test]
    fn a_hand_pinned_flag_is_shown_and_can_be_changed_from_minus() {
        let p = Profile::new("sabit", json!({ "user_args": ["--kv", "fp16", "--max-context", "131072", "--kv-grow", "--deterministic"] }));
        assert_eq!((&p.shown()["kv"], &p.shown()["max_context"], &p.shown()["kv_grow"]), (&json!("fp16"), &json!("131072"), &json!(true)));
        p.save(json!({ "strata_kv": "k8v4", "strata_kv_grow": false }));
        let args = Value::Array(effective_args(&p.file()));
        let has = |f: &str| args.as_array().unwrap().contains(&json!(f));
        assert!(has("k8v4") && has("131072") && !has("fp16") && !has("65536") && !has("--kv-grow"), "{args}");
        assert!(has("--deterministic"), "Minus'un tanımadığı elle yazılmış bayrak korunur");
    }

    #[test]
    fn only_engine_changes_ask_for_a_restart() {
        let p = Profile::new("yeniden", json!({}));
        p.save(json!({}));
        assert_eq!(p.save(json!({}))["needs_restart"], false);
        assert_eq!(p.save(json!({ "temp": "0.2", "reasoning-effort": "low" }))["needs_restart"], false);
        assert_eq!(p.save(json!({ "ctx-size": "32768" }))["needs_restart"], true);
        assert_eq!(p.save(json!({ "strata_idle_unload_s": "900" }))["needs_restart"], true);
    }

    #[test]
    fn a_value_the_engine_refuses_is_never_saved() {
        let p = Profile::new("gecersiz", json!({}));
        for bad in [json!({ "strata_kv": "zzz" }), json!({ "strata_expert_cache": "çok" }), json!({ "strata_prefill": "abc" }), json!({ "strata_spec_min_p": "5" }),
            json!({ "strata_vision_tokens": "99999" }), json!({ "strata_vram_reserve": "-5" }), json!({ "strata_reasoning_budget_tokens": "-1" })]
        {
            let before = p.file();
            assert!(update_strata_native_config(&p.0, &bad).is_err(), "{bad}");
            assert_eq!(p.file(), before);
        }
        for good in [json!({ "strata_kv": "fp8" }), json!({ "strata_prefill": "auto:16384" }), json!({ "strata_expert_cache": 4096 }), json!({ "parallel": "auto" })] {
            assert!(validate_strata_patch(&good, None).is_ok(), "{good}");
        }
    }

    #[test]
    fn strata_options_without_a_screen_can_be_managed() {
        let p = Profile::new("gelismis", json!({ "user_args": ["--prompt-cache", "12"] }));
        let shown = p.shown()["advanced"].clone();
        assert_eq!(shown, json!({ "answer_room": true, "loop_recovery": "off", "repeat_stop_tokens": "256", "level_at_end": false,
            "deterministic": false, "chat_cache_mib": "auto", "chat_cache_slots": "4", "extra_args": "--prompt-cache 12" }));
        let all = json!({ "strata_answer_room": false, "strata_loop_recovery": "stop", "strata_repeat_stop_tokens": "64", "strata_level_at_end": true,
            "strata_deterministic": true, "strata_chat_cache_mib": "4096", "strata_chat_cache_slots": "8", "strata_extra_args": "--prompt-cache-every 8192 --prompt-cache-tail" });
        assert_eq!(p.save(all)["needs_restart"], true);
        let file = p.file();
        assert_eq!((&file["answer_room"], &file["reasoning_loop_recovery"], &file["repeat_stop_tokens"]), (&json!(false), &json!("stop"), &json!(64)));
        assert_eq!((&file["effort_position"], &file["env"]["STRATA_Q4_TAIL_EFFORT"]), (&json!("end"), &json!("1")));
        let args: Vec<String> = effective_args(&file).iter().map(|a| a.as_str().unwrap().into()).collect();
        let line = args.join(" ");
        for part in ["--deterministic", "--conversation-cache-mib 4096", "--conversation-cache-slots 8", "--prompt-cache-every 8192 --prompt-cache-tail"] {
            assert!(line.contains(part), "{part}: {line}");
        }
        assert!(!line.contains("--prompt-cache 12"));
        p.save(json!({}));
        assert_eq!(p.shown()["advanced"]["extra_args"], "--prompt-cache-every 8192 --prompt-cache-tail", "gönderilmeyen seçenek korunur");
        p.save(json!({ "strata_answer_room": true, "strata_loop_recovery": "off", "strata_repeat_stop_tokens": "256", "strata_level_at_end": false,
            "strata_deterministic": false, "strata_chat_cache_mib": "auto", "strata_chat_cache_slots": "4", "strata_extra_args": "--prompt-cache 12" }));
        assert_eq!(p.shown()["advanced"], shown, "her seçenek eski hâline döner");
        for bad in ["--native C:\\\\x.gguf", "--port 80", "--kv int8", "--dump-logits x", "rm -rf", "--conversation-spill-dir C:\\\\x", "--A"] {
            assert!(validate_strata_patch(&json!({ "strata_extra_args": bad }), None).is_err(), "{bad}");
        }
    }

    #[test]
    fn values_strata_itself_wrote_survive_a_save() {
        let args = json!(["--expert-cache", "2048,1024", "--spec-min-p", "0.5"]);
        let p = Profile::new("yabanci", json!({ "args": args, "args_written": args, "user_args": ["--batch-mtp"], "calibrated": { "settings": ["--spec-min-p", "0.35"] } }));
        assert_eq!((&p.shown()["spec_min_p"], &p.shown()["batch_mtp"]), (&json!("0.35"), &json!(true)));
        crate::strata_mgr::align_strata_profile(&p.0).unwrap();
        assert_eq!(p.file()["user_args"], json!(["--batch-mtp"]), "elle sabitlenen bayrak açılışta silinmez");
        p.save(json!({ "strata_kv": "k8v4" }));
        assert_eq!((&p.shown()["expert_cache"], &p.shown()["kv"]), (&json!("2048,1024"), &json!("k8v4")), "ekranın bilmediği değer kaydı engellemez");
        p.save(json!({ "strata_spec_min_p": "0.5" }));
        assert_eq!(pinned_value(&p.file(), "--spec-min-p").as_deref(), Some("0.5"), "kişinin seçimi ölçülen değerin önüne geçer");
    }

    #[test]
    fn saving_another_setting_does_not_shrink_the_ram_budget() {
        let p = Profile::new("ram", json!({}));
        let budget = |p: &Profile| effective_args(&p.file()).iter().skip_while(|a| *a != "--resident-budget-gib").nth(1).cloned();
        let ram = |avail: f64, more: Value| {
            let mut patch = json!({ "strata_ram_keep_gib": "4", "_test_total_ram_gib": 15.71, "_test_avail_ram_gib": avail });
            patch.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            p.save(patch);
        };
        ram(12.0, json!({}));
        let first = budget(&p);
        assert!(first.is_some());
        ram(3.0, json!({ "temp": "0.3" }));
        assert_eq!(budget(&p), first);
        ram(12.0, json!({ "strata_ram_keep_gib": "8" }));
        assert_ne!(budget(&p), first);
    }
}

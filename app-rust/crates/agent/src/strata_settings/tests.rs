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
fn the_fastest_settings_reach_the_engine_and_leave_the_rest_alone() {
    let off = Profile::new("en_hizli", json!({ "mtp": false }));
    let (before, want) = (off.shown(), off.shown()["fastest"].clone());
    update_strata_native_config(&off.0, &want).unwrap();
    let (shown, file) = (off.shown(), off.file());
    for (key, value) in want.as_object().unwrap() {
        let seen = match key.as_str() {
            "strata_vram_reserve" => &shown["vram_reserve_mib"],
            other => &shown[other.trim_start_matches("strata_")],
        };
        assert_eq!(seen, value, "{key}");
    }
    assert_eq!((&shown["max_context"], &shown["sampling"], &shown["effort"]), (&before["max_context"], &before["sampling"], &before["effort"]));
    assert_eq!(pinned_value(&file, "--vram-reserve-mib").as_deref(), Some("256"));
    // Aynı ayarlar yeniden uygulanınca dosyada hiçbir şey değişmez.
    update_strata_native_config(&off.0, &want).unwrap();
    assert_eq!(off.file(), file);
    assert!(fastest(&json!({ "arch": "glimmer" })).is_null(), "ölçülmemiş aileye hız ayarı önerilmez");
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
    assert_eq!(shown, json!({ "answer_room": true, "loop_recovery": "recover", "repeat_stop_tokens": "256", "level_at_end": false,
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
    p.save(json!({ "strata_answer_room": true, "strata_loop_recovery": "recover", "strata_repeat_stop_tokens": "256", "strata_level_at_end": false,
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
    let p = Profile::new("ram", json!({ "env": { "STRATA_RAM_KEEP_GIB": "2" } }));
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

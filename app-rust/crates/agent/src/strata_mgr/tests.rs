use super::*;

#[test]
fn a_profile_is_never_borrowed_from_a_similar_model() {
    let cfg = |name: &str, path: &str| json!({ "model_name": name, "native_path": path, "port": 18500 });
    let other = cfg("Qwen4-35B-A3B-abliterated", r"D:\m\Qwen4-35B-A3B-abliterated\Qwen4-35B-A3B-abliterated-Q4_K_M.gguf");
    let own = cfg("Qwen 4", r"C:\hub\Qwen4-35B-A3B\model-UD-IQ3_XXS.gguf");
    let pick = |configs: &[&Value], hint: &str| pick_strata_config(configs.iter().map(|c| (*c).clone()).collect(), hint).map(|c| c["model_name"].clone());
    assert_eq!(pick(&[&other], "strata-Qwen4-35B-A3B"), None);
    assert_eq!(pick(&[&other, &own], "strata-Qwen4-35B-A3B"), Some(json!("Qwen 4")));
    assert_eq!(pick(&[&own, &other], "qwen4-35b-a3b-abliterated"), Some(json!("Qwen4-35B-A3B-abliterated")));
    // Niceleme eki aynı modeldir.
    for name in ["Gemma-4-12B-UD-IQ3_XXS", "gemma-4-12b.gguf", "Gemma-4-12B-Q4_K_M-00001-of-00003.gguf", "gemma-4-12b-bf16", "gemma-4-12b-int4"] {
        assert_eq!(pick(&[&cfg("x", name)], "gemma-4-12b"), Some(json!("x")), "{name}");
    }
    for name in ["gemma-4-12b-it", "gemma-4-12b-vision", "gemma-4-12"] {
        assert_eq!(pick(&[&cfg("x", name)], "gemma-4-12b"), None, "{name}");
    }
    assert_eq!(pick(&[&other], ""), Some(json!("Qwen4-35B-A3B-abliterated")), "ad verilmezse varsayılan profil");
}

#[test]
fn strata_env_allowlist_blocks_python_injection_keys() {
    assert!(is_allowed_strata_env_key("STRATA_RAM_KEEP_GIB"));
    assert!(is_allowed_strata_env_key("CUDA_VISIBLE_DEVICES"));
    assert!(is_allowed_strata_env_key("GGML_CUDA_ENABLE_UNIFIED_MEMORY"));
    assert!(is_allowed_strata_env_key("TOKENIZERS_PARALLELISM"));
    assert!(!is_allowed_strata_env_key("PYTHONPATH"));
    assert!(!is_allowed_strata_env_key("PYTHONSTARTUP"));
    assert!(!is_allowed_strata_env_key("PATH"));
    assert!(!is_allowed_strata_env_key("LD_PRELOAD"));
    assert!(!is_allowed_strata_env_key(""));
}

#[test]
fn parses_and_updates_glimmer_install_profile() {
    let tmp = std::env::temp_dir().join("minus_test_glimmer_profile.json");
    let sample = json!({
        "exe": "component:strata-glimmer",
        "args": [
            "--model", "C:\\models\\glimmer\\Muse-Glimmer-1.5-30B-GSQ-RCO-IQ3_XXS.gguf",
            "--ctx", "262144",
            "--parallel", "1",
            "--kv", "auto",
            "--mmproj", "C:\\models\\glimmer\\mmproj-Muse-Glimmer-1.5-30B-Q8_0.gguf",
            "--vision-mode", "cpu"
        ],
        "args_written": [
            "--model", "C:\\models\\glimmer\\Muse-Glimmer-1.5-30B-GSQ-RCO-IQ3_XXS.gguf",
            "--ctx", "262144",
            "--kv", "auto"
        ],
        "model_name": "glimmer-gsq-rco-iq3_xxs",
        "arch": "muse-glimmer",
        "family": "glimmer",
        "port": 8080,
        "glimmer_mmproj": "C:\\models\\glimmer\\mmproj-Muse-Glimmer-1.5-30B-Q8_0.gguf",
        "mtp": true,
        "reasoning_effort": "high",
        "ui_vision_enabled": true
    });
    fs::write(&tmp, serde_json::to_string_pretty(&sample).unwrap()).unwrap();
    let parsed = parse_strata_native_config_summary(&tmp).expect("parsed glimmer");
    assert_eq!(parsed["max_context"], "262144");
    assert_eq!(parsed["effort"], "high");
    assert_eq!(parsed["has_vision_mmproj"], true);
    assert_eq!(parsed["has_mtp"], true);
    assert_eq!(parsed["files"]["mmproj"], "C:\\models\\glimmer\\mmproj-Muse-Glimmer-1.5-30B-Q8_0.gguf");

    let updated = update_strata_native_config(&tmp, &json!({
        "ctx-size": "131072",
        "strata_kv": "q4_0",
        "reasoning-effort": "medium"
    })).expect("updated glimmer");
    assert_eq!(updated["max_context"], "131072");
    assert_eq!(updated["kv"], "q4_0");
    assert_eq!(updated["effort"], "medium");
    let raw_after: Value = serde_json::from_str(&fs::read_to_string(&tmp).unwrap()).unwrap();
    assert_eq!(raw_after["reasoning_effort"], "medium");
    let _ = fs::remove_file(&tmp);
}

#[test]
fn updates_and_clears_file_roles_without_leaking_api_key() {
    let tmp = std::env::temp_dir().join("minus_test_file_roles_qwen.json");
    let sample = json!({
        "api_key": "sk-super-secret-do-not-leak",
        "model_name": "qwen4-35b-a3b",
        "arch": "qwen4-35b-a3b",
        "port": 18500,
        "args": [
            "--native", "C:\\models\\qwen\\old-shard1.gguf",
            "--ple-gguf", "C:\\models\\qwen\\old-shard2.gguf",
            "--max-context", "262144",
            "--kv", "int8"
        ],
        "args_written": [
            "--native", "C:\\models\\qwen\\old-shard1.gguf",
            "--ple-gguf", "C:\\models\\qwen\\old-shard2.gguf"
        ],
        "vision": { "mmproj": "C:\\models\\qwen\\old-mmproj.gguf" },
        "qwen4_mtp": "C:\\models\\qwen\\old-mtp.gguf",
        "qwen4_loop": "C:\\models\\qwen\\old-loop.gguf"
    });
    fs::write(&tmp, serde_json::to_string_pretty(&sample).unwrap()).unwrap();

    // 1. Güncelleme
    let updated = update_strata_native_config(&tmp, &json!({
        "file_roles": {
            "shard1": "C:\\models\\qwen\\new-shard1.gguf",
            "shard2": "C:\\models\\qwen\\new-shard2.gguf",
            "mmproj": "C:\\models\\qwen\\new-mmproj.gguf",
            "mtp": "C:\\models\\qwen\\new-mtp.gguf",
            "loop": "C:\\models\\qwen\\new-loop.gguf"
        }
    })).expect("file_roles update ok");
    assert!(updated.get("api_key").is_none());
    assert_eq!(updated["files"]["model"], "C:\\models\\qwen\\new-shard1.gguf");
    assert_eq!(updated["files"]["ple"], "C:\\models\\qwen\\new-shard2.gguf");
    assert_eq!(updated["files"]["mmproj"], "C:\\models\\qwen\\new-mmproj.gguf");
    assert_eq!(updated["files"]["mtp"], "C:\\models\\qwen\\new-mtp.gguf");
    assert_eq!(updated["files"]["loop"], "C:\\models\\qwen\\new-loop.gguf");

    // 2. Yıkıcı enjeksiyon testi: kontrol karakteri reddedilmeli ve dosya bozulmamalı
    let err = update_strata_native_config(&tmp, &json!({
        "file_roles": { "mmproj": "C:\\bad\0path.gguf" }
    }));
    assert!(err.is_err());

    // 3. Boş string ile opsiyonel yollar temizlenmeli, ama ana model (shard1) korunmalı
    let cleared = update_strata_native_config(&tmp, &json!({
        "file_roles": {
            "shard1": "",
            "shard2": "",
            "mmproj": "",
            "mtp": "",
            "loop": ""
        }
    })).expect("clear optional roles ok");
    assert_eq!(cleared["files"]["model"], "C:\\models\\qwen\\new-shard1.gguf");
    assert!(cleared["files"].get("ple").is_none());
    assert!(cleared["files"].get("mmproj").is_none());
    assert!(cleared["files"].get("mtp").is_none());
    assert!(cleared["files"].get("loop").is_none());

    let raw_after: Value = serde_json::from_str(&fs::read_to_string(&tmp).unwrap()).unwrap();
    assert_eq!(raw_after["api_key"], "sk-super-secret-do-not-leak");
    let _ = fs::remove_file(&tmp);
}

#[test]
fn delete_strata_profile_enforces_sandbox_and_preserves_weights() {
    let base = std::env::temp_dir().join("minus_test_delete_profile_suite");
    let _ = fs::remove_dir_all(&base);
    let ni_dir = base.join("native-instances");
    let inst_dir = base.join("install");
    let outside_dir = base.join("outside");
    fs::create_dir_all(&ni_dir).unwrap();
    fs::create_dir_all(&inst_dir).unwrap();
    fs::create_dir_all(&outside_dir).unwrap();

    let valid_ni = ni_dir.join("qwen-test.json");
    let valid_inst = inst_dir.join("strata-glimmer-test.json");
    let bad_prefix_inst = inst_dir.join("other-settings.json");
    let weight_file = ni_dir.join("model.gguf");
    let outside_json = outside_dir.join("strata-secret.json");

    fs::write(&valid_ni, r#"{"model_name":"qwen"}"#).unwrap();
    fs::write(&valid_inst, r#"{"model_name":"glimmer"}"#).unwrap();
    fs::write(&bad_prefix_inst, r#"{"keep":true}"#).unwrap();
    fs::write(&weight_file, "FAKE_WEIGHT_BYTES").unwrap();
    fs::write(&outside_json, r#"{"outside":true}"#).unwrap();

    let roots = vec![
        (ni_dir.clone(), None),
        (inst_dir.clone(), Some("strata-")),
    ];

    // Yıkıcı negatif testler
    assert!(delete_strata_profile_in_dirs(Path::new(""), &roots).is_err());
    assert!(delete_strata_profile_in_dirs(&ni_dir, &roots).is_err());
    assert!(delete_strata_profile_in_dirs(&weight_file, &roots).is_err());
    assert!(delete_strata_profile_in_dirs(&outside_json, &roots).is_err());
    assert!(delete_strata_profile_in_dirs(&bad_prefix_inst, &roots).is_err());
    assert!(delete_strata_profile_in_dirs(&ni_dir.join("..\\outside\\strata-secret.json"), &roots).is_err());
    assert!(delete_strata_profile_in_dirs(&ni_dir.join("missing.json"), &roots).is_err());

    // Pozitif silme testleri
    let del1 = delete_strata_profile_in_dirs(&valid_ni, &roots).expect("delete native-instance");
    assert_eq!(del1["ok"], true);
    assert!(!valid_ni.exists());
    assert!(weight_file.exists(), "ağırlık dosyasına asla dokunulmamalı");

    let del2 = delete_strata_profile_in_dirs(&valid_inst, &roots).expect("delete strata-* install");
    assert_eq!(del2["ok"], true);
    assert!(!valid_inst.exists());
    assert!(bad_prefix_inst.exists());
    assert!(outside_json.exists());

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn ram_keep_sets_real_resident_budget_and_spec_pins_user_args_and_handles_bom() {
    assert_eq!(compute_resident_budget_gib(15.71, 0), None);
    assert_eq!(compute_resident_budget_gib(15.71, 2), Some(7));
    assert_eq!(compute_resident_budget_gib(15.71, 4), Some(5));
    assert_eq!(compute_resident_budget_gib(15.71, 5), Some(4));
    assert_eq!(compute_resident_budget_gib(15.71, 8), Some(2));
    assert_eq!(compute_resident_budget_gib(32.0, 4), None);

    let tmp = std::env::temp_dir().join("minus_test_ram_budget_bom.json");
    let sample = json!({
        "model_name": "qwen4-35b-a3b-gsq-rco-iq3_xxs-abliterated",
        "port": 18500,
        "drafting": "dflash2",
        "args": ["--max-context", "131072", "--kv", "int8", "--vision", "--spec", "3"],
        "args_written": ["--max-context", "131072", "--kv", "int8", "--vision", "--spec", "3"],
        "user_args": ["--vram-reserve-mib", "512"],
        "env": { "STRATA_RAM_KEEP_GIB": "2" }
    });
    // UTF-8 BOM ile yaz
    let with_bom = format!("\u{FEFF}{}", serde_json::to_string_pretty(&sample).unwrap());
    fs::write(&tmp, with_bom).unwrap();
    assert!(parse_strata_native_config_summary(&tmp).is_some(), "BOM'lu JSON okunabilmeli");

    // RAM Koruma=4, spec=8, vision=false, kv=k8v4 uygula
    update_strata_native_config(&tmp, &json!({
        "strata_ram_keep_gib": "4",
        "_test_total_ram_gib": 15.71,
        "strata_spec": "8",
        "strata_vision": false,
        "strata_kv": "k8v4",
        "strata_vram_reserve": "0"
    })).expect("update ok");

    let raw_after: Value = serde_json::from_str(&fs::read_to_string(&tmp).unwrap()).unwrap();
    assert_eq!(raw_after["env"]["STRATA_RAM_KEEP_GIB"], "4");
    assert_eq!(raw_after["ui_vision_enabled"], false);
    for k in ["args", "args_written", "user_args"] {
        let arr = raw_after[k].as_array().unwrap();
        assert_eq!(get_arg_val(arr, "--resident-budget-gib").as_deref(), Some("5"), "{k} must set --resident-budget-gib");
        assert_eq!(get_arg_val(arr, "--conversation-cache-min-free-mib").as_deref(), Some("4096"), "{k} must set --conversation-cache-min-free-mib");
        assert_eq!(get_arg_val(arr, "--ple-io").as_deref(), Some("direct"), "{k} must set --ple-io direct");
        assert_eq!(get_arg_val(arr, "--spec").as_deref(), Some("8"), "{k} must pin --spec 8");
    }
    assert!(!has_arg_flag(raw_after["args"].as_array().unwrap(), "--vision"));

    // RAM Koruma=0 yapılınca hem --resident-budget-gib hem --conversation-cache-min-free-mib temizlenmeli
    update_strata_native_config(&tmp, &json!({
        "strata_ram_keep_gib": "0",
        "_test_total_ram_gib": 15.71
    })).expect("clear ram keep ok");
    let raw_cleared: Value = serde_json::from_str(&fs::read_to_string(&tmp).unwrap()).unwrap();
    assert_eq!(get_arg_val(raw_cleared["args"].as_array().unwrap(), "--resident-budget-gib"), None);
    assert_eq!(get_arg_val(raw_cleared["user_args"].as_array().unwrap(), "--resident-budget-gib"), None);
    assert_eq!(get_arg_val(raw_cleared["args"].as_array().unwrap(), "--conversation-cache-min-free-mib"), None);
    assert_eq!(get_arg_val(raw_cleared["user_args"].as_array().unwrap(), "--conversation-cache-min-free-mib"), None);

    // --kv-resident 16384 -> motor alt sınırı 20480'e çekilmeli ve --kv-grow kapatılmalı
    update_strata_native_config(&tmp, &json!({
        "strata_kv_grow": true,
        "strata_kv_resident": "16384"
    })).expect("kv_resident clamp ok");
    let raw_kr: Value = serde_json::from_str(&fs::read_to_string(&tmp).unwrap()).unwrap();
    assert_eq!(get_arg_val(raw_kr["args"].as_array().unwrap(), "--kv-resident").as_deref(), Some("20480"));
    assert!(!has_arg_flag(raw_kr["args"].as_array().unwrap(), "--kv-grow"));

    // --kv-grow açılınca (kv_resident=0) --kv-resident kaldırılmalı
    update_strata_native_config(&tmp, &json!({
        "strata_kv_grow": true,
        "strata_kv_resident": "0"
    })).expect("kv_grow clears kv_resident ok");
    let raw_kg: Value = serde_json::from_str(&fs::read_to_string(&tmp).unwrap()).unwrap();
    assert!(has_arg_flag(raw_kg["args"].as_array().unwrap(), "--kv-grow"));
    assert_eq!(get_arg_val(raw_kg["args"].as_array().unwrap(), "--kv-resident"), None);

    let _ = fs::remove_file(&tmp);
}

#[test]
fn resource_profile_normalizes_eco_to_work() {
    let tmp = std::env::temp_dir().join("minus_test_resource_profile_norm.json");
    let sample = json!({
        "model_name": "qwen4-35b-a3b",
        "port": 18500,
        "ui_resource_profile": "eco",
        "args": ["--max-context", "131072"],
        "args_written": ["--max-context", "131072"]
    });
    fs::write(&tmp, serde_json::to_string_pretty(&sample).unwrap()).unwrap();

    let parsed = parse_strata_native_config_summary(&tmp).expect("parsed");
    assert_eq!(parsed["resource_profile"], "work");

    let updated_eco = update_strata_native_config(&tmp, &json!({
        "strata_resource_profile": "eco"
    })).expect("update eco");
    assert_eq!(updated_eco["resource_profile"], "work");
    let raw_eco: Value = serde_json::from_str(&fs::read_to_string(&tmp).unwrap()).unwrap();
    assert_eq!(raw_eco["ui_resource_profile"], "work");

    let updated_perf = update_strata_native_config(&tmp, &json!({
        "strata_resource_profile": "performance"
    })).expect("update performance");
    assert_eq!(updated_perf["resource_profile"], "performance");
    let raw_perf: Value = serde_json::from_str(&fs::read_to_string(&tmp).unwrap()).unwrap();
    assert_eq!(raw_perf["ui_resource_profile"], "performance");

    assert_eq!(strata_creation_flags_for_profile("work"), 0x0800_4000);
    assert_eq!(strata_creation_flags_for_profile("eco"), 0x0800_4000);
    assert_eq!(strata_creation_flags_for_profile("performance"), 0x0800_0020);

    let _ = fs::remove_file(&tmp);
}

#[test]
fn all_eight_general_settings_roundtrip_accurately() {
    let tmp = std::env::temp_dir().join("minus_test_all_eight_settings.json");
    let sample = json!({
        "model_name": "qwen4-35b-a3b-test",
        "port": 18500,
        "args": ["--max-context", "32768"],
        "args_written": ["--max-context", "32768"],
        "fit_max_tokens": true,
        "ui_resource_profile": "work",
        "thinking": "on",
        "effort": "high",
        "effort_position": "start",
        "anthropic_thinking": "model"
    });
    fs::write(&tmp, serde_json::to_string_pretty(&sample).unwrap()).unwrap();

    let updated = update_strata_native_config(&tmp, &json!({
        "ctx-size": "65536",
        "strata_fit_max_tokens": false,
        "strata_resource_profile": "performance",
        "reasoning-effort": "xhigh",
        "strata_reasoning_budget_tokens": "8192",
        "strata_effort_position": "end",
        "strata_anthropic_thinking": "on_request"
    })).expect("update all settings");

    assert_eq!(updated["max_context"], "65536");
    assert_eq!(updated["fit_max_tokens"], false);
    assert_eq!(updated["resource_profile"], "performance");
    assert_eq!(updated["effort"], "xhigh");
    assert_eq!(updated["thinking"], "on");
    assert_eq!(updated["reasoning_budget_tokens"], "8192");
    assert_eq!(updated["effort_position"], "end");
    assert_eq!(updated["anthropic_thinking"], "on_request");

    let raw: Value = serde_json::from_str(&fs::read_to_string(&tmp).unwrap()).unwrap();
    assert_eq!(get_arg_val(raw["args"].as_array().unwrap(), "--max-context").as_deref(), Some("65536"));
    assert_eq!(get_arg_val(raw["args_written"].as_array().unwrap(), "--max-context").as_deref(), Some("65536"));
    assert_eq!(raw["fit_max_tokens"], false);
    assert_eq!(raw["ui_resource_profile"], "performance");
    assert_eq!(raw["effort"], "xhigh");
    assert_eq!(raw["reasoning_budget_tokens"], 8192);
    assert_eq!(raw["effort_position"], "end");
    assert_eq!(raw["anthropic_thinking"], "on_request");

    let off_upd = update_strata_native_config(&tmp, &json!({
        "reasoning-effort": "off",
        "strata_reasoning_budget_tokens": "0"
    })).expect("update off");
    assert_eq!(off_upd["effort"], "off");
    assert_eq!(off_upd["thinking"], "off");
    assert_eq!(off_upd["reasoning_budget_tokens"], "0");
    let raw_off: Value = serde_json::from_str(&fs::read_to_string(&tmp).unwrap()).unwrap();
    assert!(raw_off.get("reasoning_budget_tokens").is_none());

    let _ = fs::remove_file(&tmp);
}

#[test]
fn sandbox_rejects_config_outside_profile_roots() {
    let tmp = std::env::temp_dir().join(format!(
        "minus_strata_sb_{}_{}.json",
        std::process::id(),
        minus_core::now_ms()
    ));
    fs::write(&tmp, r#"{"model_name":"outside"}"#).unwrap();
    let res = validate_strata_profile_path_in_dirs(&tmp, &allowed_strata_profile_roots());
    assert!(res.is_err(), "izinli Strata profil dizini dışındaki JSON reddedilmeli");
    let _ = fs::remove_file(&tmp);
}

#[test]
fn adopt_strata_model_profile_validates_port_and_sanitizes_args() {
    let tmp_dir = std::env::temp_dir().join(format!("minus_adopt_test_{}", std::process::id()));
    let _ = fs::create_dir_all(&tmp_dir);

    // Geçersiz portlar reddedilmeli
    let bad_port = adopt_strata_model_profile(&json!({
        "path": tmp_dir.to_string_lossy(),
        "port": 80
    }));
    assert_eq!(bad_port["ok"], json!(false));

    // Leading '-' ile argüman enjeksiyonu reddedilmeli
    let bad_flag = adopt_strata_model_profile(&json!({
        "path": "-evil-flag"
    }));
    assert_eq!(bad_flag["ok"], json!(false));

    // Kontrol karakteri içeren argüman reddedilmeli
    let bad_ctrl = sanitize_cli_arg("model\n--inject", "model");
    assert!(bad_ctrl.is_err());

    let _ = fs::remove_dir_all(&tmp_dir);
}

#[test]
fn canonicalize_script_in_dir_rejects_traversal_and_missing_files() {
    let dir = std::env::temp_dir().join(format!("minus_canon_test_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let ok_file = dir.join("strata.py");
    fs::write(&ok_file, "print('ok')").unwrap();
    assert!(canonicalize_script_in_dir(&dir, "strata.py").is_ok());
    assert!(canonicalize_script_in_dir(&dir, "../strata.py").is_err());
    assert!(canonicalize_script_in_dir(&dir, "missing.py").is_err());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn read_api_key_handles_utf8_bom() {
    let tmp = std::env::temp_dir().join(format!("minus_bom_apikey_{}.json", std::process::id()));
    let with_bom = format!("\u{FEFF}{}", json!({ "api_key": "sk-strata-bom-test" }));
    fs::write(&tmp, with_bom).unwrap();
    assert_eq!(read_api_key_from_file(&tmp).as_deref(), Some("sk-strata-bom-test"));
    let _ = fs::remove_file(&tmp);
}

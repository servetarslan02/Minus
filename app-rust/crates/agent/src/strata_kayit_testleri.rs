//! Kayıt sınamaları: değişmeyen ayar profile dokunmaz, değişen ayar motora ulaşır. İlk sekizi bağımsız denetimden geldi.
use crate::{parse_strata_native_config_summary, update_strata_native_config};
use serde_json::{json, Value};
use std::{fs, path::{Path, PathBuf}};

fn profile(name: &str, extra: Value) -> PathBuf {
    let path = std::env::temp_dir().join(format!("minus_denetim_{name}_{}.json", std::process::id()));
    let args = json!(["--native", "m.gguf", "--expert-cache", "auto", "--prefill", "4096", "--max-context", "65536", "--kv", "int8", "--vram-reserve-mib", "512", "--spec", "2", "--vision"]);
    let mut cfg = json!({ "arch": "qwen4exp_q4_lite", "model_name": "Qwen4-35B-A3B-UD-IQ3_XXS", "port": 18500, "args": args, "args_written": args,
        "drafting": "off", "qwen4_mtp": "mtp", "qwen4_mtp_mode": "auto", "qwen4_mtp_spec": 3, "vision": { "mmproj": "mmproj.gguf", "max_tokens": 300 } });
    for (k, v) in extra.as_object().unwrap() { cfg[k] = v.clone(); }
    fs::write(&path, cfg.to_string()).unwrap();
    path
}
fn file(p: &Path) -> Value { serde_json::from_str(&fs::read_to_string(p).unwrap()).unwrap() }
/// useStudioCore.js'in kurduğu form: bütün alanlar gider.
fn form(p: &Path, changes: Value) -> Value {
    let s = parse_strata_native_config_summary(p).unwrap();
    let mut f = json!({ "ctx-size": s["max_context"], "reasoning-effort": s["effort"] });
    for (key, from) in [("strata_kv","kv"),("strata_kv_grow","kv_grow"),("strata_kv_resident","kv_resident"),("strata_prompt_cache_spread","prompt_cache_spread"),
        ("strata_vram_elastic","vram_elastic"),("strata_mtp_mode","mtp_mode"),("strata_drafting","drafting"),("strata_batch_mtp","batch_mtp"),("strata_parallel","parallel"),
        ("strata_reasoning_budget_tokens","reasoning_budget_tokens"),("strata_fit_max_tokens","fit_max_tokens"),("strata_effort_position","effort_position"),
        ("strata_anthropic_thinking","anthropic_thinking"),("strata_idle_unload_s","idle_unload_s"),("strata_lazy_load","lazy_load"),("strata_engine_silence_s","engine_silence_s"),
        ("strata_api_monitor","api_monitor"),("strata_aliases","aliases"),("strata_vision_tokens","vision_tokens"),("strata_vision_min_tokens","vision_min_tokens"),
        ("strata_expert_cache","expert_cache"),("strata_vram_reserve","vram_reserve_mib"),("strata_prefill","prefill"),("strata_spec","spec"),("strata_spec_min_p","spec_min_p"),
        ("strata_resource_profile","resource_profile"),("strata_vision","vision"),("strata_ram_keep_gib","ram_keep_gib")] { f[key] = s[from].clone(); }
    for (k, v) in changes.as_object().unwrap() { f[k] = v.clone(); }
    f
}
fn save(p: &Path, changes: Value) -> Value { update_strata_native_config(p, &form(p, changes)).unwrap() }

/// Strata 0.2.48 server.py:14990: Qwen4'te anahtar yoksa "recover" geçerlidir; kapatmak için açıkça false yazılmalı.
#[test]
fn a1_dongu_kurtarma_kapali_gercekten_kapatir() {
    let p = profile("dongu", json!({}));
    assert_eq!(parse_strata_native_config_summary(&p).unwrap()["advanced"]["loop_recovery"], "recover", "motor anahtar yokken recover kullanıyor, ekran off diyor");
}
#[test]
fn a1b_dongu_kapali_yazilir() {
    let p = profile("dongu2", json!({ "reasoning_loop_recovery": "stop" }));
    save(&p, json!({ "strata_loop_recovery": "off" }));
    assert!(file(&p).get("reasoning_loop_recovery").is_some_and(|v| v == false), "anahtar silindi: Strata Qwen4'te recover'a döner: {:?}", file(&p).get("reasoning_loop_recovery"));
}
/// qwen4_family.raised_default_vram_reserve: 512 elle sabitlenmemişse karta göre 640-1280'e çıkar.
#[test]
fn a2_degismeyen_ekran_karti_payi_sabitlenmez() {
    let p = profile("pay", json!({}));
    save(&p, json!({ "temp": "0.4" }));
    assert!(!file(&p)["user_args"].to_string().contains("--vram-reserve-mib"), "{}", file(&p)["user_args"]);
}
#[test]
fn a3_ilk_kayitta_yalniz_sicaklik_yeniden_baslatma_istemez() {
    let p = profile("ilk", json!({}));
    assert_eq!(save(&p, json!({ "temp": "0.4" }))["needs_restart"], false);
}
/// Yanıttaki restart_required yalnızca bu kayda bakıyor: bekleyen değişiklik ikinci kayıtta unutuluyor.
#[test]
fn a4_bekleyen_yeniden_baslatma_ikinci_kayitta_unutulmaz() {
    let p = profile("bekleyen", json!({}));
    save(&p, json!({}));
    assert_eq!(save(&p, json!({ "ctx-size": "32768" }))["needs_restart"], true);
    assert_eq!(save(&p, json!({ "temp": "0.2" }))["needs_restart"], true, "motor hâlâ eski bağlamla çalışıyor");
}
/// Strata image_token_budget'i max_tokens'tan önce okur (server.py:4852).
#[test]
fn a5_gorsel_ayrintisi_yeni_anahtarla_da_gecerli() {
    let p = profile("gorsel", json!({ "vision": { "mmproj": "m.gguf", "image_token_budget": 1500 } }));
    assert_eq!(parse_strata_native_config_summary(&p).unwrap()["vision_tokens"], "1500");
    save(&p, json!({ "strata_vision_tokens": "2048" }));
    let v = file(&p)["vision"].clone();
    assert!(v.get("image_token_budget").is_none_or(|n| n == 2048), "{v}");
}
#[test]
fn a6_buyuk_harfli_deger_ya_reddedilir_ya_kucuk_yazilir() {
    let p = profile("harf", json!({}));
    let r = update_strata_native_config(&p, &json!({ "strata_kv": "K8V4", "strata_expert_cache": "AUTO" }));
    let args = file(&p)["args"].to_string();
    assert!(r.is_err() || (!args.contains("K8V4") && !args.contains("AUTO")), "{args}");
}
/// İki istek aynı anda farklı ayarı değiştirirse ikisi de kalmalı.
#[test]
fn a7_ayni_anda_iki_kayit() {
    let mut lost = 0;
    for i in 0..20 {
        let p = profile(&format!("yaris{i}"), json!({}));
        let (a, b) = (p.clone(), p.clone());
        let t1 = std::thread::spawn(move || update_strata_native_config(&a, &json!({ "strata_idle_unload_s": "900" })).is_ok());
        let t2 = std::thread::spawn(move || update_strata_native_config(&b, &json!({ "strata_engine_silence_s": "77" })).is_ok());
        let ok = t1.join().unwrap() & t2.join().unwrap();
        let f = file(&p);
        if ok && !(f["idle_unload_s"] == 900 && f["engine_silence_s"] == 77) { lost += 1; }
        let _ = fs::remove_file(&p);
    }
    assert_eq!(lost, 0, "20 denemede iki kayıt da 'oldu' dedi ama biri kayboldu");
}
/// Değişmeden kaydetmek motora giden bayrakları değiştirmez.
#[test]
fn a8_degismeden_kaydet_motoru_degistirmez() {
    let p = profile("ayni", json!({}));
    let before = { let mut a: Vec<String> = super::groups(Some(&Value::Array(super::effective_args(&file(&p))))).iter().map(|g| json!(g).to_string()).collect(); a.sort(); a };
    save(&p, json!({}));
    let after = { let mut a: Vec<String> = super::groups(Some(&Value::Array(super::effective_args(&file(&p))))).iter().map(|g| json!(g).to_string()).collect(); a.sort(); a };
    assert_eq!(before, after);
}
/// Strata'nın gerçek başlatıcısına verilecek profiller; yalnızca `MINUS_PROFIL_CIKTI` klasörü verilince yazar.
#[test]
fn z_profilleri_yaz() {
    let Ok(dir) = std::env::var("MINUS_PROFIL_CIKTI") else { return };
    let _ = fs::create_dir_all(&dir);
    let dump = |n: &str, steps: &[Value], full: bool| {
        let p = profile(n, json!({}));
        for s in steps { if full { save(&p, s.clone()); } else { update_strata_native_config(&p, s).unwrap(); } }
        fs::write(format!("{dir}\\{n}.json"), file(&p).to_string()).unwrap();
    };
    dump("0-dokunulmamis", &[], true);
    dump("1-degismeden", &[json!({})], true);
    dump("2-adim0-ekran", &[json!({ "strata_spec": "0" })], true);
    dump("3-adim0-tek-alan", &[json!({ "strata_spec": "0" })], false);
    dump("4-adim1-ekran", &[json!({ "strata_spec": "1" })], true);
    dump("5-tahmin-kapali-ekran", &[json!({ "strata_drafting": "off" })], true);
    dump("6-tahmin-kapali-tek", &[json!({ "strata_drafting": "off" })], false);
    dump("7-adim0-sonra-auto", &[json!({ "strata_spec": "0" }), json!({ "strata_drafting": "auto" })], true);
    dump("8-esik-0.7", &[json!({ "strata_spec_min_p": "0.7" })], true);
    dump("9-sabit-bolum", &[json!({ "strata_kv_resident": "30000" })], true);
    dump("10-coklu", &[json!({ "strata_parallel": "4", "strata_batch_mtp": true })], true);
}

fn engine_args(p: &Path) -> String {
    super::effective_args(&file(p)).iter().filter_map(|a| a.as_str().map(str::to_string)).collect::<Vec<_>>().join(" ") + " "
}
/// generate.cpp: `--spec` 2'den küçük ya da 8'den büyükse motor açılmadan çıkar.
#[test]
fn adim_sayisi_motorun_kabul_ettigi_aralikta_kalir() {
    for arch in ["qwen4exp_q4_lite", "strata"] {
        for (chosen, flag, shown) in [("0", "2", "0"), ("1", "2", "2"), ("4", "4", "4"), ("8", "8", "8")] {
            let p = profile(&format!("adim{arch}{chosen}"), json!({ "arch": arch }));
            save(&p, json!({ "strata_spec": chosen }));
            assert!(engine_args(&p).contains(&format!("--spec {flag} ")), "{arch} {chosen}: {}", engine_args(&p));
            assert_eq!(parse_strata_native_config_summary(&p).unwrap()["spec"], shown, "{arch} {chosen}");
            assert_eq!(file(&p)["mtp"] == false, chosen == "0", "{arch} {chosen}");
        }
        let p = profile(&format!("adim{arch}9"), json!({ "arch": arch }));
        assert!(update_strata_native_config(&p, &json!({ "strata_spec": "9" })).is_err());
    }
}
#[test]
fn kapatilan_tahmin_ekranin_her_ayariyla_geri_acilir() {
    for back in [json!({ "strata_mtp_mode": "on" }), json!({ "strata_drafting": "auto" }), json!({ "strata_spec": "3" }), json!({ "strata_mtp_mode": "auto", "strata_spec": "3" })] {
        for off in [json!({ "strata_spec": "0" }), json!({ "strata_drafting": "off" }), json!({ "strata_mtp_mode": "off" })] {
            let p = profile("geri", json!({}));
            save(&p, off.clone());
            assert_eq!(file(&p)["mtp"], false, "{off}");
            save(&p, back.clone());
            assert_ne!(file(&p)["mtp"], false, "{off} sonra {back}");
            assert_eq!(parse_strata_native_config_summary(&p).unwrap()["spec"], "3");
            assert!(!file(&p)["user_args"].to_string().contains("--spec\""), "değişmeyen sayı sabitlenmez: {off} sonra {back}");
        }
    }
}
/// Eski sürümlerin bıraktığı, motoru açtırmayan ya da Strata'nın seçimini kilitleyen değerler açılışta düzelir.
#[test]
fn eski_surumun_biraktigi_degerler_acilista_duzelir() {
    let p = profile("eskiler", json!({ "qwen4_mtp_spec": 0, "user_args": ["--vram-reserve-mib", "512", "--spec", "1", "--prompt-cache", "12"] }));
    crate::strata_mgr::align_strata_profile(&p).unwrap();
    assert_eq!(file(&p)["user_args"], json!(["--spec", "2", "--prompt-cache", "12"]));
    assert!(file(&p).get("qwen4_mtp_spec").is_none());
    save(&p, json!({ "strata_vram_reserve": "700" }));
    save(&p, json!({ "strata_vram_reserve": "512" }));
    crate::strata_mgr::align_strata_profile(&p).unwrap();
    assert!(engine_args(&p).contains("--vram-reserve-mib 512 ") && file(&p)["user_args"].to_string().contains("512"), "kişinin seçtiği 512 kalır");
}
/// qwen4_kind._with_a2_prefill_default: sabitlenmemiş 4096, 12 GB ve üstü kartta auto olur.
#[test]
fn secilen_okuma_parcasi_motorda_degismez() {
    let p = profile("okuma", json!({}));
    save(&p, json!({ "strata_prefill": "auto" }));
    save(&p, json!({ "strata_prefill": "4096" }));
    assert_eq!(super::pinned_value(&file(&p), "--prefill").as_deref(), Some("4096"));
}
#[test]
fn sohbet_bellegi_bicimi_modelin_motoruna_gore_denetlenir() {
    let qwen = profile("bicimq", json!({}));
    let glimmer = profile("bicimg", json!({ "arch": "muse-glimmer", "args": ["--model", "m.gguf"], "args_written": ["--model", "m.gguf"] }));
    for (p, good, bad) in [(&qwen, "q4_0", "nvfp4"), (&glimmer, "nvfp4", "int8")] {
        assert!(update_strata_native_config(p, &json!({ "strata_kv": good })).is_ok(), "{good}");
        assert!(update_strata_native_config(p, &json!({ "strata_kv": bad })).is_err(), "{bad}");
    }
}
#[test]
fn glimmer_degismeden_kaydedince_ona_ait_olmayan_bayrak_almaz() {
    let args = json!(["--model", "m.gguf", "--ctx", "32768"]);
    let p = profile("glimmer", json!({ "arch": "muse-glimmer", "args": args, "args_written": args }));
    save(&p, json!({ "temp": "0.4" }));
    assert_eq!((&file(&p)["args"], file(&p).get("user_args")), (&args, None));
}
/// Model açıkken durum sorgusu etkin profilin özetini çıkarır; özet de etkin profili sorar. İkisi birbirini kilitlememeli.
#[test]
fn model_acikken_durum_sorgusu_kilitlenmez_ve_bekleyen_degisikligi_gosterir() {
    use crate::strata_mgr::{get_active_strata_info, remember_engine_profile, set_active_strata_config};
    use std::{collections::HashMap, sync::{mpsc, Mutex}, time::Duration};
    let engine = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let mut paths = minus_core::AppPaths::from_env();
    paths.strata_port = engine.local_addr().unwrap().port();
    let state = crate::AppState {
        paths,
        http: reqwest::Client::new(),
        metrics_lock: Mutex::new(()),
        supervisor: minus_core::ProcessSupervisor::new(),
        active_streams: Mutex::new(HashMap::new()),
        live_metrics: Mutex::new(crate::LiveMetrics::default()),
    };
    let p = profile("etkin", json!({}));
    remember_engine_profile(&p);
    set_active_strata_config(Some(p.clone()));
    let (done, answer) = mpsc::channel();
    std::thread::spawn(move || done.send(get_active_strata_info(&state)));
    let info = answer.recv_timeout(Duration::from_secs(10)).expect("durum sorgusu kilitlendi").unwrap();
    assert_eq!(info["config_path"], p.to_string_lossy().as_ref());
    let pending = || parse_strata_native_config_summary(&p).unwrap()["restart_pending"].clone();
    assert_eq!(pending(), false);
    save(&p, json!({ "ctx-size": "32768" }));
    assert_eq!(pending(), true);
    save(&p, json!({ "ctx-size": "65536" }));
    assert_eq!(pending(), false, "eski değere dönünce beklenen bir şey kalmaz");
    set_active_strata_config(None);
}

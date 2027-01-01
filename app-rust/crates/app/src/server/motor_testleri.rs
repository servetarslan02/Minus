//! Model ayarlarını kaydetme ve motor değiştirme. Gerçek motor gerekmez.

use super::*;

async fn configure(state: Arc<AppState>, body: Value) -> Value {
    let response = models_cfg::api_models_configure(State(state), Json(body)).await;
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 20).await.unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

#[tokio::test]
async fn saving_one_model_keeps_the_others_in_an_ansi_ini() {
    let (state, root) = make_test_state("ini_ansi");
    let ini = &state.paths.modeller_ini;
    fs::write(ini, encoding_rs::WINDOWS_1254.encode("; güncel\r\n[eski]\r\nmodel = C:\\Modellerim\\ışık.gguf\r\n").0).unwrap();
    let saved = configure(state.clone(), json!({ "id": "yeni", "ctx-size": "4096", "activate": false })).await;
    assert_eq!(saved["ok"], true, "{saved}");
    let sections = minus_core::parse_ini_sections(&fs::read_to_string(ini).unwrap());
    assert_eq!(sections["eski"]["model"], "C:\\Modellerim\\ışık.gguf");
    assert_eq!(sections["yeni"]["ctx-size"], "4096");
    let _ = fs::remove_dir_all(root);
}

#[tokio::test]
async fn a_rejected_request_leaves_the_cloud_model_on() {
    let (state, root) = make_test_state("bulut_acik");
    minus_agent::cloud::mutate_cloud_providers(&state.paths.data_dir, |list| {
        (list[0].active, list[0].enabled, list[0].api_key) = (true, true, "anahtar".into());
        Ok(())
    })
    .unwrap();
    let refused = configure(state.clone(), json!({ "id": "m", "path": root.join("yok.gguf").to_string_lossy(), "activate": true })).await;
    assert_eq!(refused["ok"], false, "{refused}");
    assert!(minus_agent::cloud::get_active_cloud_provider(&state.paths.data_dir).is_some(), "geçersiz istek sohbeti modelsiz bırakmaz");
    let _ = fs::remove_dir_all(root);
}

#[cfg(windows)]
#[tokio::test]
async fn opening_a_llama_model_frees_strata() {
    let (state, root) = make_test_state("motor_degis");
    let sleeper = std::process::Command::new("cmd").args(["/C", "ping -n 30 127.0.0.1 > nul"]).spawn().unwrap();
    state.supervisor.register_child("strata-server", sleeper, true);
    let loading = root.join("profil.json");
    fs::write(&loading, "{}").unwrap();
    configure(state.clone(), json!({ "id": "llama-modeli", "ctx-size": "4096", "activate": true })).await;
    assert!(!minus_agent::strata_mgr::is_strata_managed_by_minus(&state), "iki motor birden VRAM'de kalmaz");
    let _ = fs::remove_dir_all(root);
}

use super::{
    release_highlights, replace_ini, update_model_in_yaml,
    validate_numeric_model_param,
};

#[test]
fn replacing_the_ini_keeps_the_previous_version() {
    let dir = std::env::temp_dir().join(format!("minus_models_cfg_test_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let ini = dir.join("modeller.ini");
    replace_ini(&ini, b"[a]\nmodel = old.gguf\n").unwrap();
    replace_ini(&ini, b"[a]\nmodel = new.gguf\n").unwrap();
    assert_eq!(std::fs::read_to_string(&ini).unwrap(), "[a]\nmodel = new.gguf\n");
    assert_eq!(std::fs::read_to_string(dir.join("modeller.ini.bak")).unwrap(), "[a]\nmodel = old.gguf\n");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn update_model_in_yaml_sanitizes_newlines_and_returns_result() {
    let dir = std::env::temp_dir().join(format!("minus_yaml_test_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let yaml = dir.join("qwen.yaml");
    std::fs::write(&yaml, "models:\n  m1:\n    max_tokens: 100\nagents:\n  a1:\n    model: old\n").unwrap();
    update_model_in_yaml(
        &yaml,
        "m1\r\nevil: true",
        true,
        Some("2048\nevil: 1"),
        None,
        None,
        None,
        None,
        None,
    )
    .unwrap();
    let out = std::fs::read_to_string(&yaml).unwrap();
    assert!(!out.contains("\nevil:"));
    // Ad tırnaklanır; tırnaksız yazılınca dosya YAML olmaktan çıkıyor, bütün ayarlar varsayılana dönüyordu.
    let saved = minus_core::ModelConfig::parse(&out).unwrap();
    assert_eq!(saved.active_model(), "m1evil: true");
    assert_eq!(saved.max_tokens("m1"), Some(100), "başka modelin ayarı değişmez");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn model_settings_reach_the_right_model_and_are_never_dropped() {
    let yaml = std::env::temp_dir().join(format!("minus_yaml_hedef_{}.yaml", std::process::id()));
    let save = |raw: &str, model: &str, activate: bool| {
        std::fs::write(&yaml, raw).unwrap();
        update_model_in_yaml(&yaml, model, activate, Some("9000"), None, Some("0.2"), None, None, Some("off")).unwrap();
        let out = std::fs::read_to_string(&yaml).unwrap();
        (minus_core::ModelConfig::parse(&out).unwrap(), out)
    };
    // Sonraki modelin başlığında yorum ya da tırnak varken onun ayarları değişmemeli.
    let raw = "models:\n  bir:\n    max_tokens: 1\n    temperature: 1\n  iki: # not\n    max_tokens: 2\n    temperature: 1\n  \"uc#v2\":\n    max_tokens: 3\nagents:\n  ana:\n    model: bir\n";
    let (cfg, out) = save(raw, "bir", false);
    assert_eq!((cfg.max_tokens("bir"), cfg.max_tokens("iki"), cfg.max_tokens("uc#v2")), (Some(9000), Some(2), Some(3)), "{out}");
    assert!(out.contains("  iki: # not\n    max_tokens: 2\n    temperature: 1\n"), "{out}");
    let (cfg, _) = save(raw, "uc#v2", true);
    assert_eq!((cfg.max_tokens("bir"), cfg.max_tokens("uc#v2"), cfg.active_model()), (Some(1), Some(9000), "uc#v2"));

    // Dosyada hiç olmayan model, alan, ajan modeli ve dosyanın kendisi.
    let (cfg, _) = save(raw, "strata-Yeni Model", true);
    assert_eq!((cfg.max_tokens("strata-Yeni Model"), cfg.active_model(), cfg.max_tokens("bir")), (Some(9000), "strata-Yeni Model", Some(1)));
    let (cfg, _) = save("models:\r\n    a:\r\n        provider: yerel\r\nagents:\r\n    x:\r\n        max_iterations: 9\r\n", "a", true);
    assert_eq!((cfg.max_tokens("a"), cfg.provider("a"), cfg.active_model(), cfg.active_agent()), (Some(9000), Some("yerel"), "a", "x"));
    let (cfg, _) = save("", "a", true);
    assert_eq!((cfg.max_tokens("a"), cfg.active_model()), (Some(9000), "a"));
    std::fs::remove_file(&yaml).unwrap();
    update_model_in_yaml(&yaml, "a", true, None, None, None, None, None, None).unwrap();
    assert_eq!(minus_core::ModelConfig::load(&yaml).active_model(), "a");
    std::fs::write(&yaml, "models: {a: {max_tokens: 1}}\n").unwrap();
    assert!(update_model_in_yaml(&yaml, "a", false, Some("5"), None, None, None, None, None).is_err(), "kaydedilemeyen ayar başarı sayılmaz");
    let _ = std::fs::remove_file(&yaml);
}

#[tokio::test]
async fn llama_reads_the_changed_settings_before_it_loads_a_model() {
    use super::*;
    let (base, dir) = crate::server::tests::make_test_state("llama_ayar");
    let calls: Arc<Mutex<Vec<String>>> = Arc::default();
    let (list, load) = (calls.clone(), calls.clone());
    let app = Router::new()
        .route("/models", get(move |uri: axum::http::Uri| { list.lock().unwrap().push(uri.to_string()); async { r#"{"data":[]}"# } }))
        .route("/models/load", post(move || { load.lock().unwrap().push("yükle".into()); async { "{}" } }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut paths = base.paths.clone();
    paths.llama_port = listener.local_addr().unwrap().port();
    let server = tokio::spawn(async move { let _ = axum::serve(listener, app).await; });
    let state = Arc::new(AppState {
        paths,
        http: Client::new(),
        metrics_lock: Mutex::new(()),
        supervisor: ProcessSupervisor::new(),
        active_streams: Mutex::new(HashMap::new()),
        live_metrics: Mutex::new(LiveMetrics::default()),
    });
    let save = |body: Value| api_models_configure(State(state.clone()), Json(body));
    assert_eq!(save(json!({ "id": "yerel", "ctx-size": "16384", "activate": true })).await.status(), StatusCode::OK);
    assert_eq!(*calls.lock().unwrap(), ["/models?reload=1", "yükle", "/models"]);
    // Motorun tanımadığı değer hiçbir dosyaya yazılmaz.
    let ini = fs::read_to_string(&state.paths.modeller_ini).unwrap();
    assert_eq!(save(json!({ "id": "yerel", "ctx-size": "8192", "strata_prefill": "abc" })).await.status(), StatusCode::BAD_REQUEST);
    assert_eq!(fs::read_to_string(&state.paths.modeller_ini).unwrap(), ini);
    server.abort();
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn validate_numeric_model_param_enforces_bounds() {
    assert!(validate_numeric_model_param("ctx-size", "4096").is_ok());
    assert!(validate_numeric_model_param("ctx-size", "auto").is_ok());
    assert!(validate_numeric_model_param("ctx-size", "16").is_err());
    assert!(validate_numeric_model_param("n-gpu-layers", "auto").is_ok());
    assert!(validate_numeric_model_param("n-gpu-layers", "all").is_ok());
    assert!(validate_numeric_model_param("n-gpu-layers", "-1").is_ok());
    assert!(validate_numeric_model_param("n-gpu-layers", "99").is_ok());
    assert!(validate_numeric_model_param("n-gpu-layers", "bogus").is_err());
    assert!(validate_numeric_model_param("top-p", "1.5").is_err());
    assert!(validate_numeric_model_param("top-p", "NaN").is_err());
    assert!(validate_numeric_model_param("parallel", "0").is_err());
    assert!(validate_numeric_model_param("parallel", "100").is_err());
}

#[test]
fn release_highlights_keep_the_items_that_matter() {
    let body = "# Strata 0.2.48\n<h3 align=\"center\">Run powerful AI on your own computer.</h3>\n\nStrata **0.2.48** is a massive release\n\
            ## What's New\n- **Native Apple GPU Vision (`26x`) (`#12663`, `#11388`):**\n  - alt madde\n\
            * Fixed `strata update` on [Windows](https://example.com/w)\n- https://example.com/bare\n\
            - **Tool-call grammar:** uzun açıklama\n- **Faster** cache\n- **Speedup for Qwen4-35B-A3B:** x\n- son madde\n";
    let out = release_highlights(body, &["Qwen4-35B-A3B".to_string()]);
    assert_eq!(out, ["Speedup for Qwen4-35B-A3B", "Native Apple GPU Vision (26x)", "Fixed strata update on Windows", "Tool-call grammar"]);
    assert_eq!(release_highlights(body, &[])[3], "Faster cache");
    assert!(release_highlights("<p align=\"center\"><img src=\"x\"></p>\ndüz yazı", &[]).is_empty());
    let long = release_highlights(&format!("- {}", "ş".repeat(200)), &[]);
    assert_eq!(long[0].chars().count(), 161);
}

#[test]
fn validate_model_path_allows_strata_dir_and_rejects_mmproj_dir() {
    let root = std::env::temp_dir().join(format!(
        "minus_model_path_test_{}",
        std::process::id()
    ));
    let model_dir = root.join("qwen4-35b-strata");
    std::fs::create_dir_all(&model_dir).unwrap();
    let gguf = model_dir.join("model.gguf");
    std::fs::write(&gguf, b"gguf").unwrap();
    let bad = model_dir.join("bad.exe");
    std::fs::write(&bad, b"exe").unwrap();
    let canon_root = std::fs::canonicalize(&root).unwrap();

    assert!(super::validate_model_path_with_roots(
        model_dir.to_str().unwrap(),
        std::slice::from_ref(&canon_root),
        true
    )
    .is_ok());
    assert!(super::validate_model_path_with_roots(
        model_dir.to_str().unwrap(),
        std::slice::from_ref(&canon_root),
        false
    )
    .is_err());
    assert!(super::validate_model_path_with_roots(
        gguf.to_str().unwrap(),
        std::slice::from_ref(&canon_root),
        false
    )
    .is_ok());
    assert!(super::validate_model_path_with_roots(
        bad.to_str().unwrap(),
        &[canon_root],
        false
    )
    .is_err());

    let _ = std::fs::remove_dir_all(&root);
}

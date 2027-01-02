use super::*;

#[test]
fn a_wrapped_sculta_call_is_opened() {
    for args in [
        json!({ "tool": "eval", "args": { "code": "x" } }),
        json!({ "tool": "call_sculta", "args": { "tool": "eval", "args": { "code": "x" } } }),
        json!({ "tool": "call_sculta", "args": { "code": "x", "tool": "eval" } }),
        json!({ "server": "call_sculta", "code": "x", "_task_id": 1 }),
    ] {
        assert_eq!(super::sculta_call(&args), ("eval".to_string(), json!({ "code": "x" })), "{args}");
    }
}

#[test]
fn create_skill_preserves_major_version_and_reports_frontmatter_version() {
    let tmp = std::env::temp_dir().join(format!("minus_m13_create_{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(tmp.join("data").join("beceriler")).unwrap();
    let mut paths = AppPaths::from_env();
    paths.root = tmp.clone();
    paths.data_dir = tmp.join("data");
    paths.skills_dir = tmp.join("data").join("beceriler");
    paths.arac_index_db = tmp.join("data").join("arac-index.db");
    let state = AppState {
        paths,
        http: Client::new(),
        metrics_lock: Mutex::new(()),
        supervisor: ProcessSupervisor::new(),
        active_streams: Mutex::new(HashMap::new()),
        live_metrics: Mutex::new(LiveMetrics::default()),
    };

    // Mevcut 2.3 becerisi güncellendiğinde 2.4 olmalı (1.4'e düşmemeli)
    fs::create_dir_all(state.paths.skills_dir.join("ileri-rust")).unwrap();
    fs::write(
        state.paths.skills_dir.join("ileri-rust").join("SKILL.md"),
        "---\nname: ileri-rust\ndescription: \"Eski\"\nmetadata:\n  version: \"2.3\"\n---\n# Eski\n",
    )
    .unwrap();

    let out1 = execute_agent_tool(
        &state,
        "create_skill",
        &json!({"name": "İleri Rust", "description": "Güncel rehber", "content": "# Güncel"}),
    );
    let v1: Value = serde_json::from_str(&out1.stdout).expect("create_skill JSON dönmeli");
    assert_eq!(v1["ok"], json!(true));
    assert_eq!(v1["skill"], json!("ileri-rust"));
    assert_eq!(v1["version"], json!("2.4"), "Ana sürüm 2 korunmalı");

    // Açık frontmatter ile gelen sürüm yanıt JSON'u ile uyumlu olmalı
    let custom_md = "---\nname: ileri-rust\ndescription: \"Özel\"\nmetadata:\n  version: \"3.1\"\n---\n# Özel\n";
    let out2 = execute_agent_tool(
        &state,
        "create_skill",
        &json!({"name": "ileri-rust", "content": custom_md}),
    );
    let v2: Value = serde_json::from_str(&out2.stdout).expect("create_skill JSON dönmeli");
    assert_eq!(v2["version"], json!("3.1"), "Frontmatter sürümü doğru raporlanmalı");

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn open_browser_target_blocks_ssrf_protected_paths_and_dangerous_schemes() {
    let root = std::env::temp_dir().join(format!("minus_open_br_root_{}", std::process::id()));
    let outside = std::env::temp_dir().join(format!("minus_open_br_out_{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let _ = fs::remove_dir_all(&outside);
    fs::create_dir_all(&root).unwrap();
    fs::create_dir_all(&outside).unwrap();
    let ok_pdf = root.join("rapor.pdf");
    let out_pdf = outside.join("disari.pdf");
    fs::write(&ok_pdf, b"%PDF-1.4").unwrap();
    fs::write(&out_pdf, b"%PDF-1.4").unwrap();

    assert!(validate_open_browser_target("", 8765, &root).is_err());
    assert!(validate_open_browser_target("javascript:alert(1)", 8765, &root).is_err());
    assert!(validate_open_browser_target("http://127.0.0.1:8765/api/status", 8765, &root).is_err());
    assert!(validate_open_browser_target("http://169.254.169.254/latest/meta-data", 8765, &root).is_err());
    assert!(validate_open_browser_target("http://10.0.0.1/", 8765, &root).is_err());
    assert!(validate_open_browser_target("https://example.com/\"&calc", 8765, &root).is_err());
    assert!(validate_open_browser_target("https://example.com/a|b", 8765, &root).is_err());
    assert!(validate_open_browser_target(r"C:\Windows\System32\calc.exe", 8765, &root).is_err());
    assert!(validate_open_browser_target(r"C:\Users\serve\Minus\data\auth.json", 8765, &root).is_err());
    assert!(validate_open_browser_target(&out_pdf.to_string_lossy(), 8765, &root).is_err(), "Workspace dışı PDF engellenmeli");
    assert!(validate_open_browser_target(&ok_pdf.to_string_lossy(), 8765, &root).is_ok(), "Workspace içi PDF izinli olmalı");
    let page = root.join("sayfa.html");
    fs::write(&page, "<p>a</p>").unwrap();
    assert!(validate_open_browser_target(&page.to_string_lossy(), 8765, &root).unwrap().contains("media_viewer="));
    assert!(validate_open_browser_target("https://example.com/?a=1&b=2", 8765, &root).is_ok());

    let _ = fs::remove_dir_all(&root);
    let _ = fs::remove_dir_all(&outside);
}

#[test]
fn ps_cwd_utf8_streaming_and_current_thread_runtime_helper() {
    assert!(validate_ps_cwd(Path::new(r"C:\Windows\System32")).is_err());
    let ok_dir = std::env::temp_dir();
    assert!(validate_ps_cwd(&ok_dir).is_ok());

    let s = "Türkçe şğüöçı çıktı";
    let mut pending = Vec::new();
    let mut out = String::new();
    for ch in s.as_bytes().chunks(3) {
        out.push_str(&decode_ps_utf8_streaming(&mut pending, ch, false));
    }
    out.push_str(&decode_ps_utf8_streaming(&mut pending, &[], true));
    assert_eq!(out, s);
}

#[test]
fn file_cmdlets_get_a_hint_and_real_shell_pipelines_do_not() {
    assert!(native_file_tool_hint(r#"Get-Content "app-rust\crates\app\src\server\status.rs""#).is_some());
    assert!(native_file_tool_hint(r#"Select-String -Path "app-rust\crates\app\src\server" -Pattern "foo""#).is_some());
    assert!(native_file_tool_hint(r#"$f="$env:TEMP\minus\denetim_raporu.txt"; Get-Content $f | Select-Object -First 20"#).is_some());
    assert!(native_file_tool_hint(r#"$f="a.txt"; $m=Select-String -Path $f -Pattern "x""#).is_some());
    assert!(native_file_tool_hint(r#"Get-ChildItem app-rust\crates"#).is_some());
    assert!(native_file_tool_hint(r#"cat src\main.rs"#).is_some());
    assert!(native_file_tool_hint(r#"grep -n "foo" src\main.rs"#).is_some());

    // Gerçek derleme/test/git/sistem komutlarına öneri eklenmez
    assert!(native_file_tool_hint(r#"cargo test 2>&1 | Select-String "FAILED""#).is_none());
    assert!(native_file_tool_hint(r#"git status"#).is_none());
    assert!(native_file_tool_hint(r#"Write-Output 'CORE_PS_OK_İÖÜ'"#).is_none());
    assert!(native_file_tool_hint(r#"netstat -ano | Select-String "LISTENING""#).is_none());
    assert!(native_file_tool_hint(r#"npm run build"#).is_none());
    assert!(native_file_tool_hint("Get-ChildItem Env:").is_none());
    assert!(native_file_tool_hint("Get-ChildItem src -Recurse | Measure-Object -Sum Length").is_none());
    assert!(native_file_tool_hint("Write-Output 'x'; Get-Content a.txt").is_some());
}

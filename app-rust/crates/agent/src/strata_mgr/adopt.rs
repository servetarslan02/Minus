//! Bulunan model klasörünü Strata profili olarak benimser.

use super::*;

/// Strata'nın kendi içerik tabanlı başlık tarayıcısı (`strata_control.model_scan.scan`) ile
/// verilen klasör veya tekil model dosyasını salt-okunur tarar (GGUF/safetensors/.strata başlıkları).
/// Dosya rollerini (`model`, `shard1`, `shard2`, `ple`, `mmproj`, `vision`, `mtp`, `loop`) otomatik sınıflandırır.
pub fn scan_strata_model_path(target_path: &str) -> Value {
    let trimmed = target_path.trim();
    if trimmed.is_empty() {
        return minus_core::fail("Taranacak klasör veya dosya yolu boş olamaz.");
    }
    let p = Path::new(trimmed);
    if !p.exists() {
        return minus_core::fail(format!("Yol bulunamadı: {trimmed}"));
    }
    let Some((python_exe, control_dir)) = find_strata_runtime() else {
        return minus_core::fail("Strata çalışma zamanı bulunamadı (%LOCALAPPDATA%\\Programs\\Strata\\control\\python\\python.exe).");
    };

    let py_snippet = "import json, sys; from strata_control import model_scan; print(json.dumps(model_scan.scan(sys.argv[1]), ensure_ascii=False))";
    let mut cmd = Command::new(&python_exe);
    configure_isolated_python_cmd(&mut cmd, &control_dir);
    cmd.args(["-c", py_snippet, trimmed]);

    match run_command_output_with_timeout(&mut cmd, Duration::from_secs(60)) {
        Ok(out) => {
            let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
            if !out.status.success() {
                return minus_core::fail(if !stderr.is_empty() { stderr } else { format!("model_scan hata kodu: {:?}", out.status.code()) });
            }
            match serde_json::from_str::<Value>(&stdout) {
                Ok(scan) => json!({
                    "ok": true,
                    "path": trimmed,
                    "scan": scan
                }),
                Err(e) => json!({
                    "ok": false,
                    "error": format!("model_scan JSON ayrıştırma hatası: {e}"),
                    "raw": stdout
                }),
            }
        }
        Err(e) => minus_core::fail(format!("Strata tarayıcı başlatılamadı: {e}")),
    }
}

pub(super) fn profile_paths(profiles: &[Value]) -> Vec<String> {
    profiles.iter().filter_map(|p| p["config_path"].as_str().map(str::to_string)).collect()
}

/// Yeni eklenen modelin profili en hızlı ayarlarla başlar; önceden var olan profile dokunulmaz.
pub(super) fn start_new_profiles_fast(known: &[String]) -> Vec<String> {
    list_strata_native_configs()
        .iter()
        .filter(|p| p["fastest"].is_object())
        .filter_map(|p| Some((p["config_path"].as_str()?, &p["fastest"])))
        .filter(|(path, _)| !known.iter().any(|k| k == path))
        .filter_map(|(path, fastest)| update_strata_native_config(Path::new(path), fastest).err().map(|e| format!("{path}: {e}")))
        .collect()
}

/// `setup.py` bağımsız değişkenleri; kullanıcıdan gelen her değer temizlenir.
fn setup_args(req: &Value, setup_py: &Path, target_path: &str, port: u64) -> Result<Vec<String>, String> {
    let mut args: Vec<String> = vec![
        setup_py.to_string_lossy().to_string(),
        "--gguf-dir".to_string(),
        target_path.to_string(),
        "--yes".to_string(),
        "--no-start".to_string(),
        "--no-browser".to_string(),
        "--output".to_string(),
        "jsonl".to_string(),
        "--port".to_string(),
        port.to_string(),
    ];

    for (key, flag) in [("family", "--family"), ("model", "--model"), ("custom_label", "--custom-label")] {
        if let Some(raw) = req.get(key).and_then(|v| v.as_str()).filter(|s| !s.trim().is_empty()) {
            args.extend([flag.to_string(), sanitize_cli_arg(raw, key)?]);
        }
    }
    if let Some(vis) = req.get("vision").and_then(|v| v.as_str()).map(|s| s.trim()).filter(|s| !s.is_empty())
        && matches!(vis, "yes" | "no" | "gpu" | "cpu") {
            args.push("--vision".to_string());
            args.push(vis.to_string());
        }
    // Manuel rol atamaları: shard1, shard2, mmproj, mtp
    if let Some(roles) = req.get("file_roles").and_then(|v| v.as_object()) {
        for role in ["shard1", "shard2", "mmproj", "mtp"] {
            if let Some(raw_fp) = roles.get(role).and_then(|v| v.as_str()).filter(|s| !s.trim().is_empty()) {
                let fp = sanitize_cli_arg(raw_fp, role)?;
                args.push("--gguf-file".to_string());
                args.push(format!("{role}={fp}"));
            }
        }
    }
    Ok(args)
}

/// JSON satırı olaylar (son 200) ve bildirilen son hata.
fn setup_events(stdout: &[u8]) -> (Vec<Value>, Option<String>) {
    let stdout = String::from_utf8_lossy(stdout).to_string();
    let mut events: Vec<Value> = Vec::new();
    let mut last_error: Option<String> = None;
    for line in stdout.lines() {
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        if let Ok(ev) = serde_json::from_str::<Value>(t) {
            if ev.get("event").and_then(|x| x.as_str()) == Some("error")
                && let Some(msg) = ev.get("message").or_else(|| ev.get("error")).and_then(|x| x.as_str()) {
                    last_error = Some(msg.to_string());
                }
            if events.len() >= 200 {
                events.remove(0);
            }
            events.push(ev);
        }
    }
    (events, last_error)
}

fn adopt_result(req: &Value, target_path: &str, known: &[String], out: &std::process::Output) -> Value {
    let (events, last_error) = setup_events(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
    for error in start_new_profiles_fast(known) {
        eprintln!("[strata] yeni profile hızlı ayarlar yazılamadı: {error}");
    }
    let profiles = list_strata_native_configs();
    let ok = out.status.success() && last_error.is_none();
    let err_msg = if ok {
        None
    } else {
        last_error.or_else(|| {
            if !stderr.is_empty() {
                Some(stderr.lines().rev().take(6).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join("\n"))
            } else {
                Some(format!("Strata setup.py hata kodu: {:?}", out.status.code()))
            }
        })
    };
    let matched_profile = req
        .get("custom_label")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .and_then(find_strata_config_for_model)
        .or_else(|| {
            Path::new(target_path)
                .file_name()
                .and_then(|n| n.to_str())
                .and_then(find_strata_config_for_model)
        })
        .or_else(|| profiles.first().cloned());
    json!({
        "ok": ok,
        "error": err_msg,
        "events": events,
        "profile": matched_profile,
        "profiles_count": profiles.len()
    })
}

/// Strata'nın resmi `setup.py --gguf-dir ... --yes --no-start --output jsonl` akışı ile
/// yerel model klasöründen (otomatik veya manuel `--gguf-file ROLE=PATH` rol atamalarıyla)
/// kalıcı Strata profili (`%LOCALAPPDATA%\Strata\install\strata-*.json`) oluşturur.
pub fn adopt_strata_model_profile(req: &Value) -> Value {
    let raw_target_path = req
        .get("path")
        .or_else(|| req.get("gguf_dir"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let target_path = match sanitize_cli_arg(raw_target_path, "Model yolu") {
        Ok(s) => s,
        Err(e) => return minus_core::fail(e),
    };
    if !Path::new(&target_path).exists() {
        return minus_core::fail(format!("Yol bulunamadı: {target_path}"));
    }
    let Some((python_exe, control_dir)) = find_strata_runtime() else {
        return minus_core::fail("Strata çalışma zamanı bulunamadı (%LOCALAPPDATA%\\Programs\\Strata\\control\\python\\python.exe).");
    };
    let setup_py = match canonicalize_script_in_dir(&control_dir, "setup.py") {
        Ok(p) => p,
        Err(e) => return minus_core::fail(e),
    };
    let Some(local_app) = local_appdata_dir() else {
        return minus_core::fail("LOCALAPPDATA dizini çözümlenemedi.");
    };
    let install_dir = local_app.join("Strata").join("install");
    let _ = fs::create_dir_all(&install_dir);

    let port = req.get("port").and_then(|v| v.as_u64()).unwrap_or(18500);
    if !(1024..=65535).contains(&port) {
        return minus_core::fail("Port 1024-65535 aralığında olmalıdır.");
    }

    let args = match setup_args(req, &setup_py, &target_path, port) {
        Ok(args) => args,
        Err(e) => return minus_core::fail(e),
    };

    let mut cmd = Command::new(&python_exe);
    configure_isolated_python_cmd(&mut cmd, &control_dir);
    cmd.args(&args)
        .env("STRATA_CONTROL_INSTALL", "1")
        .env("STRATA_INSTALL_DIR", &install_dir);

    let known = profile_paths(&list_strata_native_configs());
    match run_command_output_with_timeout(&mut cmd, Duration::from_secs(180)) {
        Ok(out) => adopt_result(req, &target_path, &known, &out),
        Err(e) => minus_core::fail(format!("Strata setup.py çalıştırılamadı: {e}")),
    }
}

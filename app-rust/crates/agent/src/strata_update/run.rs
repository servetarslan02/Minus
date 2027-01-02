//! Güncellemeyi adım adım yürütür.

use super::*;

pub(super) fn free_engine(state: &AppState) -> Result<(), Failure> {
    if !is_strata_managed_by_minus(state) && !port_open(state.paths.strata_port) {
        return Ok(());
    }
    with_job(|job| {
        job.phase = "stopping".into();
        job.message = "Çalışan model durduruluyor…".into();
    });
    let stopped = stop_strata_server(state);
    if stopped["ok"] == true {
        return Ok(());
    }
    Err(Failure::new(stopped["error"].as_str().unwrap_or("Çalışan model durdurulamadı; hiçbir şey değiştirilmedi."), ""))
}

pub(super) fn update_components() -> Result<(), Failure> {
    let result = run_update();
    if let (Ok(()), Some(local)) = (&result, local_appdata_dir()) {
        let components = local.join("Strata").join("components");
        prune_old_strata_components(&components);
        sync_strata_profile_vision_exe_in_dirs(&components, &allowed_strata_profile_roots());
    }
    result
}

pub(super) fn strata_command(args: &[&str]) -> Result<Command, Failure> {
    let (python, control) = find_strata_runtime().ok_or_else(|| Failure::new("Strata bu bilgisayarda bulunamadı.", ""))?;
    let script = canonicalize_script_in_dir(&control, "strata.py").map_err(|e| Failure::new("Strata bulunamadı.", e))?;
    let mut cmd = Command::new(python);
    configure_isolated_python_cmd(&mut cmd, &control);
    cmd.arg(script).args(args);
    Ok(cmd)
}

/// Tek yanıtlı bir Strata komutu çalıştırır.
pub(super) fn strata_json(args: &[&str], timeout: Duration) -> Result<Value, Failure> {
    let mut cmd = strata_command(args)?;
    cmd.args(["--output", "json"]);
    let out = run_command_output_with_timeout(&mut cmd, timeout).map_err(|e| Failure::new("Strata yanıt vermedi.", e))?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let answer = stdout.lines().rev().find_map(|l| serde_json::from_str::<Value>(l.trim()).ok());
    match answer {
        Some(v) if v["ok"] == false => Err(failure_of(&v).unwrap_or_else(|| Failure::new("Strata işlemi tamamlanamadı.", ""))),
        Some(v) if out.status.success() => Ok(v),
        _ => Err(Failure::new("Strata yanıtı okunamadı.", String::from_utf8_lossy(&out.stderr).trim())),
    }
}

/// Strata indirme ve yazma hatalarının hepsini 6 koduyla bildirir; asıl neden metnin içindedir. Windows metni kendi
/// dilinde yazdığı için önce hata numarasına bakılır. Tanınmayan neden tahmin edilmez.
pub(super) fn download_problem(detail: &str) -> &'static str {
    let low = detail.to_lowercase();
    let has = |marks: &[&str]| marks.iter().any(|m| low.contains(m));
    if has(&["winerror 112]", "winerror 39]", "errno 28]", "no space", "not enough space", "disk full"]) {
        "İndirilemedi, diskte yer kalmamış. Yer açıp yeniden dene; önceki sürüm kullanılıyor."
    } else if has(&["winerror 32]", "winerror 33]", "used by another process"]) {
        "Kurulamadı, bir Strata dosyasını başka bir program kullanıyor. O programı kapatıp yeniden dene; önceki sürüm kullanılıyor."
    } else if has(&["winerror 5]", "errno 13]", "permission denied", "access is denied"]) {
        "Kurulamadı, Windows Strata klasörüne yazmaya izin vermedi. Virüs koruman engelliyor olabilir; önceki sürüm kullanılıyor."
    } else if has(&["http error 5", "http error 403", "http error 404", "http error 429"]) {
        "İndirilemedi, indirme sunucusu dosyayı vermedi. Biraz sonra yeniden dene; önceki sürüm kullanılıyor."
    } else if has(&["getaddrinfo", "timed out", "timeout", "urlopen", "unreachable", "connection", "winerror 100", "winerror 1100", "errno 1100", "name resolution"]) {
        "İndirilemedi, internete ulaşılamadı. Bağlantını denetleyip yeniden dene; önceki sürüm kullanılıyor."
    } else {
        "İndirilemedi ya da diske yazılamadı; önceki sürüm kullanılıyor."
    }
}

pub(super) fn failure_of(answer: &Value) -> Option<Failure> {
    let failed = answer["results"].as_array().into_iter().flatten().find(|r| r["status"] == "failed");
    let (code, detail) = match failed {
        Some(row) => (&row["exit_code"], &row["error"]),
        None if answer["ok"] == false => (&answer["error"]["code"], &answer["error"]["message"]),
        None => return None,
    };
    let detail = detail.as_str().unwrap_or("").trim();
    Some(match code.as_i64() {
        Some(130) => Failure::Cancelled,
        Some(5) => Failure::new("Paket doğrulamayı geçmedi ya da bu bilgisayara uymuyor; önceki sürüm kullanılıyor.", detail),
        Some(6) => Failure::new(download_problem(detail), detail),
        Some(7) => Failure::new("Motor başka bir program tarafından kullanılıyor; onu kapatıp yeniden dene.", detail),
        _ => Failure::new("Güncelleme tamamlanamadı; önceki sürüm kullanılıyor.", detail),
    })
}

pub(super) fn run_update() -> Result<(), Failure> {
    let mut child = strata_command(&["update", "--yes", "--stop-model", "--output", "jsonl"])?
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| Failure::new("Güncelleme başlatılamadı.", e.to_string()))?;
    let _ = minus_core::assign_child_to_global_job(&child);
    let (Some(stdout), Some(stderr)) = (child.stdout.take(), child.stderr.take()) else {
        minus_core::kill_process_tree(&mut child);
        return Err(Failure::new("Güncelleme başlatılamadı.", "stdout"));
    };
    let errors = std::thread::spawn(move || {
        let mut text = Vec::new();
        let _ = BufReader::new(stderr).read_to_end(&mut text);
        String::from_utf8_lossy(&text).trim().to_string()
    });
    let (tx, lines) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if tx.send(line).is_err() {
                break;
            }
        }
    });

    let mut failure = None;
    let mut finished = false;
    let mut last_line = Instant::now();
    loop {
        match lines.recv_timeout(Duration::from_millis(300)) {
            Ok(line) => {
                last_line = Instant::now();
                let Ok(event) = serde_json::from_str::<Value>(line.trim()) else { continue };
                with_job(|job| job.apply(&event));
                failure = failure_of(&event).or(failure);
                finished |= event["ok"] == true;
            }
            Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) if last_line.elapsed() > SILENCE_LIMIT => {
                failure = Some(Failure::new("Strata 5 dakika boyunca yanıt vermedi; güncelleme durduruldu.", ""));
                minus_core::kill_process_tree(&mut child);
                break;
            }
            Err(RecvTimeoutError::Timeout) => {}
        }
        // İptal istenirken kurulum başladıysa yarıda kesilmez.
        if CANCEL.swap(false, Ordering::AcqRel) && with_job(|job| job.can_cancel) {
            minus_core::kill_process_tree(&mut child);
            return Err(Failure::Cancelled);
        }
    }
    let exited_well = child.wait().is_ok_and(|status| status.success());
    match failure {
        Some(failure) => Err(failure),
        None if exited_well || finished => Ok(()),
        None => Err(Failure::new("Güncelleme tamamlanamadı.", errors.join().unwrap_or_default())),
    }
}

pub(super) fn message_of(phase: &str, detail: &str) -> &'static str {
    match phase {
        "feed" => "İmzalı güncelleme listesi okunuyor…",
        "download" => "İndiriliyor…",
        "verify" if detail.starts_with("Unpacking") => "Paket açılıyor…",
        "verify" => "İmza ve dosyalar doğrulanıyor…",
        "test" => "Yeni sürüm deneniyor…",
        "switch" => "Yeni sürüme geçiliyor…",
        "repair" => "Bozuk paket yenileniyor…",
        "waiting" => "Çalışan motorun kapanması bekleniyor…",
        "done" => "Bileşen kuruldu.",
        _ => "Güncelleme sürüyor…",
    }
}

/// İmzalı güncelleme listesini okur; hiçbir şey indirmez, değiştirmez.
pub fn check() -> Value {
    match strata_json(&["update", "--check"], Duration::from_secs(60)) {
        Ok(raw) => report(&raw),
        Err(Failure::Error { message, detail }) => json!({ "ok": false, "has_update": false, "error": message, "detail": detail }),
        Err(Failure::Cancelled) => json!({ "ok": false, "has_update": false, "error": "Güncelleme denetimi durduruldu." }),
    }
}

/// Strata raporundan güncellenecek bileşenleri çıkarır. Strata'nın kendi masaüstü uygulaması yer almaz: onu Minus güncellemez.
pub(super) fn report(raw: &Value) -> Value {
    let version = |v: &Value| v.as_str().or_else(|| v["version"].as_str()).unwrap_or("").to_string();
    let shapes = raw["shape_engines"].as_array().into_iter().flatten().map(|r| {
        let name = r["shape"].as_str().unwrap_or("");
        (r["component"].as_str().unwrap_or(name), r["title"].as_str().unwrap_or(name), r)
    });
    let shared = [("engine", "Genel motor", &raw["engine"]), ("control", "Strata Control", &raw["control"])];
    let items: Vec<Value> = shapes
        .chain(shared)
        .filter(|(_, _, r)| matches!(r["status"].as_str(), Some("available" | "install")))
        .map(|(component, title, r)| {
            json!({
                "component": component,
                "title": title,
                "installed": version(&r["installed"]),
                "offered": version(&r["offered"]),
                "download_bytes": r["download_bytes"].as_u64().unwrap_or(0),
            })
        })
        .collect();
    json!({ "ok": true, "has_update": !items.is_empty(), "items": items })
}

pub(super) fn read_json(path: &Path) -> Value {
    fs::read_to_string(path).ok().and_then(|s| serde_json::from_str(strip_utf8_bom(&s)).ok()).unwrap_or(Value::Null)
}

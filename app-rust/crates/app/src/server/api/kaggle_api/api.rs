//! Kaggle kutusunun uçları: listele, kaldır, indir.

use super::*;

pub(super) static KAGGLE_LIVE_SEMAPHORE: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);

pub(super) const KAGGLE_LIVE_COOLDOWN_SECS: f64 = 15.0;

pub(in super::super) async fn api_kaggle_pending(
    State(state): State<Arc<AppState>>,
    Query(q): Query<HashMap<String, String>>,
) -> Json<Value> {
    let live = q.get("live").map(|v| v == "1" || v == "true").unwrap_or(false);
    let _live_permit = if live {
        match tokio::time::timeout(Duration::from_secs(2), KAGGLE_LIVE_SEMAPHORE.acquire()).await {
            Ok(Ok(p)) => Some(p),
            _ => {
                return Json(json!({
                    "ok": false,
                    "error": "Çok fazla eşzamanlı canlı Kaggle durum sorgusu; lütfen biraz sonra tekrar deneyin.",
                    "jobs": []
                }));
            }
        }
    } else {
        None
    };
    let root_dir = state.paths.root.clone();
    let pending_dir = state.paths.data_dir.join("veri").join("uretim-bekleyen");
    let res = tokio::task::spawn_blocking(move || {
        let now_secs = now_unix_secs();
        let mut jobs = Vec::new();
        let mut pruned = 0usize;
        if let Ok(entries) = fs::read_dir(&pending_dir) {
            let mut files: Vec<PathBuf> = entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("json"))
                .collect();
            files.sort();
            for path in files {
                jobs.extend(pending_job(&path, &root_dir, live, now_secs, &mut pruned));
            }
        }
        json!({ "ok": true, "live": live, "pruned": pruned, "jobs": jobs })
    })
    .await
    .unwrap_or_else(|_| json!({ "ok": false, "jobs": [] }));
    Json(res)
}

/// Bekleyen tek bir iş; istenirse durumu canlı sorulur, süresi dolan kayıt silinir.
fn pending_job(path: &Path, root_dir: &Path, live: bool, now_secs: f64, pruned: &mut usize) -> Option<Value> {
    let kind = normalize_kaggle_kind(
        path.file_stem().and_then(|s| s.to_str()).unwrap_or(""),
    );
    if !ALLOWED_KAGGLE_KINDS.contains(&kind.as_str()) {
        return None;
    }
    let Ok(raw) = fs::read_to_string(path) else {
        return None;
    };
    let Ok(mut v) = serde_json::from_str::<Value>(&raw) else {
        return None;
    };
    let kimlik = v
        .get("kimlik")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    let hedef = v
        .get("hedef")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    let zaman = v.get("zaman").and_then(|x| x.as_f64()).unwrap_or(0.0);
    let mut status = v
        .get("last_status")
        .and_then(|x| x.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("PENDING")
        .to_string();
    let mut status_raw = minus_browser::redact_sensitive_text(
        v.get("last_status_raw")
            .and_then(|x| x.as_str())
            .unwrap_or(""),
    );
    let mut checked_at = v
        .get("last_checked_at")
        .and_then(|x| x.as_f64())
        .unwrap_or(0.0);
    let cooldown_ok = checked_at <= 0.0 || (now_secs - checked_at) >= KAGGLE_LIVE_COOLDOWN_SECS;
    if live && cooldown_ok && is_valid_kaggle_kimlik(&kimlik) {
        let mut cmd = build_kaggle_cmd(root_dir, &["kernels", "status", &kimlik]);
        if let Ok(out) = run_cmd_with_timeout(&mut cmd, Duration::from_secs(25)) {
            let txt = format!(
                "{}{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
            let parsed = parse_kaggle_status(&txt);
            if parsed != "UNKNOWN" {
                status = parsed.to_string();
                status_raw = minus_browser::redact_sensitive_text(
                    txt.lines().last().unwrap_or("").trim(),
                );
                checked_at = now_unix_secs();
                persist_job_status(path, &mut v, &status, &status_raw);
            }
        }
    }
    if should_auto_prune_kaggle_job(zaman, now_secs, &status) {
        if fs::remove_file(path).is_ok() {
            *pruned += 1;
        }
        return None;
    }
    Some(json!({
        "kind": kind,
        "kimlik": kimlik,
        "hedef": hedef,
        "zaman": zaman,
        "status": status,
        "status_raw": status_raw,
        "checked_at": checked_at,
    }))
}

pub(in super::super) async fn api_kaggle_dismiss(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Response {
    let pending_dir = state.paths.data_dir.join("veri").join("uretim-bekleyen");
    let mut targets: Vec<String> = Vec::new();
    if let Some(kind) = body.get("kind").and_then(|v| v.as_str()) {
        let k = normalize_kaggle_kind(kind);
        if !k.is_empty() {
            targets.push(k);
        }
    }
    if let Some(arr) = body.get("kinds").and_then(|v| v.as_array()) {
        for item in arr {
            if let Some(s) = item.as_str() {
                let k = normalize_kaggle_kind(s);
                if !k.is_empty() && !targets.contains(&k) {
                    targets.push(k);
                }
            }
        }
    }
    if targets.is_empty() {
        return crate::server::api_error(StatusCode::BAD_REQUEST, "Temizlenecek Kaggle iş türü belirtilmedi.");
    }
    let removed = tokio::task::spawn_blocking(move || {
        let mut removed: Vec<String> = Vec::new();
        for kind in targets {
            if !ALLOWED_KAGGLE_KINDS.contains(&kind.as_str()) {
                continue;
            }
            let path = pending_dir.join(format!("{kind}.json"));
            if path.exists() && fs::remove_file(&path).is_ok() {
                removed.push(kind);
            }
        }
        removed
    })
    .await
    .unwrap_or_default();
    Json(json!({ "ok": true, "removed": removed })).into_response()
}

pub(in super::super) async fn api_kaggle_resume(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Response {
    let kind = normalize_kaggle_kind(body.get("kind").and_then(|v| v.as_str()).unwrap_or(""));
    if !ALLOWED_KAGGLE_KINDS.contains(&kind.as_str()) {
        return crate::server::api_error(StatusCode::BAD_REQUEST, "Geçersiz Kaggle üretim türü.");
    }
    let uret_py = state
        .paths
        .data_dir
        .join("beceriler")
        .join("uretim")
        .join("uret.py");
    if !uret_py.exists() {
        return crate::server::api_error(StatusCode::NOT_FOUND, "uret.py bulunamadı.");
    }
    let pending_file = state
        .paths
        .data_dir
        .join("veri")
        .join("uretim-bekleyen")
        .join(format!("{kind}.json"));
    if !pending_file.exists() {
        return crate::server::api_error(StatusCode::NOT_FOUND, "Bu tür için bekleyen Kaggle işi yok.");
    }

    // Önce canlı durumu kontrol et; COMPLETE değilse hemen bilgi ver (UI'ı kilitleme)
    let kimlik = tokio::fs::read_to_string(&pending_file)
        .await
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v.get("kimlik").and_then(|x| x.as_str()).map(|x| x.to_string()))
        .unwrap_or_default();

    let Some(kind_guard) = KaggleKindGuard::try_acquire_path(&pending_file).filter(|_| !generator_is_running(&kind)) else {
        return crate::server::api_error(StatusCode::CONFLICT, "Bu Kaggle üretim türü şu an zaten işleniyor.");
    };
    let root_dir = state.paths.root.clone();
    let kind_owned = kind.clone();
    let res = tokio::task::spawn_blocking(move || {
        let _guard = kind_guard;
        if let Some(reply) = unfinished_reply(&root_dir, &kimlik) {
            return reply;
        }
        let mut cmd = StdCommand::new(find_python_exe(&root_dir));
        cmd.arg("-s").arg(&uret_py).arg("devam").arg(&kind_owned);
        if let Some(dir) = uret_py.parent() {
            cmd.current_dir(dir);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(minus_core::CREATE_NO_WINDOW);
        }
        match run_cmd_with_timeout(&mut cmd, DOWNLOAD_TIMEOUT) {
            Ok(out) => {
                if out.status.success() && pending_file.exists() {
                    let _ = fs::remove_file(&pending_file);
                }
                let text = format!(
                    "{}{}",
                    String::from_utf8_lossy(&out.stdout),
                    String::from_utf8_lossy(&out.stderr)
                )
                .trim()
                .to_string();
                json!({
                    "ok": out.status.success(),
                    "status": if out.status.success() { "COMPLETE" } else { "ERROR" },
                    "output": text.chars().rev().take(1500).collect::<String>().chars().rev().collect::<String>()
                })
            }
            Err(e) => minus_core::fail(format!("uret.py çalıştırılamadı: {e}")),
        }
    })
    .await
    .unwrap_or_else(|e| minus_core::fail(e.to_string()));

    Json(res).into_response()
}

/// İş Kaggle'da bitmemiş ya da başarısızsa indirme yerine dönülecek yanıt.
fn unfinished_reply(root_dir: &Path, kimlik: &str) -> Option<Value> {
    if is_valid_kaggle_kimlik(kimlik) {
        let mut st_cmd = build_kaggle_cmd(root_dir, &["kernels", "status", kimlik]);
        if let Ok(out) = run_cmd_with_timeout(&mut st_cmd, Duration::from_secs(25)) {
            let txt = format!(
                "{}{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
            let parsed = parse_kaggle_status(&txt);
            if parsed == "QUEUED" || parsed == "RUNNING" {
                return Some(json!({
                    "ok": false,
                    "status": parsed,
                    "error": format!("İş henüz tamamlanmadı ({parsed}). Bitince indirilebilir.")
                }));
            }
            if parsed == "ERROR" || parsed == "CANCELLED" {
                return Some(json!({
                    "ok": false,
                    "status": parsed,
                    "error": format!("Kaggle işi başarısız veya iptal edildi ({parsed}); devam/indirme yapılamaz.")
                }));
            }
        }
    }
    None
}

pub(super) fn resolve_kaggle_session_id(v: &Value) -> Option<String> {
    if let Some(sid) = v.get("session_id").and_then(|x| x.as_str()) {
        let trimmed = sid.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    let hedef = v.get("hedef").and_then(|x| x.as_str()).unwrap_or("");
    let normalized = hedef.replace('\\', "/");
    if let Some(idx) = normalized.find("/sohbetler/") {
        let rest = &normalized[idx + "/sohbetler/".len()..];
        let seg = rest.split('/').next().unwrap_or("").trim();
        if !seg.is_empty() && !seg.contains("..") {
            return Some(seg.to_string());
        }
    }
    None
}


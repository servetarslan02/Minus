//! Minus açılırken biten işleri sohbete bildirir.

use super::*;

pub(super) static KAGGLE_STARTUP_NOTIFIER_RAN: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

pub(super) fn mark_job_notified(path: &Path, v: &mut Value) -> bool {
    if let Some(obj) = v.as_object_mut() {
        obj.insert("notified_at".to_string(), json!(now_unix_secs()));
        return save_job(path, v);
    }
    false
}

/// Bir sohbete gidecek tek bildirim ve anlattığı işler.
pub(super) struct KaggleNotification {
    pub(super) session_id: String,
    pub(super) message: String,
    /// `(kayıt, iletilince silinsin mi)`; indirilemeyen işin kaydı arayüzden indirilebilsin diye kalır.
    pub(super) jobs: Vec<(PathBuf, bool)>,
}

/// Bildirimin akıbetini kayda işler: ulaştıysa iş biter, ulaşmadıysa bir sonraki turda yeniden denenir.
pub(super) fn settle_kaggle_notification(note: &KaggleNotification, delivered: bool) {
    for (path, remove) in &note.jobs {
        if !delivered {
            if let Some(mut v) = read_job(path)
                && v.as_object_mut().is_some_and(|o| o.remove("notified_at").is_some())
            {
                save_job(path, &v);
            }
        } else if *remove {
            let _ = fs::remove_file(path);
        }
    }
}

pub(super) fn collect_kaggle_startup_notifications_with_paths<FStatus, FDownload>(
    pending_dir: &Path,
    session_db: &Path,
    now_secs: f64,
    busy_sessions: &std::collections::HashSet<String>,
    mut check_status: FStatus,
    mut run_download: FDownload,
) -> Vec<KaggleNotification>
where
    FStatus: FnMut(&str) -> String,
    FDownload: FnMut(&str) -> (bool, String),
{
    let Ok(entries) = fs::read_dir(pending_dir) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("json"))
        .collect();
    files.sort();

    let mut by_session: BTreeMap<String, Vec<(String, PathBuf, bool)>> = BTreeMap::new();
    for path in files {
        let kind = normalize_kaggle_kind(
            path.file_stem().and_then(|s| s.to_str()).unwrap_or(""),
        );
        if !ALLOWED_KAGGLE_KINDS.contains(&kind.as_str()) {
            continue;
        }
        // İşi başlatan süreç hâlâ bekliyorsa çıktıyı o indirir ve haberi o verir.
        if generator_is_running(&kind) {
            continue;
        }
        // Arayüzden aynı iş indiriliyorsa ikinci indirme başlamaz.
        let Some(_guard) = KaggleKindGuard::try_acquire_path(&path) else {
            continue;
        };
        let Some(mut v) = read_job(&path) else {
            continue;
        };
        if v.get("notified_at").and_then(|x| x.as_f64()).is_some() {
            continue;
        }
        let kimlik = v.get("kimlik").and_then(|x| x.as_str()).unwrap_or("").to_string();
        let hedef = v.get("hedef").and_then(|x| x.as_str()).unwrap_or("").to_string();
        let zaman = v.get("zaman").and_then(|x| x.as_f64()).unwrap_or(0.0);
        if !is_valid_kaggle_kimlik(&kimlik) {
            continue;
        }
        let mut status = v
            .get("last_status")
            .and_then(|x| x.as_str())
            .unwrap_or("PENDING")
            .to_string();
        if !is_finished_status(&status) {
            let live = check_status(&kimlik);
            if !live.is_empty() && live != "UNKNOWN" {
                status = live;
                persist_job_status(&path, &mut v, &status, "");
            }
        }
        if !is_finished_status(&status) {
            if should_auto_prune_kaggle_job(zaman, now_secs, &status) {
                let _ = fs::remove_file(&path);
            }
            continue;
        }
        if should_auto_prune_kaggle_job(zaman, now_secs, &status) {
            let _ = fs::remove_file(&path);
            continue;
        }
        let sid_opt =
            resolve_kaggle_session_id(&v).filter(|sid| session_exists_in_db(session_db, sid));
        if let Some(ref sid) = sid_opt
            && busy_sessions.contains(sid)
        {
            continue;
        }
        let (message, remove) = outcome_message(&mut v, &status, &kind, &kimlik, &hedef, &mut run_download);
        deliver(sid_opt, path, &mut v, message, remove, &mut by_session);
    }

    into_notifications(by_session)
}

/// Bildirim metni ve kaydın silinip silinmeyeceği.
fn outcome_message(v: &mut Value, status: &str, kind: &str, kimlik: &str, hedef: &str, run_download: &mut dyn FnMut(&str) -> (bool, String)) -> (String, bool) {
    let (message, remove) = if status == "COMPLETE" {
        // Önceki turda indi ama bildirim iletilemediyse yeniden indirilmez.
        let earlier = v.get("indirme_ozeti").and_then(|x| x.as_str()).map(str::to_string);
        let (dl_ok, dl_tail) = match earlier {
            Some(tail) => (true, tail),
            None => run_download(kind),
        };
        if dl_ok {
            // `uret.py` inen işin kaydını siler; bildirim ulaşana kadar kayıt burada yaşar.
            v["indirme_ozeti"] = json!(dl_tail);
            (format!(
                "[Kaggle GPU İşi Tamamlandı] tür={kind}, kimlik={kimlik}, hedef={hedef}\nÇıktı açılışta otomatik olarak hedef klasöre indirildi:\n{dl_tail}"
            ), true)
        } else {
            (format!(
                "[Kaggle GPU İşi Tamamlandı] tür={kind}, kimlik={kimlik}, hedef={hedef}\nİş Kaggle'da COMPLETE oldu ancak açılıştaki otomatik indirme tamamlanamadı:\n{dl_tail}"
            ), false)
        }
    } else {
        (format!("[Kaggle GPU İşi Sonlandı] tür={kind}, kimlik={kimlik}, durum={status}"), true)
    };
    (message, remove)
}

fn deliver(sid_opt: Option<String>, path: PathBuf, v: &mut Value, message: String, remove: bool, by_session: &mut BTreeMap<String, Vec<(String, PathBuf, bool)>>) {
    match sid_opt {
        Some(sid) => {
            if mark_job_notified(&path, v) {
                by_session.entry(sid).or_default().push((message, path, remove));
            }
        }
        // Haber verilecek sohbet yok: biten işin kaydı silinir, inemeyen iş arayüzde bekler.
        None if remove => {
            let _ = fs::remove_file(&path);
        }
        None => {
            mark_job_notified(&path, v);
        }
    }
}

fn into_notifications(by_session: BTreeMap<String, Vec<(String, PathBuf, bool)>>) -> Vec<KaggleNotification> {
    by_session
        .into_iter()
        .map(|(session_id, jobs)| KaggleNotification {
            session_id,
            message: format!(
                "{}\n\nKullanıcıya yukarıdaki Kaggle GPU iş(ler)inin sonucunu kısaca bildir.",
                jobs.iter().map(|(message, ..)| message.as_str()).collect::<Vec<_>>().join("\n\n")
            ),
            jobs: jobs.into_iter().map(|(_, path, remove)| (path, remove)).collect(),
        })
        .collect()
}

pub(super) fn is_any_model_backend_ready(state: &AppState) -> bool {
    minus_agent::cloud::get_active_cloud_provider(&state.paths.data_dir).is_some()
        || port_open(state.paths.strata_port)
        || port_open(state.paths.llama_port)
}

pub(super) async fn wait_for_any_model_ready(state: &AppState, max_wait: Duration) -> bool {
    let deadline = std::time::Instant::now() + max_wait;
    loop {
        if is_any_model_backend_ready(state) {
            return true;
        }
        if std::time::Instant::now() >= deadline {
            return false;
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
}

pub(in super::super) async fn dispatch_kaggle_startup_notifications_with<FStatus, FDownload>(
    state: Arc<AppState>,
    max_model_wait: Duration,
    check_status: FStatus,
    run_download: FDownload,
) -> usize
where
    FStatus: FnMut(&str) -> String + Send + 'static,
    FDownload: FnMut(&str) -> (bool, String) + Send + 'static,
{
    let pending_dir = state.paths.data_dir.join("veri").join("uretim-bekleyen");
    let has_pending_json = fs::read_dir(&pending_dir)
        .ok()
        .map(|rd| {
            rd.flatten()
                .any(|e| e.path().extension().and_then(|s| s.to_str()) == Some("json"))
        })
        .unwrap_or(false);
    if !has_pending_json {
        return 0;
    }

    if !wait_for_any_model_ready(&state, max_model_wait).await {
        return 0;
    }

    let busy_sessions: std::collections::HashSet<String> = state
        .active_streams
        .locked()
        .iter()
        .filter_map(|(sid, job)| {
            let running = job.inner.lock().map(|g| !g.done).unwrap_or(false);
            if running { Some(sid.clone()) } else { None }
        })
        .collect();
    let session_db = state.paths.session_db.clone();
    let notifications: Vec<KaggleNotification> = tokio::task::spawn_blocking(move || {
        let now_secs = now_unix_secs();
        collect_kaggle_startup_notifications_with_paths(
            &pending_dir,
            &session_db,
            now_secs,
            &busy_sessions,
            check_status,
            run_download,
        )
    })
    .await
    .unwrap_or_default();

    let port = actual_web_port().unwrap_or(state.paths.web_port);
    let mut sent = 0usize;
    for note in notifications {
        let sid = &note.session_id;
        let is_streaming_now = state
            .active_streams
            .locked()
            .get(sid)
            .map(|j| j.inner.lock().map(|g| !g.done).unwrap_or(false))
            .unwrap_or(false);
        let mut delivered = false;
        if !is_streaming_now {
            let url = format!("{}/api/sessions/{sid}/send", minus_core::local_url(port));
            let payload = json!({
                "content": note.message,
                "web_enabled": false,
                "reasoning_effort": "low"
            });
            match state.http.post(&url).json(&payload).send().await {
                Ok(resp) if resp.status().is_success() => delivered = true,
                Ok(resp) => eprintln!("[minus] kaggle bildirim HTTP {} ({sid})", resp.status()),
                Err(e) => eprintln!("[minus] kaggle bildirim hatası ({sid}): {e}"),
            }
        }
        sent += usize::from(delivered);
        let _ = tokio::task::spawn_blocking(move || settle_kaggle_notification(&note, delivered)).await;
    }
    sent
}

/// Uygulama açıldığında ve bekleyen Kaggle GPU işi varken her 60 saniyede bir durumu kontrol eder.
/// Son durumu diske kaydeder; biten iş varsa çıktıyı indirip başlatıldığı sohbette modele tek seferlik bildirir.
pub(in super::super) fn spawn_kaggle_startup_notifier(state: Arc<AppState>) {
    if env::var("MINUS_SKIP_KAGGLE_STARTUP_CHECK").is_ok_and(|v| v == "1") {
        return;
    }
    if KAGGLE_STARTUP_NOTIFIER_RAN.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    tokio::spawn(async move {
        // Sunucu ve model bağlantısının oturması için kısa bekleme
        tokio::time::sleep(Duration::from_secs(6)).await;
        let mut interval = tokio::time::interval(Duration::from_secs(60));
        loop {
            interval.tick().await;
            let st_tick = state.clone();
            let root_dir = st_tick.paths.root.clone();
            let uret_py = st_tick
                .paths
                .data_dir
                .join("beceriler")
                .join("uretim")
                .join("uret.py");
            let root_for_dl = root_dir.clone();
            let _ = dispatch_kaggle_startup_notifications_with(
                st_tick,
                Duration::from_secs(45),
                move |kimlik| {
                    if !is_valid_kaggle_kimlik(kimlik) {
                        return "UNKNOWN".to_string();
                    }
                    let mut cmd = build_kaggle_cmd(&root_dir, &["kernels", "status", kimlik]);
                    if let Ok(out) = run_cmd_with_timeout(&mut cmd, Duration::from_secs(25)) {
                        let txt = format!(
                            "{}{}",
                            String::from_utf8_lossy(&out.stdout),
                            String::from_utf8_lossy(&out.stderr)
                        );
                        parse_kaggle_status(&txt).to_string()
                    } else {
                        "UNKNOWN".to_string()
                    }
                },
                move |kind| {
                    if !uret_py.exists() {
                        return (false, "uret.py bulunamadı".to_string());
                    }
                    let mut dl_cmd = StdCommand::new(find_python_exe(&root_for_dl));
                    dl_cmd.arg("-s").arg(&uret_py).arg("devam").arg(kind);
                    if let Some(dir) = uret_py.parent() {
                        dl_cmd.current_dir(dir);
                    }
                    #[cfg(windows)]
                    {
                        use std::os::windows::process::CommandExt;
                        dl_cmd.creation_flags(minus_core::CREATE_NO_WINDOW);
                    }
                    match run_cmd_with_timeout(&mut dl_cmd, DOWNLOAD_TIMEOUT) {
                        Ok(out) => {
                            let text = format!(
                                "{}{}",
                                String::from_utf8_lossy(&out.stdout),
                                String::from_utf8_lossy(&out.stderr)
                            )
                            .trim()
                            .to_string();
                            let tail: String = text
                                .chars()
                                .rev()
                                .take(1200)
                                .collect::<String>()
                                .chars()
                                .rev()
                                .collect();
                            (out.status.success(), tail)
                        }
                        Err(e) => (false, format!("uret.py çalıştırılamadı: {e}")),
                    }
                },
            )
            .await;
        }
    });
}

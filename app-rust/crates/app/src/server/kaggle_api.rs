use super::*;
use std::process::Command as StdCommand;

const ALLOWED_KAGGLE_KINDS: &[&str] = &[
    "muzik",
    "gorsel",
    "ses",
    "seslendirme",
    "model3d",
    "iskelet",
    "hareket",
    "video",
];

fn normalize_kaggle_kind(raw: &str) -> String {
    minus_core::fold_tr_lower(raw.trim())
}

fn build_kaggle_cmd(root_dir: &Path, args: &[&str]) -> StdCommand {
    let venv_py = root_dir
        .join("tools")
        .join("kaggle-venv")
        .join("Scripts")
        .join("python.exe");
    let mut cmd = if venv_py.exists() {
        let mut c = StdCommand::new(venv_py);
        c.args(["-c", "from kaggle.cli import main; main()"]);
        c
    } else {
        StdCommand::new("kaggle")
    };
    cmd.args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd
}

pub(super) fn is_valid_kaggle_kimlik(s: &str) -> bool {
    let t = s.trim();
    if t.is_empty() || t.len() > 128 || t.starts_with('-') || t.contains("..") {
        return false;
    }
    let Some((owner, slug)) = t.split_once('/') else {
        return false;
    };
    !owner.is_empty()
        && !slug.is_empty()
        && !slug.contains('/')
        && !owner.starts_with('-')
        && !slug.starts_with('-')
        && owner
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        && slug
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

const MAX_KAGGLE_CMD_OUTPUT_BYTES: u64 = 2 * 1024 * 1024;

fn drain_pipe_bounded<R: std::io::Read>(mut r: R, cap: usize) -> Vec<u8> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        match r.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                if buf.len() < cap {
                    let take = (cap - buf.len()).min(n);
                    buf.extend_from_slice(&chunk[..take]);
                }
            }
        }
    }
    buf
}

fn run_cmd_with_timeout(
    cmd: &mut StdCommand,
    timeout: Duration,
) -> Result<std::process::Output, String> {
    cmd.stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();
    let cap = MAX_KAGGLE_CMD_OUTPUT_BYTES as usize;
    let stdout_t = std::thread::spawn(move || {
        stdout_pipe.map(|r| drain_pipe_bounded(r, cap)).unwrap_or_default()
    });
    let stderr_t = std::thread::spawn(move || {
        stderr_pipe.map(|r| drain_pipe_bounded(r, cap)).unwrap_or_default()
    });
    let deadline = std::time::Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => {
                if std::time::Instant::now() >= deadline {
                    minus_core::kill_process_tree(&mut child);
                    let _ = stdout_t.join();
                    let _ = stderr_t.join();
                    return Err(format!("komut {} sn zaman aşımına uğradı", timeout.as_secs()));
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(e) => {
                minus_core::kill_process_tree(&mut child);
                let _ = stdout_t.join();
                let _ = stderr_t.join();
                return Err(e.to_string());
            }
        }
    };
    let stdout = stdout_t.join().unwrap_or_default();
    let stderr = stderr_t.join().unwrap_or_default();
    Ok(std::process::Output {
        status,
        stdout,
        stderr,
    })
}

pub(super) fn atomic_write_json(path: &Path, serialized: &str) -> bool {
    use std::io::Write as _;
    use std::sync::atomic::{AtomicU64, Ordering};
    static JSON_SEQ: AtomicU64 = AtomicU64::new(0);
    let seq = JSON_SEQ.fetch_add(1, Ordering::Relaxed);
    let fname = path.file_name().and_then(|n| n.to_str()).unwrap_or("job.json");
    let tmp = path.with_file_name(format!(".{fname}.tmp.{}.{seq}", std::process::id()));
    let write_ok = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)
        .and_then(|mut f| {
            f.write_all(serialized.as_bytes())?;
            f.sync_all()
        })
        .is_ok();
    if !write_ok {
        let _ = fs::remove_file(&tmp);
        return false;
    }
    for attempt in 0..4u64 {
        if fs::rename(&tmp, path).is_ok() {
            return true;
        }
        if attempt < 3 {
            std::thread::sleep(Duration::from_millis(15 * (attempt + 1)));
        }
    }
    let _ = fs::remove_file(&tmp);
    false
}

fn find_python_exe(root_dir: &Path) -> String {
    let venv_py = root_dir
        .join("tools")
        .join("kaggle-venv")
        .join("Scripts")
        .join("python.exe");
    if venv_py.is_file() {
        return venv_py.to_string_lossy().to_string();
    }
    if let Some(local_app_data) = std::env::var_os("LOCALAPPDATA") {
        let local_py = PathBuf::from(local_app_data)
            .join("Python")
            .join("bin")
            .join("python.exe");
        if local_py.is_file() {
            return local_py.to_string_lossy().to_string();
        }
    }
    "python".to_string()
}

fn parse_kaggle_status(raw: &str) -> &'static str {
    fn match_status_token(tok: &str) -> Option<&'static str> {
        let cleaned = tok
            .trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '.')
            .to_ascii_uppercase();
        let leaf = cleaned.rsplit('.').next().unwrap_or(&cleaned);
        match leaf {
            "COMPLETE" | "COMPLETED" => Some("COMPLETE"),
            "RUNNING" => Some("RUNNING"),
            "QUEUED" | "PENDING" => Some("QUEUED"),
            "ERROR" | "FAILED" => Some("ERROR"),
            "CANCEL" | "CANCELLED" | "CANCELED" | "CANCEL_REQUESTED" | "CANCEL_ACKNOWLEDGED" => {
                Some("CANCELLED")
            }
            _ => None,
        }
    }

    // Önce 'has status "..."' (resmi Kaggle CLI formatı) aranır
    for line in raw.lines().rev() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let low = trimmed.to_ascii_lowercase();
        if let Some(idx) = low.find("has status") {
            let rest = &trimmed[idx + "has status".len()..];
            for part in rest.split(|c: char| c.is_whitespace() || c == '"' || c == '\'' || c == ',') {
                if let Some(st) = match_status_token(part) {
                    return st;
                }
            }
        }
        if let Some(st) = match_status_token(trimmed) {
            return st;
        }
        // KernelWorkerStatus.COMPLETE gibi nitelikli belirteçler
        for part in trimmed.split(|c: char| c.is_whitespace() || c == '"' || c == '\'' || c == ',') {
            let up = part.to_ascii_uppercase();
            if (up.contains("STATUS.") || up.starts_with("KERNELWORKERSTATUS."))
                && let Some(st) = match_status_token(part)
            {
                return st;
            }
        }
    }
    "UNKNOWN"
}

struct KaggleKindGuard {
    key: String,
}

fn kaggle_inflight_kinds() -> &'static Mutex<std::collections::HashSet<String>> {
    static INFLIGHT: std::sync::OnceLock<Mutex<std::collections::HashSet<String>>> =
        std::sync::OnceLock::new();
    INFLIGHT.get_or_init(|| Mutex::new(std::collections::HashSet::new()))
}

impl KaggleKindGuard {
    fn try_acquire(key: &str) -> Option<Self> {
        let norm = key.replace('/', "\\").to_ascii_lowercase();
        let mut set = kaggle_inflight_kinds()
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if set.insert(norm.clone()) {
            Some(Self { key: norm })
        } else {
            None
        }
    }

    fn try_acquire_path(path: &Path) -> Option<Self> {
        Self::try_acquire(&path.to_string_lossy())
    }
}

impl Drop for KaggleKindGuard {
    fn drop(&mut self) {
        let mut set = kaggle_inflight_kinds()
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        set.remove(&self.key);
    }
}

const STALE_FINISHED_TTL_SECS: f64 = 24.0 * 3600.0;
const STALE_ANY_TTL_SECS: f64 = 48.0 * 3600.0;

fn now_unix_secs() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

fn is_finished_status(status: &str) -> bool {
    matches!(status, "COMPLETE" | "ERROR" | "CANCELLED")
}

fn should_auto_prune_kaggle_job(zaman: f64, now_secs: f64, status: &str) -> bool {
    if zaman <= 0.0 || now_secs <= zaman {
        return false;
    }
    let age = now_secs - zaman;
    if age > STALE_ANY_TTL_SECS {
        return true;
    }
    is_finished_status(status) && age > STALE_FINISHED_TTL_SECS
}

fn persist_job_status(path: &Path, v: &mut Value, status: &str, status_raw: &str) {
    if status.is_empty() || status == "UNKNOWN" {
        return;
    }
    if let Some(obj) = v.as_object_mut() {
        obj.insert("last_status".to_string(), json!(status));
        if !status_raw.is_empty() {
            obj.insert("last_status_raw".to_string(), json!(status_raw));
        }
        obj.insert("last_checked_at".to_string(), json!(now_unix_secs()));
        if let Ok(serialized) = serde_json::to_string(v) {
            let _ = atomic_write_json(path, &serialized);
        }
    }
}

static KAGGLE_LIVE_SEMAPHORE: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
const KAGGLE_LIVE_COOLDOWN_SECS: f64 = 15.0;

pub(super) async fn api_kaggle_pending(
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
                let kind = normalize_kaggle_kind(
                    path.file_stem().and_then(|s| s.to_str()).unwrap_or(""),
                );
                if !ALLOWED_KAGGLE_KINDS.contains(&kind.as_str()) {
                    continue;
                }
                let Ok(raw) = fs::read_to_string(&path) else {
                    continue;
                };
                let Ok(mut v) = serde_json::from_str::<Value>(&raw) else {
                    continue;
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
                    let mut cmd = build_kaggle_cmd(&root_dir, &["kernels", "status", &kimlik]);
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
                            persist_job_status(&path, &mut v, &status, &status_raw);
                        }
                    }
                }
                if should_auto_prune_kaggle_job(zaman, now_secs, &status) {
                    if fs::remove_file(&path).is_ok() {
                        pruned += 1;
                    }
                    continue;
                }
                jobs.push(json!({
                    "kind": kind,
                    "kimlik": kimlik,
                    "hedef": hedef,
                    "zaman": zaman,
                    "status": status,
                    "status_raw": status_raw,
                    "checked_at": checked_at,
                }));
            }
        }
        json!({ "ok": true, "live": live, "pruned": pruned, "jobs": jobs })
    })
    .await
    .unwrap_or_else(|_| json!({ "ok": false, "jobs": [] }));
    Json(res)
}

pub(super) async fn api_kaggle_dismiss(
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
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "Temizlenecek Kaggle iş türü belirtilmedi." })),
        )
            .into_response();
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

pub(super) async fn api_kaggle_resume(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Response {
    let kind = normalize_kaggle_kind(body.get("kind").and_then(|v| v.as_str()).unwrap_or(""));
    if !ALLOWED_KAGGLE_KINDS.contains(&kind.as_str()) {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "Geçersiz Kaggle üretim türü." })),
        )
            .into_response();
    }
    let uret_py = state
        .paths
        .data_dir
        .join("beceriler")
        .join("uretim")
        .join("uret.py");
    if !uret_py.exists() {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({ "ok": false, "error": "uret.py bulunamadı." })),
        )
            .into_response();
    }
    let pending_file = state
        .paths
        .data_dir
        .join("veri")
        .join("uretim-bekleyen")
        .join(format!("{kind}.json"));
    if !pending_file.exists() {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({ "ok": false, "error": "Bu tür için bekleyen Kaggle işi yok." })),
        )
            .into_response();
    }

    // Önce canlı durumu kontrol et; COMPLETE değilse hemen bilgi ver (UI'ı kilitleme)
    let kimlik = tokio::fs::read_to_string(&pending_file)
        .await
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v.get("kimlik").and_then(|x| x.as_str()).map(|x| x.to_string()))
        .unwrap_or_default();

    let Some(kind_guard) = KaggleKindGuard::try_acquire_path(&pending_file) else {
        return (
            StatusCode::CONFLICT,
            Json(json!({ "ok": false, "error": "Bu Kaggle üretim türü şu an zaten işleniyor." })),
        )
            .into_response();
    };
    let root_dir = state.paths.root.clone();
    let kind_owned = kind.clone();
    let res = tokio::task::spawn_blocking(move || {
        let _guard = kind_guard;
        if is_valid_kaggle_kimlik(&kimlik) {
            let mut st_cmd = build_kaggle_cmd(&root_dir, &["kernels", "status", &kimlik]);
            if let Ok(out) = run_cmd_with_timeout(&mut st_cmd, Duration::from_secs(25)) {
                let txt = format!(
                    "{}{}",
                    String::from_utf8_lossy(&out.stdout),
                    String::from_utf8_lossy(&out.stderr)
                );
                let parsed = parse_kaggle_status(&txt);
                if parsed == "QUEUED" || parsed == "RUNNING" {
                    return json!({
                        "ok": false,
                        "status": parsed,
                        "error": format!("İş henüz tamamlanmadı ({parsed}). Bitince indirilebilir.")
                    });
                }
                if parsed == "ERROR" || parsed == "CANCELLED" {
                    return json!({
                        "ok": false,
                        "status": parsed,
                        "error": format!("Kaggle işi başarısız veya iptal edildi ({parsed}); devam/indirme yapılamaz.")
                    });
                }
            }
        }
        let mut cmd = StdCommand::new(find_python_exe(&root_dir));
        cmd.arg("-s").arg(&uret_py).arg("devam").arg(&kind_owned);
        if let Some(dir) = uret_py.parent() {
            cmd.current_dir(dir);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }
        match run_cmd_with_timeout(&mut cmd, Duration::from_secs(180)) {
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
            Err(e) => json!({ "ok": false, "error": format!("uret.py çalıştırılamadı: {e}") }),
        }
    })
    .await
    .unwrap_or_else(|e| json!({ "ok": false, "error": e.to_string() }));

    Json(res).into_response()
}

fn resolve_kaggle_session_id(v: &Value) -> Option<String> {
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

fn session_exists_in_db(db_path: &Path, sid: &str) -> bool {
    if !db_path.exists() || sid.trim().is_empty() {
        return false;
    }
    let Ok(conn) = open_sqlite_ro(db_path) else {
        return false;
    };
    conn.query_row(
        "SELECT 1 FROM sessions WHERE id = ?1 LIMIT 1",
        params![sid],
        |r| r.get::<_, i64>(0),
    )
    .is_ok()
}

static KAGGLE_STARTUP_NOTIFIER_RAN: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

fn mark_job_notified(path: &Path, v: &mut Value) -> bool {
    if let Some(obj) = v.as_object_mut() {
        obj.insert("notified_at".to_string(), json!(now_unix_secs()));
        if let Ok(serialized) = serde_json::to_string(v) {
            return atomic_write_json(path, &serialized);
        }
    }
    false
}

#[cfg(test)]
fn collect_kaggle_startup_notifications_with<FStatus, FDownload>(
    pending_dir: &Path,
    session_db: &Path,
    now_secs: f64,
    check_status: FStatus,
    run_download: FDownload,
) -> Vec<(String, String)>
where
    FStatus: FnMut(&str) -> String,
    FDownload: FnMut(&str) -> (bool, String),
{
    let empty = std::collections::HashSet::new();
    collect_kaggle_startup_notifications_filtered(
        pending_dir,
        session_db,
        now_secs,
        &empty,
        check_status,
        run_download,
    )
}

#[cfg(test)]
fn collect_kaggle_startup_notifications_filtered<FStatus, FDownload>(
    pending_dir: &Path,
    session_db: &Path,
    now_secs: f64,
    busy_sessions: &std::collections::HashSet<String>,
    mut check_status: FStatus,
    mut run_download: FDownload,
) -> Vec<(String, String)>
where
    FStatus: FnMut(&str) -> String,
    FDownload: FnMut(&str) -> (bool, String),
{
    let mut by_session: std::collections::BTreeMap<String, Vec<String>> =
        std::collections::BTreeMap::new();
    let Ok(entries) = fs::read_dir(pending_dir) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("json"))
        .collect();
    files.sort();
    for path in files {
        let kind = normalize_kaggle_kind(
            path.file_stem().and_then(|s| s.to_str()).unwrap_or(""),
        );
        if !ALLOWED_KAGGLE_KINDS.contains(&kind.as_str()) {
            continue;
        }
        let Some(_kind_guard) = KaggleKindGuard::try_acquire_path(&path) else {
            continue;
        };
        let Ok(raw) = fs::read_to_string(&path) else {
            continue;
        };
        let Ok(mut v) = serde_json::from_str::<Value>(&raw) else {
            continue;
        };
        // Tek seferlik bildirim koruması
        if v.get("notified_at").and_then(|x| x.as_f64()).unwrap_or(0.0) > 0.0 {
            continue;
        }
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
        if kimlik.is_empty() {
            continue;
        }
        let status = check_status(&kimlik);
        if status != "UNKNOWN" {
            persist_job_status(&path, &mut v, &status, "");
        }
        if !is_finished_status(&status) {
            // 48 saati geçmiş ölü kayıtları sessizce temizle (sohbete bildirim atma)
            if should_auto_prune_kaggle_job(zaman, now_secs, &status) {
                let _ = fs::remove_file(&path);
            }
            continue;
        }
        // 24 saati geçmiş eski bitmiş işleri sessizce temizle (eski sohbetleri uyandırma)
        if should_auto_prune_kaggle_job(zaman, now_secs, &status) {
            let _ = fs::remove_file(&path);
            continue;
        }

        let sid_opt =
            resolve_kaggle_session_id(&v).filter(|sid| session_exists_in_db(session_db, sid));

        // Oturum şu an aktif akıştaysa bildirimi kaybetmemek için bir sonraki döngüye bırak
        if let Some(ref sid) = sid_opt
            && busy_sessions.contains(sid)
        {
            continue;
        }

        if status == "COMPLETE" {
            let (dl_ok, dl_tail) = run_download(&kind);
            // Tek seferlik garanti: dosya silinemedi veya damgalanamadıysa asla bildirim kuyruğuna ekleme
            let persisted_once = if dl_ok {
                fs::remove_file(&path).is_ok() || mark_job_notified(&path, &mut v)
            } else {
                mark_job_notified(&path, &mut v)
            };
            if persisted_once
                && let Some(sid) = sid_opt {
                    let msg = if dl_ok {
                        format!(
                            "[Kaggle GPU İşi Tamamlandı] tür={kind}, kimlik={kimlik}, hedef={hedef}\nÇıktı açılışta otomatik olarak hedef klasöre indirildi:\n{dl_tail}"
                        )
                    } else {
                        format!(
                            "[Kaggle GPU İşi Tamamlandı] tür={kind}, kimlik={kimlik}, hedef={hedef}\nİş Kaggle'da COMPLETE oldu ancak açılıştaki otomatik indirme tamamlanamadı:\n{dl_tail}"
                        )
                    };
                    by_session.entry(sid).or_default().push(msg);
                }
        } else {
            // ERROR veya CANCELLED: kaydı sil (veya damgala), sohbete tek seferlik bilgi ver
            let persisted_once = fs::remove_file(&path).is_ok() || mark_job_notified(&path, &mut v);
            if persisted_once
                && let Some(sid) = sid_opt {
                    let msg = format!(
                        "[Kaggle GPU İşi Sonlandı] tür={kind}, kimlik={kimlik}, durum={status}"
                    );
                    by_session.entry(sid).or_default().push(msg);
                }
        }
    }

    by_session
        .into_iter()
        .map(|(sid, parts)| {
            let combined = format!(
                "{}\n\nKullanıcıya yukarıdaki Kaggle GPU iş(ler)inin sonucunu kısaca bildir.",
                parts.join("\n\n")
            );
            (sid, combined)
        })
        .collect()
}

fn collect_kaggle_startup_notifications_with_paths<FStatus, FDownload>(
    pending_dir: &Path,
    session_db: &Path,
    now_secs: f64,
    busy_sessions: &std::collections::HashSet<String>,
    mut check_status: FStatus,
    mut run_download: FDownload,
) -> Vec<(String, String, Vec<PathBuf>)>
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

    let mut by_session: BTreeMap<String, (Vec<String>, Vec<PathBuf>)> = BTreeMap::new();
    for path in files {
        let kind = normalize_kaggle_kind(
            path.file_stem().and_then(|s| s.to_str()).unwrap_or(""),
        );
        if !ALLOWED_KAGGLE_KINDS.contains(&kind.as_str()) {
            continue;
        }
        let Ok(raw) = fs::read_to_string(&path) else {
            continue;
        };
        let Ok(mut v) = serde_json::from_str::<Value>(&raw) else {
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
        if status == "COMPLETE" {
            let (dl_ok, dl_tail) = run_download(&kind);
            if mark_job_notified(&path, &mut v)
                && let Some(sid) = sid_opt
            {
                let msg = if dl_ok {
                    format!(
                        "[Kaggle GPU İşi Tamamlandı] tür={kind}, kimlik={kimlik}, hedef={hedef}\nÇıktı açılışta otomatik olarak hedef klasöre indirildi:\n{dl_tail}"
                    )
                } else {
                    format!(
                        "[Kaggle GPU İşi Tamamlandı] tür={kind}, kimlik={kimlik}, hedef={hedef}\nİş Kaggle'da COMPLETE oldu ancak açılıştaki otomatik indirme tamamlanamadı:\n{dl_tail}"
                    )
                };
                let entry = by_session.entry(sid).or_default();
                entry.0.push(msg);
                if dl_ok {
                    entry.1.push(path);
                }
            }
        } else if mark_job_notified(&path, &mut v)
            && let Some(sid) = sid_opt
        {
            let msg = format!(
                "[Kaggle GPU İşi Sonlandı] tür={kind}, kimlik={kimlik}, durum={status}"
            );
            let entry = by_session.entry(sid).or_default();
            entry.0.push(msg);
            entry.1.push(path);
        }
    }

    by_session
        .into_iter()
        .map(|(sid, (parts, paths))| {
            let combined = format!(
                "{}\n\nKullanıcıya yukarıdaki Kaggle GPU iş(ler)inin sonucunu kısaca bildir.",
                parts.join("\n\n")
            );
            (sid, combined, paths)
        })
        .collect()
}

fn is_any_model_backend_ready(state: &AppState) -> bool {
    minus_agent::cloud::get_active_cloud_provider(&state.paths.data_dir).is_some()
        || port_open(state.paths.strata_port)
        || port_open(state.paths.llama_port)
        || port_open(state.paths.agent_api_port)
}

async fn wait_for_any_model_ready(state: &AppState, max_wait: Duration) -> bool {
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

pub(super) async fn dispatch_kaggle_startup_notifications_with<FStatus, FDownload>(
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
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .filter_map(|(sid, job)| {
            let running = job.inner.lock().map(|g| !g.done).unwrap_or(false);
            if running { Some(sid.clone()) } else { None }
        })
        .collect();
    let session_db = state.paths.session_db.clone();
    let notifications: Vec<(String, String, Vec<PathBuf>)> = tokio::task::spawn_blocking(move || {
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

    let auth_token = {
        let cfg = crate::v4::auth_mw::global_auth_config()
            .read()
            .unwrap_or_else(|e| e.into_inner());
        if cfg.enabled {
            cfg.api_keys.iter().find(|k| !k.trim().is_empty()).cloned()
        } else {
            None
        }
    };
    let port = actual_web_port().unwrap_or(state.paths.web_port);
    let mut sent = 0usize;
    for (sid, msg, paths_to_delete) in notifications {
        let is_streaming_now = state
            .active_streams
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&sid)
            .map(|j| j.inner.lock().map(|g| !g.done).unwrap_or(false))
            .unwrap_or(false);
        if is_streaming_now {
            continue;
        }
        let url = format!(
            "http://127.0.0.1:{}/api/sessions/{}/send",
            port, sid
        );
        let payload = json!({
            "content": msg,
            "web_enabled": false,
            "reasoning_effort": "low"
        });
        let mut req = state.http.post(&url).json(&payload);
        if let Some(ref tok) = auth_token {
            req = req.bearer_auth(tok);
        }
        match req.send().await {
            Ok(resp) if resp.status().is_success() => {
                sent += 1;
                for p in paths_to_delete {
                    let _ = fs::remove_file(p);
                }
            }
            Ok(resp) => {
                eprintln!("[minus] kaggle bildirim HTTP {} ({sid})", resp.status());
            }
            Err(e) => {
                eprintln!("[minus] kaggle bildirim hatası ({sid}): {e}");
            }
        }
    }
    sent
}

/// Uygulama açıldığında ve bekleyen Kaggle GPU işi varken her 60 saniyede bir durumu kontrol eder.
/// Son durumu diske kaydeder; biten iş varsa çıktıyı indirip başlatıldığı sohbette modele tek seferlik bildirir.
pub(super) fn spawn_kaggle_startup_notifier(state: Arc<AppState>) {
    if env::var("MINUS_SKIP_KAGGLE_STARTUP_CHECK").unwrap_or_default() == "1"
        || env::var("JARVIS_SKIP_KAGGLE_STARTUP_CHECK").unwrap_or_default() == "1"
    {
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
                        dl_cmd.creation_flags(0x0800_0000);
                    }
                    match run_cmd_with_timeout(&mut dl_cmd, Duration::from_secs(180)) {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn make_test_session_db(dir: &Path, session_ids: &[&str]) -> PathBuf {
        let db_path = dir.join("sessions.db");
        let conn = rusqlite::Connection::open(&db_path).unwrap();
        conn.execute(
            "CREATE TABLE sessions (id TEXT PRIMARY KEY, title TEXT)",
            [],
        )
        .unwrap();
        for sid in session_ids {
            conn.execute(
                "INSERT INTO sessions (id, title) VALUES (?1, 'Test')",
                params![sid],
            )
            .unwrap();
        }
        db_path
    }

    #[test]
    fn t2_15_p2_1_kaggle_kind_handles_turkish_dotted_i() {
        assert_eq!(normalize_kaggle_kind(" İSKELET "), "iskelet");
        assert_eq!(normalize_kaggle_kind("MUZİK"), "muzik");
        assert_eq!(normalize_kaggle_kind("VİDEO"), "video");
        assert!(ALLOWED_KAGGLE_KINDS.contains(&normalize_kaggle_kind("İSKELET").as_str()));
        assert_eq!(minus_core::fold_tr_lower("İSTANBUL"), "istanbul");
        assert_eq!(minus_core::fold_tr_lower("İPTAL"), "iptal");
    }

    #[test]
    fn auto_prune_clears_stale_finished_and_expired_jobs_only() {
        let now = 2_000_000.0;
        assert!(!should_auto_prune_kaggle_job(now - 7200.0, now, "COMPLETE"));
        assert!(!should_auto_prune_kaggle_job(now - 3600.0, now, "QUEUED"));
        assert!(should_auto_prune_kaggle_job(now - 25.0 * 3600.0, now, "COMPLETE"));
        assert!(should_auto_prune_kaggle_job(now - 25.0 * 3600.0, now, "ERROR"));
        assert!(should_auto_prune_kaggle_job(now - 25.0 * 3600.0, now, "CANCELLED"));
        assert!(!should_auto_prune_kaggle_job(now - 25.0 * 3600.0, now, "PENDING"));
        assert!(should_auto_prune_kaggle_job(now - 49.0 * 3600.0, now, "PENDING"));
    }

    #[test]
    fn resolve_kaggle_session_id_prefers_explicit_and_falls_back_to_hedef() {
        let explicit = json!({
            "session_id": "sess-explicit-1",
            "hedef": r"C:\Users\serve\Minus\calismalar\sohbetler\other-sid\medya"
        });
        assert_eq!(resolve_kaggle_session_id(&explicit).as_deref(), Some("sess-explicit-1"));

        let from_hedef = json!({
            "hedef": r"C:\Users\serve\Minus\calismalar\sohbetler\1a2bcdf9887-6878-0\medya\model3d-cikti"
        });
        assert_eq!(resolve_kaggle_session_id(&from_hedef).as_deref(), Some("1a2bcdf9887-6878-0"));

        let none = json!({ "hedef": r"C:\Users\serve\Minus\data\veri\kaggle-tum-test" });
        assert_eq!(resolve_kaggle_session_id(&none), None);
    }

    #[test]
    fn startup_notifier_is_strictly_one_time_merges_same_session_and_never_sabotages_chats() {
        let tmp = std::env::temp_dir().join(format!(
            "minus_kaggle_startup_test_{}_{}",
            std::process::id(),
            now_unix_secs() as u64
        ));
        let _ = fs::remove_dir_all(&tmp);
        let pending = tmp.join("uretim-bekleyen");
        fs::create_dir_all(&pending).unwrap();
        let db = make_test_session_db(&tmp, &["sess-a", "sess-b", "sess-c"]);
        let now = 2_000_000.0;

        // 1 & 2: Two completed jobs in SAME session (sess-a) -> must merge into 1 single message
        fs::write(
            pending.join("gorsel.json"),
            json!({
                "kimlik": "u/gorsel",
                "hedef": r"C:\Minus\calismalar\sohbetler\sess-a\medya\g",
                "zaman": now - 600.0,
                "session_id": "sess-a"
            })
            .to_string(),
        )
        .unwrap();
        fs::write(
            pending.join("muzik.json"),
            json!({
                "kimlik": "u/muzik",
                "hedef": r"C:\Minus\calismalar\sohbetler\sess-a\medya\m",
                "zaman": now - 500.0
            })
            .to_string(),
        )
        .unwrap();

        // 3: Complete job whose download FAILS (sess-b) -> stamped notified_at, 1 message, never repeats
        fs::write(
            pending.join("video.json"),
            json!({
                "kimlik": "u/video",
                "hedef": r"C:\Minus\calismalar\sohbetler\sess-b\medya\v",
                "zaman": now - 400.0,
                "session_id": "sess-b"
            })
            .to_string(),
        )
        .unwrap();

        // 4: Still QUEUED job (sess-c) -> untouched, 0 messages
        fs::write(
            pending.join("model3d.json"),
            json!({
                "kimlik": "u/model3d",
                "hedef": r"C:\Minus\calismalar\sohbetler\sess-c\medya\m3d",
                "zaman": now - 300.0,
                "session_id": "sess-c"
            })
            .to_string(),
        )
        .unwrap();

        // 5: Deleted session -> must NOT produce notification, file still cleaned up
        fs::write(
            pending.join("ses.json"),
            json!({
                "kimlik": "u/ses",
                "hedef": r"C:\Minus\calismalar\sohbetler\deleted-sess\medya\s",
                "zaman": now - 200.0,
                "session_id": "deleted-sess"
            })
            .to_string(),
        )
        .unwrap();

        // 6: Stale >24h completed job -> silently pruned, 0 notifications (never wakes old chat)
        fs::write(
            pending.join("iskelet.json"),
            json!({
                "kimlik": "u/iskelet",
                "hedef": r"C:\Minus\calismalar\sohbetler\sess-c\medya\isk",
                "zaman": now - 26.0 * 3600.0,
                "session_id": "sess-c"
            })
            .to_string(),
        )
        .unwrap();

        // 7: Offline / UNKNOWN status -> untouched, 0 notifications
        fs::write(
            pending.join("hareket.json"),
            json!({
                "kimlik": "u/hareket",
                "hedef": r"C:\Minus\calismalar\sohbetler\sess-c\medya\h",
                "zaman": now - 100.0,
                "session_id": "sess-c"
            })
            .to_string(),
        )
        .unwrap();

        let status_fn = |kimlik: &str| -> String {
            match kimlik {
                "u/gorsel" | "u/muzik" | "u/video" | "u/ses" | "u/iskelet" => "COMPLETE".into(),
                "u/model3d" => "QUEUED".into(),
                _ => "UNKNOWN".into(),
            }
        };
        let dl_fn = |kind: &str| -> (bool, String) {
            if kind == "video" {
                (false, "network timeout".into())
            } else {
                (true, format!("{kind} saved"))
            }
        };

        // Pass 1: First startup
        let msgs1 = collect_kaggle_startup_notifications_with(&pending, &db, now, status_fn, dl_fn);
        assert_eq!(msgs1.len(), 2, "Only sess-a (merged) and sess-b should be notified: {msgs1:?}");
        assert_eq!(msgs1[0].0, "sess-a");
        assert!(msgs1[0].1.contains("tür=gorsel") && msgs1[0].1.contains("tür=muzik"));
        assert_eq!(msgs1[1].0, "sess-b");
        assert!(msgs1[1].1.contains("tür=video") && msgs1[1].1.contains("tamamlanamadı"));

        // Verify files state after Pass 1
        assert!(!pending.join("gorsel.json").exists(), "downloaded job removed");
        assert!(!pending.join("muzik.json").exists(), "downloaded job removed");
        assert!(!pending.join("ses.json").exists(), "deleted-session job removed");
        assert!(!pending.join("iskelet.json").exists(), "stale >24h job pruned silently");
        assert!(pending.join("model3d.json").exists(), "QUEUED job preserved");
        assert!(pending.join("hareket.json").exists(), "UNKNOWN job preserved");
        assert!(pending.join("video.json").exists(), "failed-download job kept with notified_at");
        let vid_v: Value =
            serde_json::from_str(&fs::read_to_string(pending.join("video.json")).unwrap()).unwrap();
        assert!(vid_v.get("notified_at").and_then(|x| x.as_f64()).unwrap_or(0.0) > 0.0);

        // Pass 2: Second startup (restart) -> MUST produce ZERO notifications (strictly one-time!)
        let msgs2 = collect_kaggle_startup_notifications_with(&pending, &db, now + 60.0, status_fn, dl_fn);
        assert!(msgs2.is_empty(), "Second startup must never re-notify: {msgs2:?}");
    }

    #[test]
    fn parse_kaggle_status_ignores_slug_false_positives() {
        assert_eq!(
            parse_kaggle_status("user/my-complete-error-model has status \"RUNNING\""),
            "RUNNING"
        );
        assert_eq!(
            parse_kaggle_status("Warning: deprecated error flag\nuser/slug has status \"KernelWorkerStatus.COMPLETE\""),
            "COMPLETE"
        );
        assert_eq!(
            parse_kaggle_status("user/cancel-test has status \"QUEUED\""),
            "QUEUED"
        );
        assert_eq!(
            parse_kaggle_status("user/slug has status \"ERROR\""),
            "ERROR"
        );
        assert_eq!(
            parse_kaggle_status("random warning about complete failure without status"),
            "UNKNOWN"
        );
    }

    #[test]
    fn kaggle_kind_guard_prevents_concurrent_same_kind() {
        let g1 = KaggleKindGuard::try_acquire("test_kind_lock");
        assert!(g1.is_some());
        assert!(KaggleKindGuard::try_acquire("test_kind_lock").is_none());
        drop(g1);
        assert!(KaggleKindGuard::try_acquire("test_kind_lock").is_some());
    }

    #[test]
    fn streaming_session_defers_kaggle_notification_without_dropping_file() {
        let tmp = std::env::temp_dir().join(format!("minus_kaggle_busy_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let pending = tmp.join("pending");
        fs::create_dir_all(&pending).unwrap();
        let db = tmp.join("sessions.db");
        let conn = rusqlite::Connection::open(&db).unwrap();
        conn.execute("CREATE TABLE sessions (id TEXT PRIMARY KEY)", []).unwrap();
        conn.execute("INSERT INTO sessions (id) VALUES ('sess-live')", []).unwrap();
        drop(conn);

        let now = 1_700_000_000.0;
        fs::write(
            pending.join("gorsel.json"),
            json!({
                "kimlik": "u/gorsel",
                "hedef": r"C:\Minus\out",
                "zaman": now - 30.0,
                "session_id": "sess-live"
            })
            .to_string(),
        )
        .unwrap();

        let mut busy = std::collections::HashSet::new();
        busy.insert("sess-live".to_string());

        let msgs1 = collect_kaggle_startup_notifications_filtered(
            &pending,
            &db,
            now,
            &busy,
            |_| "COMPLETE".into(),
            |_| (true, "ok".into()),
        );
        assert!(msgs1.is_empty(), "Busy session must defer notification");
        assert!(pending.join("gorsel.json").exists(), "Job file must NOT be deleted while session is busy");

        busy.clear();
        let msgs2 = collect_kaggle_startup_notifications_filtered(
            &pending,
            &db,
            now + 60.0,
            &busy,
            |_| "COMPLETE".into(),
            |_| (true, "ok".into()),
        );
        assert_eq!(msgs2.len(), 1, "Deferred notification must fire once session is idle");
        assert!(!pending.join("gorsel.json").exists());
        let _ = fs::remove_dir_all(&tmp);
    }
}

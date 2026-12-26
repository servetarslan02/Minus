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

fn find_kaggle_exe() -> String {
    let jarvis_kaggle = r"C:\Users\serve\Jarvis\araclar\uv\bin\kaggle.exe";
    if Path::new(jarvis_kaggle).exists() {
        return jarvis_kaggle.to_string();
    }
    "kaggle".to_string()
}

fn find_python_exe() -> String {
    let local_py = r"C:\Users\serve\AppData\Local\Python\bin\python.exe";
    if Path::new(local_py).exists() {
        return local_py.to_string();
    }
    "python".to_string()
}

fn parse_kaggle_status(raw: &str) -> &'static str {
    let up = raw.to_ascii_uppercase();
    if up.contains("COMPLETE") {
        "COMPLETE"
    } else if up.contains("RUNNING") {
        "RUNNING"
    } else if up.contains("QUEUED") {
        "QUEUED"
    } else if up.contains("ERROR") {
        "ERROR"
    } else if up.contains("CANCEL") {
        "CANCELLED"
    } else {
        "UNKNOWN"
    }
}

pub(super) async fn api_kaggle_pending(
    State(state): State<Arc<AppState>>,
    Query(q): Query<HashMap<String, String>>,
) -> Json<Value> {
    let live = q.get("live").map(|v| v == "1" || v == "true").unwrap_or(false);
    let pending_dir = state.paths.data_dir.join("veri").join("uretim-bekleyen");
    let res = tokio::task::spawn_blocking(move || {
        let mut jobs = Vec::new();
        if let Ok(entries) = fs::read_dir(&pending_dir) {
            let mut files: Vec<PathBuf> = entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("json"))
                .collect();
            files.sort();
            let kaggle_exe = find_kaggle_exe();
            for path in files {
                let kind = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
                    .to_string();
                let Ok(raw) = fs::read_to_string(&path) else {
                    continue;
                };
                let Ok(v) = serde_json::from_str::<Value>(&raw) else {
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
                let mut status = "PENDING".to_string();
                let mut status_raw = String::new();
                if live && !kimlik.is_empty() {
                    let mut cmd = StdCommand::new(&kaggle_exe);
                    cmd.args(["kernels", "status", &kimlik]);
                    #[cfg(windows)]
                    {
                        use std::os::windows::process::CommandExt;
                        cmd.creation_flags(0x0800_0000);
                    }
                    if let Ok(out) = cmd.output() {
                        let txt = format!(
                            "{}{}",
                            String::from_utf8_lossy(&out.stdout),
                            String::from_utf8_lossy(&out.stderr)
                        );
                        status = parse_kaggle_status(&txt).to_string();
                        status_raw = txt.lines().last().unwrap_or("").trim().to_string();
                    }
                }
                jobs.push(json!({
                    "kind": kind,
                    "kimlik": kimlik,
                    "hedef": hedef,
                    "zaman": zaman,
                    "status": status,
                    "status_raw": status_raw,
                }));
            }
        }
        json!({ "ok": true, "live": live, "jobs": jobs })
    })
    .await
    .unwrap_or_else(|_| json!({ "ok": false, "jobs": [] }));
    Json(res)
}

pub(super) async fn api_kaggle_resume(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Response {
    let kind = body
        .get("kind")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_lowercase();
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
    let kimlik = fs::read_to_string(&pending_file)
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v.get("kimlik").and_then(|x| x.as_str()).map(|x| x.to_string()))
        .unwrap_or_default();

    let kind_owned = kind.clone();
    let res = tokio::task::spawn_blocking(move || {
        if !kimlik.is_empty() {
            let mut st_cmd = StdCommand::new(find_kaggle_exe());
            st_cmd.args(["kernels", "status", &kimlik]);
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                st_cmd.creation_flags(0x0800_0000);
            }
            if let Ok(out) = st_cmd.output() {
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
            }
        }
        let mut cmd = StdCommand::new(find_python_exe());
        cmd.arg("-I").arg(&uret_py).arg("devam").arg(&kind_owned);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }
        match cmd.output() {
            Ok(out) => {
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

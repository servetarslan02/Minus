use axum::{
    extract::{Extension, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use minus_agent::AppState;
use super::auth_mw::Caller;
use minus_auth::{start_cloudflare_tunnel, RemoteAuthConfig};
use minus_browser::{launch_cdp_browser, ResearchStore};
use minus_eval::run_core_eval_suite;
use minus_mcp_server::handle_mcp_jsonrpc_full;
use minus_rag::RagStore;
use minus_tools::sandbox::run_git_readonly;
use serde_json::{json, Value};
use std::path::Path;
use std::{path::PathBuf, sync::Arc};
pub async fn api_browser_cdp_start(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Json<Value> {
    let port = body
        .get("cdp_port")
        .or_else(|| body.get("port"))
        .and_then(|v| v.as_u64())
        .and_then(|p| u16::try_from(p).ok())
        .filter(|&p| p > 0)
        .unwrap_or(9222);
    if !(9222..=9299).contains(&port) {
        return Json(json!({
            "ok": false,
            "port": port,
            "error": format!("Geçersiz CDP portu ({port}): yalnızca 9222-9299 aralığına izin verilir.")
        }));
    }
    let profile_dir = state.paths.data_dir.join("veri").join("cdp-profile");
    let sup = state.supervisor.clone();
    let res = tokio::task::spawn_blocking(move || launch_cdp_browser(&sup, &profile_dir, port))
        .await
        .unwrap_or_else(|e| json!({ "ok": false, "error": e.to_string() }));
    Json(res)
}

pub async fn api_research_list(State(state): State<Arc<AppState>>) -> Json<Value> {
    let data_dir = state.paths.data_dir.clone();
    let runs = tokio::task::spawn_blocking(move || {
        let store = ResearchStore::new(&data_dir);
        store.list_runs(30)
    })
    .await
    .unwrap_or_default();
    Json(json!({ "ok": true, "runs": runs }))
}

fn redact_git_url_creds(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(pos) = rest.find("://") {
        let scheme_end = pos + 3;
        out.push_str(&rest[..scheme_end]);
        rest = &rest[scheme_end..];
        let seg_end = rest.find(['/', '\r', '\n', ' ', '\t']).unwrap_or(rest.len());
        let authority = &rest[..seg_end];
        if let Some(at_pos) = authority.rfind('@') {
            out.push_str("***@");
            out.push_str(&authority[at_pos + 1..]);
        } else {
            out.push_str(authority);
        }
        rest = &rest[seg_end..];
    }
    out.push_str(rest);
    out
}

fn has_symlink_ancestor(path: &Path, stop_at: &Path) -> bool {
    let mut cur = path;
    loop {
        if let Ok(meta) = std::fs::symlink_metadata(cur)
            && meta.file_type().is_symlink()
        {
            return true;
        }
        if cur == stop_at {
            break;
        }
        match cur.parent() {
            Some(p) if p != cur => cur = p,
            _ => break,
        }
    }
    false
}

pub async fn api_project_git(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Json<Value> {
    let raw_repo = body
        .get("path")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| {
            let p = PathBuf::from(s);
            if p.is_absolute() { p } else { state.paths.root.join(p) }
        })
        .unwrap_or_else(|| state.paths.root.clone());
    if crate::server::is_protected_windows_path(&raw_repo) {
        return Json(json!({ "ok": false, "error": "Güvenlik engeli: korumalı sistem dizininde git çalıştırılamaz." }));
    }
    if has_symlink_ancestor(&raw_repo, &state.paths.root) {
        return Json(json!({ "ok": false, "error": "Güvenlik engeli: sembolik bağ (symlink) içeren yolda git çalıştırılamaz." }));
    }
    let Ok(canon_root) = std::fs::canonicalize(&state.paths.root) else {
        return Json(json!({ "ok": false, "error": "Çalışma alanı kökü çözülemedi." }));
    };
    let Ok(repo) = std::fs::canonicalize(&raw_repo) else {
        return Json(json!({ "ok": false, "error": "Geçerli bir proje klasörü bulunamadı." }));
    };
    if !repo.starts_with(&canon_root) || crate::server::is_protected_windows_path(&repo) {
        return Json(json!({ "ok": false, "error": "Güvenlik engeli: git yalnızca çalışma alanı kökü içinde çalıştırılabilir." }));
    }
    if !repo.is_dir() {
        return Json(json!({ "ok": false, "error": "Geçerli bir proje klasörü bulunamadı." }));
    }
    let op = body.get("op").and_then(|v| v.as_str()).unwrap_or("status");
    let args: Vec<&'static str> = match op {
        "status" => vec!["status", "--short", "--branch"],
        "diff" => vec!["diff", "--stat"],
        "log" => vec!["log", "-n", "15", "--oneline"],
        "branch" => vec!["branch", "--list"],
        _ => return Json(json!({ "ok": false, "error": "Sadece status/diff/log/branch desteklenir." })),
    };
    let mut res = tokio::task::spawn_blocking(move || run_git_readonly(&repo, &args))
        .await
        .unwrap_or_else(|e| json!({ "ok": false, "error": e.to_string() }));
    if let Some(obj) = res.as_object_mut() {
        for key in ["stdout", "stderr", "output", "error"] {
            if let Some(s) = obj.get(key).and_then(|v| v.as_str()).map(redact_git_url_creds) {
                obj.insert(key.to_string(), json!(s));
            }
        }
    }
    Json(res)
}

pub async fn api_mcp_server_endpoint(
    State(state): State<Arc<AppState>>,
    Json(req): Json<Value>,
) -> Response {
    // JSON-RPC 2.0 bildirimlerine (`id` alanı olmayan `notifications/*`) 202 Accepted boş yanıt dönülür.
    if req.is_object() && req.get("id").is_none() {
        return StatusCode::ACCEPTED.into_response();
    }
    let paths = state.paths.clone();
    let is_mem_write = req.pointer("/method").and_then(|v| v.as_str()) == Some("tools/call")
        && matches!(
            req.pointer("/params/name").and_then(|v| v.as_str()),
            Some("memory_add")
        );
    let res = tokio::task::spawn_blocking(move || {
        let rag = RagStore::new(&paths.data_dir);
        handle_mcp_jsonrpc_full(
            &req,
            &paths.data_dir,
            &paths.memory_db,
            &paths.notes_dir,
            &paths.skills_dir,
            &rag,
        )
    })
    .await
    .unwrap_or_else(|e| json!({ "jsonrpc": "2.0", "error": { "code": -32603, "message": e.to_string() } }));
    if is_mem_write {
        crate::memory::index_in_background(crate::memory::Memory::new(&state.paths));
    }
    Json(res).into_response()
}

fn build_capabilities_payload(cfg: &RemoteAuthConfig, caller: Caller, headers: &HeaderMap) -> Value {
    let authorized = if caller == Caller::Local {
        true
    } else {
        let api_key = headers.get("x-api-key").and_then(|v| v.to_str().ok());
        let auth = headers.get("authorization").and_then(|v| v.to_str().ok());
        cfg.authorize(api_key, auth).is_ok()
    };
    if !authorized {
        // Uzaktan/LAN erişimi açıkken kimliksiz isteklerde iç güvenlik yapılandırmasını sızdırma.
        return json!({
            "ok": true,
            "remote_auth_enabled": cfg.enabled
        });
    }
    json!({
        "ok": true,
        "remote_auth_enabled": cfg.enabled,
        "bind_lan": cfg.bind_lan,
        "disable_tools_remote": cfg.disable_tools_remote,
        "protocols": ["openai_chat", "openai_responses", "anthropic_messages", "mcp_2026_07_28"],
        "features": ["process_supervisor_job_object", "self_kill_guard", "sqlite_gate_wal", "prefix_stable_cache", "tool_healing", "text_loop_guard", "hybrid_rag_rrf", "eval_suite"]
    })
}

pub async fn api_capabilities(caller: Option<Extension<Caller>>, headers: HeaderMap) -> Response {
    let cfg = crate::v4::auth_mw::global_auth_config()
        .read()
        .map(|g| g.clone())
        .unwrap_or_else(|_| RemoteAuthConfig::default());
    let payload = build_capabilities_payload(&cfg, caller.map_or(Caller::Remote, |c| c.0), &headers);
    (
        StatusCode::OK,
        [(axum::http::header::CACHE_CONTROL, "no-store")],
        Json(payload),
    )
        .into_response()
}

/// Yalnızca güvenilir sabit kurulum dizinlerindeki `cloudflared.exe` ikilisini çözer;
/// PATH veya geçerli çalışma dizini (CWD) araması yapmaz (binary planting önlemi).
fn resolve_trusted_cloudflared_exe(runtime_dir: &Path) -> Option<PathBuf> {
    let is_regular_non_symlink = |p: &Path| {
        std::fs::symlink_metadata(p)
            .map(|m| m.is_file() && !m.file_type().is_symlink())
            .unwrap_or(false)
    };
    let runtime_exe = runtime_dir.join("cloudflared.exe");
    if is_regular_non_symlink(&runtime_exe) {
        return Some(runtime_exe);
    }
    let fallbacks = [
        PathBuf::from(r"C:\Program Files (x86)\cloudflared\cloudflared.exe"),
        PathBuf::from(r"C:\Program Files\cloudflared\cloudflared.exe"),
    ];
    for fb in fallbacks {
        if is_regular_non_symlink(&fb) {
            return Some(fb);
        }
    }
    if let Ok(local_app) = std::env::var("LOCALAPPDATA") {
        let winget_link = PathBuf::from(local_app)
            .join("Microsoft")
            .join("WinGet")
            .join("Links")
            .join("cloudflared.exe");
        // WinGet Links bir reparse/app-exec linki olabilir; yalnızca sabit WinGet yolunda is_file kontrolü yapılır.
        if winget_link.is_file() {
            return Some(winget_link);
        }
    }
    None
}

const CLOUDFLARED_URL: &str = "https://github.com/cloudflare/cloudflared/releases/latest/download/cloudflared-windows-amd64.exe";

/// Kurulu değilse Cloudflare'in kendi yayınını `runtime` klasörüne indirir. Yalnızca Cloudflare imzalı dosya kullanılır.
async fn download_cloudflared(runtime_dir: &Path) -> Result<PathBuf, String> {
    use std::io::Write;
    static ONE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _one = ONE.lock().await;
    if let Some(ready) = resolve_trusted_cloudflared_exe(runtime_dir) {
        return Ok(ready);
    }
    std::fs::create_dir_all(runtime_dir).map_err(|e| e.to_string())?;
    let (target, part) = (runtime_dir.join("cloudflared.exe"), runtime_dir.join("cloudflared.indirilen.exe"));
    let result = async {
        let client = reqwest::Client::builder().connect_timeout(std::time::Duration::from_secs(15)).read_timeout(std::time::Duration::from_secs(30)).build().map_err(|e| e.to_string())?;
        let mut reply = client.get(CLOUDFLARED_URL).send().await.and_then(|r| r.error_for_status()).map_err(|e| e.to_string())?;
        let mut file = std::fs::File::create(&part).map_err(|e| e.to_string())?;
        while let Some(chunk) = reply.chunk().await.map_err(|e| e.to_string())? {
            file.write_all(&chunk).map_err(|e| e.to_string())?;
        }
        drop(file);
        let mut check = tokio::process::Command::new("powershell.exe");
        check.args(["-NoProfile", "-NonInteractive", "-Command", "$s = Get-AuthenticodeSignature -LiteralPath $env:MINUS_CHECK_FILE; \"$($s.Status)|$($s.SignerCertificate.Subject)\""]);
        check.env("MINUS_CHECK_FILE", &part).env_remove("PSModulePath").kill_on_drop(true);
        #[cfg(windows)]
        check.creation_flags(0x0800_0000);
        let signed = String::from_utf8_lossy(&check.output().await.map_err(|e| e.to_string())?.stdout).trim().to_string();
        if !is_cloudflare_signature(&signed) {
            return Err(format!("indirilen dosyada geçerli Cloudflare imzası yok ({signed})"));
        }
        std::fs::rename(&part, &target).map_err(|e| e.to_string())
    }
    .await;
    if result.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    result.map(|()| target).map_err(|e| format!("cloudflared indirilemedi: {e}"))
}

fn is_cloudflare_signature(text: &str) -> bool {
    text.split_once('|').is_some_and(|(status, subject)| status == "Valid" && subject.contains("O=\"Cloudflare, Inc.\""))
}

pub async fn api_remote_tunnel_start(
    State(state): State<Arc<AppState>>,
    Json(_body): Json<Value>,
) -> Json<Value> {
    // Güvenlik: istek gövdesinden keyfi binary yolu (cloudflared_exe) çalıştırılmasına izin verilmez.
    // Fail-closed: uzaktan kimlik doğrulama kapalıyken veya API anahtarı yokken dış tünel açılmaz.
    {
        let cfg = crate::v4::auth_mw::global_auth_config()
            .read()
            .unwrap_or_else(|e| e.into_inner());
        if !cfg.enabled || cfg.api_keys.is_empty() {
            return Json(json!({
                "ok": false,
                "error": "Cloudflare tüneli başlatmadan önce uzaktan erişimi açın ve en az 1 API anahtarı oluşturun."
            }));
        }
    }
    let runtime_dir = state.paths.runtime_dir.clone();
    let sup = state.supervisor.clone();
    let web_port = crate::server::actual_web_port().unwrap_or(state.paths.web_port);
    let exe = match download_cloudflared(&runtime_dir).await {
        Ok(exe) => exe,
        Err(error) => return Json(json!({ "ok": false, "error": error })),
    };
    let res = tokio::task::spawn_blocking(move || start_cloudflare_tunnel(&exe, &sup, web_port))
    .await
    .unwrap_or_else(|e| json!({ "ok": false, "error": e.to_string() }));
    if let Some(host) = res["url"].as_str().and_then(|url| url.strip_prefix("https://")) {
        wait_until_published(&state.http, host).await;
    }
    Json(res)
}

/// Yeni tünelin adı yayılana kadar bekler. Erken açılan adresi telefon "yok" diye belleğine alır ve dakikalarca açamaz;
/// bu yüzden soru bu bilgisayarın ad sunucusuna değil, açık ad hizmetlerine sorulur.
async fn wait_until_published(http: &reqwest::Client, host: &str) {
    for turn in 0..25 {
        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
        let service = if turn % 2 == 0 { "https://dns.google/resolve" } else { "https://cloudflare-dns.com/dns-query" };
        let asked = http.get(service).query(&[("name", host), ("type", "A")]).header("accept", "application/dns-json");
        let Ok(reply) = asked.timeout(std::time::Duration::from_secs(4)).send().await else { continue };
        let Ok(text) = reply.text().await else { continue };
        if serde_json::from_str::<Value>(&text).is_ok_and(|v| v["Answer"].as_array().is_some_and(|a| !a.is_empty())) {
            return;
        }
    }
}

pub async fn api_remote_tunnel_status() -> Json<Value> {
    Json(minus_auth::tunnel_status())
}

pub async fn api_remote_tunnel_stop(State(state): State<Arc<AppState>>) -> Json<Value> {
    let stopped = tokio::task::spawn_blocking(move || minus_auth::stop_cloudflare_tunnel(&state.supervisor)).await;
    Json(stopped.unwrap_or_else(|e| json!({ "ok": false, "error": e.to_string() })))
}

pub async fn api_eval_run() -> Json<Value> {
    let started = std::time::Instant::now();
    match tokio::task::spawn_blocking(run_core_eval_suite).await {
        Ok(report) => {
            let ms = started.elapsed().as_millis() as u64;
            if report.passed {
                eprintln!(
                    "[minus-eval] geçti (ms={ms}, healed={}/{})",
                    report.tool_healing_passed, report.tool_healing_total
                );
            } else {
                eprintln!(
                    "[minus-eval] hata tespit edildi (ms={ms}, failures={})",
                    report.failures.len()
                );
            }
            Json(json!({ "ok": true, "report": report }))
        }
        Err(e) => {
            eprintln!("[minus-eval] spawn_blocking hatası: {e}");
            Json(json!({ "ok": false, "error": e.to_string() }))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_files_signed_by_cloudflare_are_run() {
        assert!(is_cloudflare_signature("Valid|CN=\"Cloudflare, Inc.\", O=\"Cloudflare, Inc.\", C=US"));
        assert!(!is_cloudflare_signature("NotSigned|"));
        assert!(!is_cloudflare_signature("HashMismatch|CN=\"Cloudflare, Inc.\", O=\"Cloudflare, Inc.\""));
        assert!(!is_cloudflare_signature("Valid|CN=Baska, O=Baska"));
    }

    #[test]
    fn capabilities_redacts_internal_details_when_remote_unauthenticated() {
        let mut cfg = RemoteAuthConfig { enabled: true, bind_lan: true, ..Default::default() };
        cfg.api_keys.insert(minus_auth::hash_api_key("secret-key-123"));

        let empty_headers = HeaderMap::new();
        let unauth = build_capabilities_payload(&cfg, Caller::Remote, &empty_headers);
        assert_eq!(unauth["ok"], json!(true));
        assert_eq!(unauth["remote_auth_enabled"], json!(true));
        assert!(unauth.get("bind_lan").is_none());
        assert!(unauth.get("features").is_none());
        assert!(unauth.get("protocols").is_none());

        let mut authed_headers = HeaderMap::new();
        authed_headers.insert("x-api-key", "secret-key-123".parse().unwrap());
        let authed = build_capabilities_payload(&cfg, Caller::Remote, &authed_headers);
        assert_eq!(authed["bind_lan"], json!(true));
        assert!(authed.get("features").is_some());
        assert!(build_capabilities_payload(&cfg, Caller::Local, &empty_headers).get("features").is_some(), "bu bilgisayar anahtarsız görür");
    }

    #[test]
    fn resolve_trusted_cloudflared_prefers_runtime_and_ignores_bare_path() {
        let tmp = std::env::temp_dir().join(format!("minus_cf_{}", minus_core::now_ms()));
        std::fs::create_dir_all(&tmp).unwrap();
        let fake_exe = tmp.join("cloudflared.exe");
        std::fs::write(&fake_exe, b"stub").unwrap();
        assert_eq!(resolve_trusted_cloudflared_exe(&tmp), Some(fake_exe));
        let _ = std::fs::remove_dir_all(&tmp);
    }
}

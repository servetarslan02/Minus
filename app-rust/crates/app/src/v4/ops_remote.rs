use super::system::global_self_kill_guard;
use axum::{
    extract::State,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use minus_agent::AppState;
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
    let mcp_mem_add_content = if req.pointer("/method").and_then(|v| v.as_str()) == Some("tools/call")
        && req.pointer("/params/name").and_then(|v| v.as_str()) == Some("memory_add")
    {
        req.pointer("/params/arguments/content")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    } else {
        None
    };
    let is_mem_write = req.pointer("/method").and_then(|v| v.as_str()) == Some("tools/call")
        && matches!(
            req.pointer("/params/name").and_then(|v| v.as_str()),
            Some("memory_add" | "memory_graph_add")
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
    if is_mem_write && res.pointer("/result/isError").and_then(|v| v.as_bool()) != Some(true)
        && let Some(content) = mcp_mem_add_content
            && let Some(txt) = res.pointer("/result/content/0/text").and_then(|v| v.as_str())
                && let Ok(parsed) = serde_json::from_str::<Value>(txt)
                    && let Some(id) = parsed.get("id").and_then(|v| v.as_i64()) {
                        crate::v4::extras::spawn_memory_embedding_for_id(
                            state.http.clone(),
                            state.paths.data_dir.clone(),
                            state.paths.memory_db.clone(),
                            id,
                            content,
                        );
                    }
    Json(res).into_response()
}

fn build_capabilities_payload(cfg: &RemoteAuthConfig, headers: &HeaderMap, skg_active: bool) -> Value {
    let remote_exposed = cfg.enabled || cfg.bind_lan;
    let authorized = if !remote_exposed {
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
        "self_kill_guard_active": skg_active,
        "protocols": ["openai_chat", "openai_responses", "anthropic_messages", "mcp_2026_07_28"],
        "features": ["process_supervisor_job_object", "self_kill_guard", "sqlite_gate_wal", "prefix_stable_cache", "tool_healing", "text_loop_guard", "hybrid_rag_rrf", "eval_suite"]
    })
}

pub async fn api_capabilities(headers: HeaderMap) -> Response {
    let cfg = crate::v4::auth_mw::global_auth_config()
        .read()
        .map(|g| g.clone())
        .unwrap_or_else(|_| RemoteAuthConfig::default());
    let skg_active = global_self_kill_guard()
        .lock()
        .map(|g| g.is_protected_pid(std::process::id()))
        .unwrap_or(false);
    let payload = build_capabilities_payload(&cfg, &headers, skg_active);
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
    let res = tokio::task::spawn_blocking(move || {
        let Some(exe) = resolve_trusted_cloudflared_exe(&runtime_dir) else {
            return json!({
                "ok": false,
                "error": "Güvenilir konumda cloudflared.exe bulunamadı (runtime, Program Files veya WinGet konumuna kurun)."
            });
        };
        start_cloudflare_tunnel(&exe, &sup, web_port)
    })
    .await
    .unwrap_or_else(|e| json!({ "ok": false, "error": e.to_string() }));
    Json(res)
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
    fn capabilities_redacts_internal_details_when_remote_unauthenticated() {
        let mut cfg = RemoteAuthConfig { enabled: true, bind_lan: true, ..Default::default() };
        cfg.api_keys.insert("secret-key-123".to_string());

        let empty_headers = HeaderMap::new();
        let unauth = build_capabilities_payload(&cfg, &empty_headers, true);
        assert_eq!(unauth["ok"], json!(true));
        assert_eq!(unauth["remote_auth_enabled"], json!(true));
        assert!(unauth.get("bind_lan").is_none());
        assert!(unauth.get("features").is_none());
        assert!(unauth.get("protocols").is_none());

        let mut authed_headers = HeaderMap::new();
        authed_headers.insert("x-api-key", "secret-key-123".parse().unwrap());
        let authed = build_capabilities_payload(&cfg, &authed_headers, true);
        assert_eq!(authed["bind_lan"], json!(true));
        assert!(authed.get("features").is_some());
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

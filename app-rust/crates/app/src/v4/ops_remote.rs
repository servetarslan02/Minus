use super::system::global_self_kill_guard;
use axum::{
    extract::State,
    http::StatusCode,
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

pub async fn api_project_git(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Json<Value> {
    let repo = body
        .get("path")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| {
            let p = PathBuf::from(s);
            if p.is_absolute() { p } else { state.paths.root.join(p) }
        })
        .unwrap_or_else(|| state.paths.root.clone());
    if crate::server::is_protected_windows_path(&repo) {
        return Json(json!({ "ok": false, "error": "Güvenlik engeli: korumalı sistem dizininde git çalıştırılamaz." }));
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
    let res = tokio::task::spawn_blocking(move || run_git_readonly(&repo, &args))
        .await
        .unwrap_or_else(|e| json!({ "ok": false, "error": e.to_string() }));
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
    if is_mem_write && res.pointer("/result/isError").and_then(|v| v.as_bool()) != Some(true) {
        crate::server::invalidate_memory_tool_caches(&state);
        if let Some(content) = mcp_mem_add_content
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
    }
    Json(res).into_response()
}

pub async fn api_capabilities() -> Response {
    let cfg = crate::v4::auth_mw::global_auth_config()
        .read()
        .map(|g| g.clone())
        .unwrap_or_else(|_| RemoteAuthConfig::default());
    let skg_active = global_self_kill_guard()
        .lock()
        .map(|g| g.is_protected_pid(std::process::id()))
        .unwrap_or(false);
    (
        StatusCode::OK,
        [(axum::http::header::CACHE_CONTROL, "no-store")],
        Json(json!({
            "ok": true,
            "remote_auth_enabled": cfg.enabled,
            "bind_lan": cfg.bind_lan,
            "disable_tools_remote": cfg.disable_tools_remote,
            "self_kill_guard_active": skg_active,
            "protocols": ["openai_chat", "openai_responses", "anthropic_messages", "mcp_2026_07_28"],
            "features": ["process_supervisor_job_object", "self_kill_guard", "sqlite_gate_wal", "prefix_stable_cache", "tool_healing", "text_loop_guard", "hybrid_rag_rrf", "eval_suite"]
        })),
    )
        .into_response()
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
        let exe = (|| {
            let runtime_exe = runtime_dir.join("cloudflared.exe");
            if runtime_exe.exists() {
                return runtime_exe;
            }
            let fallbacks = [
                PathBuf::from(r"C:\Program Files (x86)\cloudflared\cloudflared.exe"),
                PathBuf::from(r"C:\Program Files\cloudflared\cloudflared.exe"),
            ];
            for fb in fallbacks {
                if fb.exists() {
                    return fb;
                }
            }
            if let Ok(local_app) = std::env::var("LOCALAPPDATA") {
                let winget_link = PathBuf::from(local_app)
                    .join("Microsoft")
                    .join("WinGet")
                    .join("Links")
                    .join("cloudflared.exe");
                if winget_link.exists() {
                    return winget_link;
                }
            }
            if let Some(path_os) = std::env::var_os("PATH") {
                for dir in std::env::split_paths(&path_os) {
                    let cand = dir.join("cloudflared.exe");
                    if cand.is_file() {
                        return cand;
                    }
                }
            }
            PathBuf::from("cloudflared")
        })();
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

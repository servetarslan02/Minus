//! Motor, VRAM offload planlayıcı ve KV-slot kaydet/geri yükle rotaları.

use axum::{
    extract::{Query, State},
    Json,
};
use minus_agent::{
    cloud::get_active_cloud_provider,
    get_strata_api_key, AppState,
};
use minus_core::{port_open, read_active_model_from_yaml};
use minus_engine::{
    plan_offload, restore_llama_kv_slot, save_llama_kv_slot, AdmissionController, BackendKind,
    EngineEndpoint, EngineRouter, HardwareBudget, RouteDecision, TaskClass,
};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    sync::{Arc, OnceLock},
};

pub fn global_admission() -> &'static Arc<AdmissionController> {
    static CTRL: OnceLock<Arc<AdmissionController>> = OnceLock::new();
    CTRL.get_or_init(|| AdmissionController::new(4))
}

fn parse_kv_slot_args(body: &Value) -> Result<(String, u32), String> {
    let sid = body
        .get("session_id")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("default")
        .to_string();
    let slot_id = match body.get("slot_id") {
        None | Some(Value::Null) => 0,
        Some(v) => match v.as_u64().and_then(|n| u32::try_from(n).ok()) {
            Some(n) => n,
            None => {
                return Err(
                    "Geçersiz slot_id: 0 veya pozitif bir tam sayı girin.".to_string(),
                )
            }
        },
    };
    Ok((sid, slot_id))
}

fn list_vram_presets(root: &std::path::Path) -> Vec<Value> {
    let presets_dir = root.join("presets");
    let Ok(rd) = std::fs::read_dir(&presets_dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in rd.flatten() {
        let p = entry.path();
        if p.extension().and_then(|e| e.to_str()).map(|s| s.eq_ignore_ascii_case("json")) != Some(true) {
            continue;
        }
        let Ok(raw) = std::fs::read_to_string(&p) else {
            continue;
        };
        let Ok(v) = serde_json::from_str::<Value>(&raw) else {
            continue;
        };
        let file_name = p.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        out.push(json!({
            "file": file_name,
            "model_name": v.get("model_name").and_then(|x| x.as_str()).unwrap_or(file_name),
            "shape_title": v.get("shape_title").and_then(|x| x.as_str()).unwrap_or(""),
            "arch": v.get("arch").and_then(|x| x.as_str()).unwrap_or(""),
            "note": v.get("_note").and_then(|x| x.as_str()).unwrap_or(""),
        }));
    }
    out.sort_by(|a, b| a["file"].as_str().cmp(&b["file"].as_str()));
    out
}

async fn resolve_kv_target(state: &AppState) -> (String, &'static str, Option<String>) {
    let strata_port = state.paths.strata_port;
    let strata_up = tokio::task::spawn_blocking(move || port_open(strata_port))
        .await
        .unwrap_or(false);
    if strata_up {
        let key = tokio::task::spawn_blocking(get_strata_api_key)
            .await
            .ok()
            .flatten();
        (state.paths.strata_base(), "strata", key)
    } else {
        (state.paths.llama_base(), "llama.cpp", None)
    }
}

fn mask_cloudflare_account_in_url(url: &str) -> String {
    if let Some(idx) = url.find("/accounts/") {
        let prefix = &url[..idx + "/accounts/".len()];
        let rest = &url[idx + "/accounts/".len()..];
        if let Some(slash) = rest.find('/') {
            return format!("{prefix}***{}", &rest[slash..]);
        }
        return format!("{prefix}***");
    }
    url.to_string()
}

/// Yönlendirme hazırlığının sonucu: yanıt hazır ya da uç nokta seçimi gerekiyor.
enum RoutePrep {
    Done(Value),
    Route { router: Box<EngineRouter>, cloud_name: Option<String>, cloud_model: Option<String>, presets: Vec<Value> },
}

pub async fn api_engine_route(
    State(state): State<Arc<AppState>>,
    Query(q): Query<HashMap<String, String>>,
) -> Json<Value> {
    let task_str = q
        .get("task")
        .map(|s| s.trim().to_ascii_lowercase())
        .unwrap_or_else(|| "interactive".to_string());
    let task = match task_str.as_str() {
        "deep_reasoning" | "deep" => TaskClass::DeepReasoning,
        "fast_summary" | "summary" => TaskClass::FastSummary,
        "embedding" | "embed" => TaskClass::Embedding,
        "vision" | "image" => TaskClass::Vision,
        _ => TaskClass::Interactive,
    };
    let paths = state.paths.clone();
    let task_str_bg = task_str.clone();
    let res = tokio::task::spawn_blocking(move || {
        let (active_model, _, _) = read_active_model_from_yaml(&paths.qwen_yaml);
        let mut router = EngineRouter::from_paths(&paths, active_model, get_strata_api_key());
        let embed_cfg = minus_rag::load_embed_config(&paths.data_dir);
        let embed_provider = embed_cfg.provider.trim().to_ascii_lowercase();

        if task == TaskClass::Embedding {
            if embed_provider == "disabled" {
                return RoutePrep::Done(json!({
                    "ok": true,
                    "task": task_str_bg,
                    "selected": Value::Null,
                    "decision": Value::Null,
                    "reason": "Embedding devre dışı (embed-config.json).",
                    "endpoints": router.endpoints
                }));
            }
            if embed_provider != "local" {
                let (ep_name, ep_url, model) = if embed_provider == "cloudflare" {
                    let url = if embed_cfg.cf_account_id.trim().is_empty() {
                        "https://api.cloudflare.com/client/v4/accounts/<account_id>/ai/run".to_string()
                    } else {
                        format!(
                            "https://api.cloudflare.com/client/v4/accounts/***/ai/run/{}",
                            embed_cfg.cf_model.trim()
                        )
                    };
                    ("cloudflare-embed".to_string(), url, embed_cfg.cf_model.clone())
                } else {
                    (
                        format!("embed:{embed_provider}"),
                        embed_cfg.api_url.clone(),
                        embed_cfg.model.clone(),
                    )
                };
                let ep = EngineEndpoint {
                    name: ep_name,
                    kind: BackendKind::OpenAiCompat,
                    base_url: ep_url,
                    api_key: None,
                    priority: 1,
                };
                let decision = RouteDecision {
                    endpoint: ep.clone(),
                    model,
                    reasoning_effort: "off".to_string(),
                    max_tokens: 0,
                };
                let mut endpoints = router.endpoints;
                endpoints.push(ep.clone());
                return RoutePrep::Done(json!({
                    "ok": true,
                    "task": task_str_bg,
                    "selected": ep,
                    "decision": decision,
                    "endpoints": endpoints
                }));
            }
            router.embed_model = Some(embed_cfg.model.clone());
        } else {
            router.embed_model = Some(if embed_provider == "cloudflare" {
                embed_cfg.cf_model.clone()
            } else {
                embed_cfg.model.clone()
            });
        }

        let cloud_cfg = if task != TaskClass::Embedding {
            get_active_cloud_provider(&paths.data_dir)
        } else {
            None
        };
        let cloud_model = cloud_cfg
            .as_ref()
            .map(|c| c.model.clone())
            .filter(|m| !m.trim().is_empty());
        let cloud_name = cloud_cfg.as_ref().map(|c| format!("cloud:{}", c.provider));
        if let Some(cp) = cloud_cfg {
            router.endpoints.push(EngineEndpoint {
                name: format!("cloud:{}", cp.provider),
                kind: BackendKind::OpenAiCompat,
                base_url: mask_cloudflare_account_in_url(&cp.resolved_base_url()),
                api_key: None,
                priority: 3,
            });
        }

        let presets = list_vram_presets(&paths.root);
        RoutePrep::Route { router: Box::new(router), cloud_name, cloud_model, presets }
    })
    .await;
    let res = match res {
        Ok(RoutePrep::Done(early)) => early,
        Ok(RoutePrep::Route { router, cloud_name, cloud_model, presets }) => {
            let mut decision = router.route(&state.paths, task).await;
            if let (Some(d), Some(cname), Some(cmodel)) =
                (&mut decision, &cloud_name, &cloud_model)
                && d.endpoint.name == *cname
            {
                d.model = cmodel.clone();
            }
            let selected = decision.as_ref().map(|d| d.endpoint.clone());
            let reason = if selected.is_none() {
                Some("Aktif yerel motor (strata / llama.cpp) veya bulut sağlayıcı bulunamadı.")
            } else {
                None
            };
            json!({
                "ok": true,
                "task": task_str,
                "selected": selected,
                "decision": decision,
                "reason": reason,
                "endpoints": router.endpoints,
                "presets": presets
            })
        }
        Err(e) => json!({ "ok": false, "error": e.to_string() }),
    };
    Json(res)
}

pub async fn api_engine_offload_plan(Json(body): Json<Value>) -> Json<Value> {
    let model = body.get("model").and_then(|v| v.as_str()).unwrap_or("Qwen4-35B-A3B");
    let size_mib = body.get("model_size_mib").and_then(|v| v.as_u64()).unwrap_or(14_000);
    let vram_total_mib = body.get("vram_total_mib").and_then(|v| v.as_u64()).unwrap_or(12_288);
    let vram_free_mib = body.get("vram_free_mib").and_then(|v| v.as_u64()).unwrap_or(11_000);
    let ram_free_mib = body.get("ram_free_mib").and_then(|v| v.as_u64()).unwrap_or(32_768);

    if size_mib == 0 {
        return Json(json!({
            "ok": false,
            "error": "Model boyutu (MiB) 0'dan büyük olmalıdır."
        }));
    }
    if vram_free_mib > vram_total_mib {
        return Json(json!({
            "ok": false,
            "error": "Boş VRAM (MiB), toplam VRAM'den (MiB) büyük olamaz."
        }));
    }

    let hw = HardwareBudget {
        vram_total_mib,
        vram_free_mib,
        ram_free_mib,
        cpu_cores: std::thread::available_parallelism().map(|n| n.get()).unwrap_or(8),
    };
    Json(json!({ "ok": true, "plan": plan_offload(model, size_mib, &hw) }))
}

pub async fn api_kv_slot_save(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Json<Value> {
    let (sid, slot_id) = match parse_kv_slot_args(&body) {
        Ok(v) => v,
        Err(e) => return Json(json!({ "ok": false, "error": e })),
    };
    let (base, backend, api_key) = resolve_kv_target(&state).await;
    match save_llama_kv_slot(&state.http, &base, slot_id, &sid, api_key.as_deref()).await {
        Ok(v) => Json(json!({ "ok": true, "backend": backend, "slot_id": slot_id, "result": v })),
        Err(e) => Json(json!({ "ok": false, "backend": backend, "slot_id": slot_id, "error": e })),
    }
}

pub async fn api_kv_slot_restore(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Json<Value> {
    let (sid, slot_id) = match parse_kv_slot_args(&body) {
        Ok(v) => v,
        Err(e) => return Json(json!({ "ok": false, "error": e })),
    };
    let (base, backend, api_key) = resolve_kv_target(&state).await;
    match restore_llama_kv_slot(&state.http, &base, slot_id, &sid, api_key.as_deref()).await {
        Ok(v) => Json(json!({ "ok": true, "backend": backend, "slot_id": slot_id, "result": v })),
        Err(e) => Json(json!({ "ok": false, "backend": backend, "slot_id": slot_id, "error": e })),
    }
}

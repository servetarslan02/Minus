//! Motor, VRAM offload planlayıcı ve KV-slot kaydet/geri yükle rotaları.

use axum::{
    extract::{Query, State},
    Json,
};
use minus_agent::{get_strata_api_key, AppState};
use minus_core::read_active_model_from_yaml;
use minus_engine::{
    plan_offload, restore_llama_kv_slot, save_llama_kv_slot, AdmissionController, EngineRouter,
    HardwareBudget, TaskClass,
};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    sync::{Arc, OnceLock},
};

pub fn global_admission() -> &'static Arc<AdmissionController> {
    static CTRL: OnceLock<Arc<AdmissionController>> = OnceLock::new();
    CTRL.get_or_init(|| AdmissionController::new(2))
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
    let res = tokio::task::spawn_blocking(move || {
        let (active_model, _, _) = read_active_model_from_yaml(&paths.qwen_yaml);
        let mut router = EngineRouter::from_paths(&paths, active_model, get_strata_api_key());
        let embed_cfg = minus_rag::load_embed_config(&paths.data_dir);
        router.embed_model = Some(embed_cfg.model);
        let decision = router.route(&paths, task);
        let selected = decision.as_ref().map(|d| d.endpoint.clone());
        json!({
            "ok": true,
            "task": task_str,
            "selected": selected,
            "decision": decision,
            "endpoints": router.endpoints
        })
    })
    .await
    .unwrap_or_else(|e| json!({ "ok": false, "error": e.to_string() }));
    Json(res)
}

pub async fn api_engine_offload_plan(Json(body): Json<Value>) -> Json<Value> {
    let model = body.get("model").and_then(|v| v.as_str()).unwrap_or("Qwen4-35B-A3B");
    let size_mib = body.get("model_size_mib").and_then(|v| v.as_u64()).unwrap_or(14_000);
    let hw = HardwareBudget {
        vram_total_mib: body.get("vram_total_mib").and_then(|v| v.as_u64()).unwrap_or(12_288),
        vram_free_mib: body.get("vram_free_mib").and_then(|v| v.as_u64()).unwrap_or(11_000),
        ram_free_mib: body.get("ram_free_mib").and_then(|v| v.as_u64()).unwrap_or(32_768),
        cpu_cores: std::thread::available_parallelism().map(|n| n.get()).unwrap_or(8),
    };
    Json(json!({ "ok": true, "plan": plan_offload(model, size_mib, &hw) }))
}

pub async fn api_kv_slot_save(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Json<Value> {
    let sid = body.get("session_id").and_then(|v| v.as_str()).unwrap_or("default");
    let slot_id = body
        .get("slot_id")
        .and_then(|v| v.as_u64())
        .and_then(|n| u32::try_from(n).ok())
        .unwrap_or(0);
    match save_llama_kv_slot(&state.http, &state.paths.llama_base(), slot_id, sid).await {
        Ok(v) => Json(json!({ "ok": true, "result": v })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

pub async fn api_kv_slot_restore(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Json<Value> {
    let sid = body.get("session_id").and_then(|v| v.as_str()).unwrap_or("default");
    let slot_id = body
        .get("slot_id")
        .and_then(|v| v.as_u64())
        .and_then(|n| u32::try_from(n).ok())
        .unwrap_or(0);
    match restore_llama_kv_slot(&state.http, &state.paths.llama_base(), slot_id, sid).await {
        Ok(v) => Json(json!({ "ok": true, "result": v })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

use minus_core::Locked as _;
use crate::model_scan::{
    detect_quant_from_name, find_hf_hub_dir, parse_gguf_shard_name, round2,
};
use crate::sys_stats::{
    query_cpu_stats, query_disk_stats, query_gpu_stats_cached, query_system_ram,
};
use axum::{
    body::Body,
    extract::{Path as AxumPath, Query, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{delete, get, post},
    Json, Router,
};
use bytes::Bytes;
use futures_util::StreamExt;
use minus_agent::{
    adopt_strata_model_profile,
    delete_strata_profile,
    context::{clear_old_message, PRUNE_MIN_CHARS},
    estimate_messages_tokens, estimate_tokens,
    find_strata_config_for_folder, find_strata_config_for_model,
    find_strata_runtime,
    get_active_strata_info, get_io_guard_status, get_strata_api_key,
    hard_clamp_context, heal_tool_arguments,
    is_compaction_summary_text, is_context_overflow_error, is_read_only_tool,
    is_strata_managed_by_minus, is_strata_url,
    list_strata_native_configs, read_instruction_file,
    pipe_job_response,
    scan_strata_model_path, send_llama_chat_stream, start_llama_server,
    start_strata_server, stop_llama_server, stop_strata_server, trim_head_tail,
    update_io_guard_config, AppState, GenerationRunStore,
    LiveMetrics, ProgressGuard, ProgressVerdict, RepetitionGuard, ToolObservation, StreamJob, StreamJobInner,
    ThinkingStreamSplitter,
};
use minus_engine::{ProfileStatsStore, TurnStatRecord, UsageTelemetry};
use minus_rag::{
    find_local_embedding_gguf, start_embedding_server,
    RagStore, DEFAULT_EMBED_PORT,
};
use minus_mcp_server::McpRegistryStore;
use minus_core::{
    now_ms, parse_ini_sections, port_open,
    read_active_model_from_yaml, read_compaction_threshold_from_yaml,
    read_max_iterations_from_yaml, read_max_tokens_from_yaml, read_reasoning_effort_from_yaml,
    kill_process_tree, safe_resolve_under, merge_ini_sections, write_atomic, AppPaths, Job, ModelConfig,
    ProcessSupervisor,
};
use minus_memory::{
    add_memory_scoped, backup_memory_db, build_prompt_context, build_session_start_context, build_skill_catalog,
    clean_old_images, delete_memory, delete_note, delete_skill,
    list_memories_scoped, list_notes, list_skills,
    find_memory_edges, load_web_metrics, open_sqlite_ro, prune_old_memories, read_note,
    resolve_skill_mentions, save_note, save_skill,
    save_web_metrics, search_memories, search_notes, search_sessions_history, MemoryQuery, Relevance, supersede_memory, touch_memory_access,
    with_db_write, EdgeQuery,
};
use minus_tools::{
    audit_and_maintenance, dispatch_builtin_tool, guard, hooks, mcp_client::{self, McpTarget},
    read_text_file_safe, todos, tool_cache,
    unity_bridge, web_search, write_text_file_safe,
};
use reqwest::Client;
use rusqlite::params;
use serde_json::{json, Map, Value};
use std::{
    collections::{BTreeMap, HashMap},
    env, fs,
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::sync::Notify;
use tower_http::cors::CorsLayer;

include!(concat!(env!("OUT_DIR"), "/embedded_ui.rs"));

static ACTUAL_WEB_PORT: std::sync::atomic::AtomicU16 = std::sync::atomic::AtomicU16::new(0);
static ACTUAL_BIND_LAN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(crate) fn record_actual_server_bind(port: u16, bind_lan: bool) {
    ACTUAL_WEB_PORT.store(port, std::sync::atomic::Ordering::Relaxed);
    ACTUAL_BIND_LAN.store(bind_lan, std::sync::atomic::Ordering::Relaxed);
}

pub(crate) fn actual_web_port() -> Option<u16> {
    let p = ACTUAL_WEB_PORT.load(std::sync::atomic::Ordering::Relaxed);
    if p > 0 { Some(p) } else { None }
}

pub(crate) fn actual_bind_lan() -> bool {
    ACTUAL_BIND_LAN.load(std::sync::atomic::Ordering::Relaxed)
}


#[path = "agent/agent_mcp_bridge/mod.rs"]
mod agent_mcp_bridge;
#[path = "desktop/desktop_clipboard.rs"]
mod desktop_clipboard;
#[path = "desktop/desktop_native.rs"]
mod desktop_native;
#[path = "agent/agent_schema/mod.rs"]
mod agent_schema;
#[path = "system/background.rs"]
pub(crate) mod background;
#[path = "system/engine_watch.rs"]
mod engine_watch;
#[path = "api/file_changes.rs"]
mod file_changes;
#[path = "agent/agent_tools_exec/mod.rs"]
mod agent_tools_exec;
#[path = "agent/mcp_call.rs"]
mod mcp_call;
#[path = "system/shell_host.rs"]
mod shell_host;
#[path = "agent/snapshot_outline.rs"]
mod snapshot_outline;
#[path = "agent/tool_catalog.rs"]
mod tool_catalog;
#[path = "system/bg_jobs/mod.rs"]
pub(crate) mod bg_jobs;
#[path = "api/characters.rs"]
pub(crate) mod characters;
mod chat;
#[path = "api/cloud_api.rs"]
mod cloud_api;
#[path = "api/config_api.rs"]
mod config_api;
#[path = "api/kaggle_api/mod.rs"]
mod kaggle_api;
#[path = "system/ops_api.rs"]
mod ops_api;
mod routes;
#[path = "api/skills_api.rs"]
mod skills_api;
#[path = "api/symbols_api.rs"]
mod symbols_api;
#[path = "agent/tools_fs/mod.rs"]
pub(crate) mod tools_fs;
pub(crate) use tools_fs::is_protected_windows_path;
#[path = "agent/tools_memory/mod.rs"]
mod tools_memory;
#[path = "agent/tools_schedule.rs"]
mod tools_schedule;
#[path = "api/workspace_api/mod.rs"]
mod workspace_api;
#[path = "system/lifecycle.rs"]
mod lifecycle;
#[path = "api/media_api.rs"]
mod media_api;
#[path = "api/memory_api.rs"]
mod memory_api;
#[path = "api/models/mod.rs"]
mod models;
#[path = "api/models_cfg/mod.rs"]
mod models_cfg;
#[path = "desktop/screen_files.rs"]
mod screen_files;
#[path = "desktop/screen_scale.rs"]
mod screen_scale;
#[path = "api/sessions/mod.rs"]
mod sessions;
#[path = "api/sessions_ops.rs"]
mod sessions_ops;
#[path = "agent/short_results.rs"]
mod short_results;
#[path = "system/slots/mod.rs"]
mod slots;
#[path = "system/startup.rs"]
mod startup;
#[path = "system/status/mod.rs"]
mod status;
#[path = "agent/tools_cache_api.rs"]
mod tools_cache_api;
#[path = "agent/tools_dispatch.rs"]
mod tools_dispatch;
#[path = "api/web_search_api.rs"]
mod web_search_api;

use agent_mcp_bridge::*;
use screen_scale::{Caller, Scale};
use agent_schema::*;
#[cfg(test)]
use bg_jobs::*;
use agent_tools_exec::*;
pub(crate) use chat::active_model_and_context;
use chat::*;
use cloud_api::*;
use config_api::*;
use kaggle_api::*;
use ops_api::*;
use routes::build_api_router;
use skills_api::*;
use symbols_api::*;
use tools_fs::*;
use tools_memory::*;
use media_api::*;
use workspace_api::*;
pub use lifecycle::shutdown_all_processes;
pub use startup::{start_backend, StartError};
use memory_api::*;
use models::*;
use models_cfg::*;
use sessions::*;
use sessions_ops::*;
use slots::*;
use status::*;
use tools_cache_api::*;
use tools_dispatch::*;
use web_search_api::*;

async fn api_metrics(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    let want_prom = headers
        .get(header::ACCEPT)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.contains("text/plain") || s.contains("openmetrics"))
        .unwrap_or(false);
    let compact_stats = minus_agent::context::compaction_metrics_snapshot();
    if want_prom {
        return prometheus_metrics(&state, &compact_stats).await;
    }
    let strata_port = state.paths.strata_port;
    let strata_up = tokio::task::spawn_blocking(move || port_open(strata_port))
        .await
        .unwrap_or(false);
    if strata_up {
        if let Some(mut m) = fetch_strata_monitor_json_fresh(&state.http, state.paths.strata_port, false).await {
            if let Some(obj) = m.as_object_mut() {
                obj.insert("compaction".to_string(), compact_stats);
            }
            return Json(m).into_response();
        }
        if let Some(mut m) = fetch_strata_metrics_json(&state.http, state.paths.strata_port, false).await {
            if let Some(obj) = m.as_object_mut() {
                obj.insert("compaction".to_string(), compact_stats);
            }
            return Json(m).into_response();
        }
    }
    let lm = state.live_metrics.locked().clone();
    Json(json!({
        "totals": {
            "prompt_tokens": lm.prompt_tokens,
            "output_tokens": lm.output_tokens,
            "prompt_ms": lm.prompt_ms,
            "decode_ms": lm.decode_ms
        },
        "active": lm.active,
        "phase": lm.phase,
        "prompt_tokens_seconds": lm.prompt_tps,
        "predicted_tokens_seconds": lm.decode_tps,
        "compaction": compact_stats
    }))
    .into_response()
}

/// Prometheus metin biçimi.
async fn prometheus_metrics(state: &AppState, compact_stats: &Value) -> Response {
    let lm = state.live_metrics.locked().clone();
    let active_streams = state.active_streams.locked().len();
    let decode_tps = if lm.decode_tps.is_finite() && lm.decode_tps >= 0.0 {
        lm.decode_tps
    } else {
        0.0
    };
    let (cpu_s, gpu_s, ram_s, disk_s) = tokio::task::spawn_blocking(|| {
        (
            crate::sys_stats::query_cpu_stats(),
            crate::sys_stats::query_gpu_stats_cached(),
            crate::sys_stats::query_system_ram(),
            crate::sys_stats::query_disk_stats(),
        )
    })
    .await
    .unwrap_or((None, None, None, None));
    let mut body = format!(
        "# HELP minus_prompt_tokens_total Toplam prompt token sayısı\n\
         # TYPE minus_prompt_tokens_total counter\n\
         minus_prompt_tokens_total {}\n\
         # HELP minus_output_tokens_total Toplam üretilen token sayısı\n\
         # TYPE minus_output_tokens_total counter\n\
         minus_output_tokens_total {}\n\
         # HELP minus_active_streams Aktif sohbet akış sayısı\n\
         # TYPE minus_active_streams gauge\n\
         minus_active_streams {}\n\
         # HELP minus_decode_tokens_per_second Son üretim hızı (tok/s)\n\
         # TYPE minus_decode_tokens_per_second gauge\n\
         minus_decode_tokens_per_second {:.2}\n\
         # HELP minus_compactions_total Toplam bağlam sıkıştırma sayısı\n\
         # TYPE minus_compactions_total counter\n\
         minus_compactions_total {}\n\
         # HELP minus_compaction_saved_tokens_total Bağlam sıkıştırma ile tasarruf edilen token\n\
         # TYPE minus_compaction_saved_tokens_total counter\n\
         minus_compaction_saved_tokens_total {}\n",
        lm.prompt_tokens,
        lm.output_tokens,
        active_streams,
        decode_tps,
        compact_stats.get("total").and_then(|v| v.as_u64()).unwrap_or(0),
        compact_stats.get("tokens_saved").and_then(|v| v.as_u64()).unwrap_or(0),
    );
    push_hardware_gauges(&mut body, cpu_s.as_ref(), gpu_s.as_ref(), ram_s.as_ref(), disk_s.as_ref());
    (StatusCode::OK, [(header::CONTENT_TYPE, "text/plain; version=0.0.4; charset=utf-8")], body).into_response()
}

/// Donanım göstergeleri; ölçülemeyen değer yazılmaz.
fn push_hardware_gauges(body: &mut String, cpu_s: Option<&Value>, gpu_s: Option<&Value>, ram_s: Option<&Value>, disk_s: Option<&Value>) {
    if let Some(v) = cpu_s.as_ref().and_then(|c| c.get("util_pct")).and_then(|v| v.as_f64()) {
        body.push_str(&format!(
            "# HELP minus_cpu_util_percent CPU kullanım yüzdesi\n\
             # TYPE minus_cpu_util_percent gauge\n\
             minus_cpu_util_percent {:.1}\n",
            v
        ));
    }
    if let Some(v) = cpu_s.as_ref().and_then(|c| c.get("temp_c")).and_then(|v| v.as_f64()) {
        body.push_str(&format!(
            "# HELP minus_cpu_temp_celsius CPU sıcaklığı (°C)\n\
             # TYPE minus_cpu_temp_celsius gauge\n\
             minus_cpu_temp_celsius {:.1}\n",
            v
        ));
    }
    if let Some(v) = gpu_s.as_ref().and_then(|g| g.get("util_pct")).and_then(|v| v.as_f64()) {
        body.push_str(&format!(
            "# HELP minus_gpu_util_percent GPU kullanım yüzdesi\n\
             # TYPE minus_gpu_util_percent gauge\n\
             minus_gpu_util_percent {:.1}\n",
            v
        ));
    }
    if let Some(v) = gpu_s.as_ref().and_then(|g| g.get("vram_used_mb")).and_then(|v| v.as_f64()) {
        body.push_str(&format!(
            "# HELP minus_gpu_vram_used_mb Kullanılan GPU VRAM (MB)\n\
             # TYPE minus_gpu_vram_used_mb gauge\n\
             minus_gpu_vram_used_mb {:.1}\n",
            v
        ));
    }
    if let Some(v) = gpu_s.as_ref().and_then(|g| g.get("temp_c")).and_then(|v| v.as_f64()) {
        body.push_str(&format!(
            "# HELP minus_gpu_temp_celsius GPU sıcaklığı (°C)\n\
             # TYPE minus_gpu_temp_celsius gauge\n\
             minus_gpu_temp_celsius {:.1}\n",
            v
        ));
    }
    if let Some(v) = ram_s.as_ref().and_then(|r| r.get("used_gb")).and_then(|v| v.as_f64()) {
        body.push_str(&format!(
            "# HELP minus_ram_used_gb Kullanılan sistem RAM (GB)\n\
             # TYPE minus_ram_used_gb gauge\n\
             minus_ram_used_gb {:.1}\n",
            v
        ));
    }
    if let Some(v) = disk_s.as_ref().and_then(|d| d.get("used_gb")).and_then(|v| v.as_f64()) {
        body.push_str(&format!(
            "# HELP minus_disk_used_gb Kullanılan disk alanı (GB)\n\
             # TYPE minus_disk_used_gb gauge\n\
             minus_disk_used_gb {:.1}\n",
            v
        ));
    }
}

#[cfg(test)]
mod tests;

/// Bütün uçların aynı biçimde döndürdüğü hata yanıtı.
pub(crate) fn api_error(status: axum::http::StatusCode, error: impl serde::Serialize) -> axum::response::Response {
    use axum::response::IntoResponse;
    (status, axum::Json(minus_core::fail(error))).into_response()
}

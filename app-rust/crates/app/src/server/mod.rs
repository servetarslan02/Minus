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
    adopt_strata_model_profile, apply_strata_update, check_strata_updates,
    get_strata_update_progress,
    clear_old_tool_results, delete_strata_profile,
    estimate_messages_tokens, estimate_tokens,
    find_strata_config_for_folder, find_strata_config_for_model,
    find_strata_runtime, generate_summary_via_llm_with_budget,
    get_active_strata_info, get_io_guard_status, get_strata_api_key,
    heal_tool_arguments, build_compaction_summary,
    is_compaction_summary_text, is_context_overflow_error, is_read_only_tool,
    is_strata_managed_by_minus, is_strata_url,
    list_strata_native_configs, load_instruction_files, needs_compaction_at,
    pipe_job_response, recommended_compaction_transcript_chars,
    rollback_strata_engine,
    scan_strata_model_path, send_llama_chat_stream, start_llama_server,
    start_strata_server, stop_llama_server, stop_strata_server, trim_head_tail,
    update_io_guard_config, AppState, GenerationRunStore,
    LiveMetrics, ProgressGuard, ProgressVerdict, RepetitionGuard, ToolObservation, StreamJob, StreamJobInner,
    ThinkingStreamSplitter,
};
use minus_engine::{ProfileStatsStore, TurnStatRecord, UsageTelemetry};
use minus_rag::{
    chunk_text_smart, fetch_embeddings_smart, find_local_embedding_gguf, start_embedding_server,
    RagStore, DEFAULT_EMBED_PORT,
};
use minus_scheduler::tick_due_tasks;
use minus_mcp_server::McpRegistryStore;
use minus_core::{
    now_ms, parse_ini_sections, port_open,
    read_active_model_from_yaml, read_compaction_threshold_from_yaml,
    read_max_iterations_from_yaml, read_max_tokens_from_yaml, read_reasoning_effort_from_yaml,
    kill_process_tree, safe_resolve_under, render_ini_sections, write_atomic, AppPaths, Job, ModelConfig,
    ProcessSupervisor,
};
use minus_memory::{
    add_memory_scoped, backup_memory_db, build_prompt_context,
    build_prompt_context_hybrid, build_prompt_context_hybrid_with_hits,
    build_session_start_context, build_session_start_context_scoped, build_skill_catalog,
    clean_old_images, delete_memory, delete_note, delete_skill,
    list_memories_scoped, list_notes, list_skills,
    load_web_metrics, open_sqlite_ro, prune_old_memories, query_memory_edges, read_note,
    record_memory_episode, resolve_skill_mentions, save_global_summary, save_note, save_skill,
    save_web_metrics, search_notes, search_sessions_history, supersede_memory, touch_memory_access,
    upsert_memory_edge, with_db_write,
};
use minus_tools::{
    audit_and_maintenance, bridge, dispatch_builtin_tool, guard, hooks, mcp_client,
    read_text_file_safe, screen_policy, search_tools_with_root, todos, tool_cache,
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


mod agent_mcp_bridge;
mod agent_schema;
mod background;
mod agent_tools_exec;
mod mcp_call;
mod shell_host;
mod tool_catalog;
pub(crate) mod bg_jobs;
mod chat;
mod cloud_api;
mod config_api;
mod kaggle_api;
mod ops_api;
mod routes;
mod skills_api;
pub(crate) mod tools_fs;
pub(crate) use tools_fs::is_protected_windows_path;
mod tools_memory;
mod workspace_api;
mod lifecycle;
mod memory_api;
mod models;
mod models_cfg;
mod sessions;
mod sessions_ops;
mod slots;
mod startup;
mod status;
mod tools_cache_api;
mod tools_dispatch;

use agent_mcp_bridge::*;
use agent_schema::*;
use bg_jobs::*;
use agent_tools_exec::*;
use chat::*;
use cloud_api::*;
use config_api::*;
use kaggle_api::*;
use ops_api::*;
use routes::build_api_router;
use skills_api::*;
use tools_fs::*;
use tools_memory::*;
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

async fn api_metrics(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    let want_prom = headers
        .get(header::ACCEPT)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.contains("text/plain") || s.contains("openmetrics"))
        .unwrap_or(false);
    let compact_stats = minus_agent::context::compaction_metrics_snapshot();
    if want_prom {
        let lm = state.live_metrics.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let active_streams = state.active_streams.lock().unwrap_or_else(|e| e.into_inner()).len();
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
            compact_stats.get("total_compactions").and_then(|v| v.as_u64()).unwrap_or(0),
            compact_stats.get("total_saved_tokens").and_then(|v| v.as_u64()).unwrap_or(0),
        );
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
        return (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "text/plain; version=0.0.4; charset=utf-8")],
            body,
        )
            .into_response();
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
    let lm = state.live_metrics.lock().unwrap_or_else(|e| e.into_inner()).clone();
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

#[cfg(test)]
use minus_agent::generate_summary_via_llm_with_auth;

#[cfg(test)]
mod tests;

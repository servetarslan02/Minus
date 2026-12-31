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
    scan_strata_model_path, send_llama_chat_stream, start_agent_api, start_llama_server,
    start_strata_server, stop_agent_api, stop_llama_server, stop_strata_server, trim_head_tail,
    update_io_guard_config, AppState, GenerationRunStore,
    LiveMetrics, PrefixStablePrompt, ProgressGuard, ProgressVerdict, RepetitionGuard, ToolObservation, StreamJob, StreamJobInner,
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
    find_available_port, find_blocking_pid_windows, now_ms, parse_ini_sections, port_open,
    read_active_model_from_yaml, read_compaction_threshold_from_yaml,
    read_max_iterations_from_yaml, read_max_tokens_from_yaml, read_reasoning_effort_from_yaml,
    safe_resolve_under, write_ini_sections, AppPaths, PidLock, ProcessSupervisor,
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
use lifecycle::{hiz_child_slot, pid_lock_slot, supervisor_slot};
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
        if let Some(mut m) = fetch_strata_metrics_json(&state.http).await {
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

pub fn try_start_backend_thread() -> Result<String, String> {
    let (tx, rx) = std::sync::mpsc::channel::<Result<String, String>>();
    std::thread::spawn(move || {
        let rt = match tokio::runtime::Builder::new_multi_thread()
            .worker_threads(4)
            .max_blocking_threads(24)
            .enable_all()
            .build()
        {
            Ok(r) => r,
            Err(e) => {
                let _ = tx.send(Err(format!("Tokio runtime başlatılamadı: {e}")));
                return;
            }
        };
        rt.block_on(async move {
            let paths = AppPaths::from_env();
            let http = match Client::builder()
                .pool_max_idle_per_host(8)
                .connect_timeout(Duration::from_secs(10))
                .read_timeout(Duration::from_secs(300))
                .build()
            {
                Ok(c) => c,
                Err(e) => {
                    let _ = tx.send(Err(format!("HTTP istemcisi oluşturulamadı: {e}")));
                    return;
                }
            };

            let supervisor = ProcessSupervisor::new();
            if let Ok(mut skg) = crate::v4::system::global_self_kill_guard().lock() {
                for port in [paths.llama_port, paths.strata_port] {
                    if port_open(port)
                        && let Some(pid) = minus_core::find_blocking_pid_windows(port)
                    {
                        skg.protect_pid(pid);
                    }
                }
            }
            {
                let mut slot = supervisor_slot().lock().unwrap_or_else(|e| e.into_inner());
                *slot = Some(supervisor.clone());
            }
            match PidLock::acquire(&paths.logs_dir.join("minus.pid")) {
                Ok(lock) => {
                    let mut pl = pid_lock_slot().lock().unwrap_or_else(|e| e.into_inner());
                    *pl = Some(lock);
                }
                Err(e) => {
                    let _ = tx.send(Err(format!(
                        "PID kilidi alınamadı (başka bir Minus örneği çalışıyor olabilir): {e}"
                    )));
                    return;
                }
            }

            if paths.arac_index_db.exists() {
                let _ = with_db_write(&paths.arac_index_db, |c| {
                    let _ = c.execute("DELETE FROM araclar WHERE ns = 'ekran'", []);
                    for (ad, baslik, aciklama) in [
                        ("analyze_project", "Project Analysis", "Scans the workspace to detect tech stack, manifests, and file distribution."),
                        ("ast_search", "AST Code Search", "Performs structural AST code search via ast-grep.exe (pattern, lang, path)."),
                        ("create_skill", "Create Skill", "Creates or updates a versioned SKILL.md skill under data/beceriler."),
                        ("desktop_control", "Desktop Control", "Controls Windows applications and UI elements via Terminator Rust MCP."),
                        ("browser_control", "Live Browser Control", "Controls the side 60 FPS live WebView2 browser using numbered refs."),
                    ] {
                        let _ = c.execute(
                            "INSERT OR IGNORE INTO araclar (ns, ad, baslik, aciklama, kategori) VALUES ('core', ?1, ?2, ?3, 'core')",
                            rusqlite::params![ad, baslik, aciklama],
                        );
                    }
                    Ok(())
                });
            }

            let state = Arc::new(AppState {
                paths: paths.clone(),
                http,
                metrics_lock: Mutex::new(()),
                supervisor,
                agent_proc: Mutex::new(None),
                llama_proc: Mutex::new(None),
                active_streams: Mutex::new(HashMap::new()),
                live_metrics: Mutex::new(LiveMetrics::default()),
            });

            // docker-agent.exe (18090) artık varsayılan olarak otomatik başlatılmıyor; yalnızca JARVIS_WEB_AUTO_AGENT=1 ise açılır.
            if env::var("JARVIS_WEB_AUTO_AGENT").unwrap_or_default() == "1" {
                let st = state.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(250));
                    let _ = start_agent_api(&st);
                });
            }

            let hiz_paths = state.paths.clone();

            // Yerel GGUF embedding sunucusu varsayılan olarak kapalıdır (CPU/RAM tasarrufu);
            // yalnızca JARVIS_AUTO_EMBED=1 ile veya arayüzden manuel başlatıldığında açılır.
            if env::var("JARVIS_AUTO_EMBED").unwrap_or_default() == "1" {
                let st_emb = state.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(400)).await;
                    let _ = tokio::task::spawn_blocking(move || {
                        start_embedding_server(&st_emb.paths, &st_emb.supervisor)
                    })
                    .await;
                });
            }

            if env::var("JARVIS_WEB_NO_AUTO_LLAMA").unwrap_or_default() != "1" {
                let st_auto = state.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(300)).await;
                    let (active_model, _, _) =
                        read_active_model_from_yaml(&st_auto.paths.qwen_yaml);
                    let active_low = active_model.to_ascii_lowercase();
                    let yaml_raw = fs::read_to_string(&st_auto.paths.qwen_yaml).unwrap_or_default();
                    let mut yaml_provider = String::new();
                    {
                        let mut in_models = false;
                        let mut in_active = false;
                        for line in yaml_raw.lines() {
                            let trim = line.trim();
                            if trim.is_empty() || trim.starts_with('#') {
                                continue;
                            }
                            if !line.starts_with(' ') && !line.starts_with('\t') {
                                in_models = trim.starts_with("models:");
                                in_active = false;
                                continue;
                            }
                            if !in_models {
                                continue;
                            }
                            let indent = line.len() - line.trim_start().len();
                            if indent == 2 && trim.ends_with(':') {
                                let key = trim.trim_end_matches(':').trim().trim_matches('"').trim_matches('\'');
                                in_active = key.eq_ignore_ascii_case(&active_model);
                                continue;
                            }
                            if in_active && trim.starts_with("provider:") {
                                yaml_provider = trim["provider:".len()..]
                                    .trim()
                                    .trim_matches('"')
                                    .trim_matches('\'')
                                    .to_ascii_lowercase();
                                break;
                            }
                        }
                    }
                    let ini_raw = fs::read_to_string(&st_auto.paths.modeller_ini).unwrap_or_default();
                    let ini_sections = parse_ini_sections(&ini_raw);
                    let active_ini_model_path = ini_sections
                        .iter()
                        .find(|(sec, _)| sec.eq_ignore_ascii_case(&active_model))
                        .and_then(|(_, kv)| kv.get("model"))
                        .map(|s| s.to_ascii_lowercase().replace('/', "\\"))
                        .unwrap_or_default();
                    let ini_points_to_strata_dir = active_ini_model_path.contains("\\hub\\models\\")
                        || active_ini_model_path.starts_with("http://127.0.0.1:18500")
                        || active_ini_model_path.starts_with("http://127.0.0.1:47831");
                    let is_llama_ini = !ini_points_to_strata_dir
                        && ini_sections.iter().any(|(sec, _)| {
                            sec != "*"
                                && !sec.eq_ignore_ascii_case("strata")
                                && !sec.eq_ignore_ascii_case("global")
                                && sec.eq_ignore_ascii_case(&active_model)
                        });
                    let is_strata_model = yaml_provider == "strata"
                        || ini_points_to_strata_dir
                        || (!is_llama_ini
                            && (active_low.contains("strata")
                                || active_low.contains("gsq-rco")
                                || active_low.contains("abliterated")
                                || active_low.is_empty()));

                    let log_dir = st_auto.paths.logs_dir.clone();
                    let _ = fs::create_dir_all(&log_dir);
                    let log_file = log_dir.join("strata-headless.log");
                    let append_log = |msg: &str| {
                        use std::io::Write;
                        if let Ok(mut f) = fs::File::options().create(true).append(true).open(&log_file) {
                            let _ = writeln!(f, "{}", msg);
                        }
                    };
                    append_log(&format!(
                        "[auto-start] active_model='{}' yaml_provider='{}' ini_strata_dir={} is_llama_ini={} is_strata_model={}",
                        active_model, yaml_provider, ini_points_to_strata_dir, is_llama_ini, is_strata_model
                    ));

                    if is_strata_model {
                        let s = st_auto.clone();
                        let log_file_bg = log_file.clone();
                        let _ = tokio::task::spawn_blocking(move || {
                            use std::io::Write;
                            let write_log = |msg: &str| {
                                if let Ok(mut f) = fs::File::options()
                                    .create(true)
                                    .append(true)
                                    .open(&log_file_bg)
                                {
                                    let _ = writeln!(f, "{}", msg);
                                }
                            };

                            if port_open(s.paths.strata_port) {
                                write_log(&format!(
                                    "[strata] port {} acik, dogrudan baglaniliyor.",
                                    s.paths.strata_port
                                ));
                            } else {
                                write_log(&format!(
                                    "[strata] port {} kapali; headless baslatma devre disi. Strata acildiginda dogrudan baglanilacak.",
                                    s.paths.strata_port
                                ));
                            }
                        })
                        .await;
                    } else {
                        let _ = tokio::task::spawn_blocking({
                            let s = st_auto.clone();
                            move || start_llama_server(&s)
                        })
                        .await;
                        if port_open(st_auto.paths.llama_port) && !active_model.is_empty() {
                            let _ = st_auto
                                .http
                                .post(format!("{}/models/load", st_auto.paths.llama_base()))
                                .json(&json!({ "model": active_model }))
                                .timeout(Duration::from_secs(180))
                                .send()
                                .await;
                        }
                    }
                });
            }

            // İlk açılışta biten Kaggle GPU işlerini başlatıldığı sohbette modele tek seferlik bildir
            spawn_kaggle_startup_notifier(state.clone());

            // Arka plan cron + otomatik disk/WAL/log/temp bakım döngüsü
            {
                let cron_paths = state.paths.clone();
                let cron_data_dir = state.paths.data_dir.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_secs(15)).await;
                    let init_paths = cron_paths.clone();
                    let _ = tokio::task::spawn_blocking(move || {
                        crate::v4::system::run_auto_maintenance(&init_paths)
                    })
                    .await;

                    let mut interval = tokio::time::interval(Duration::from_secs(60));
                    let mut tick_count: u64 = 0;
                    interval.tick().await;
                    loop {
                        interval.tick().await;
                        let adm = crate::v4::engine::global_admission().clone();
                        if adm.should_preempt_low() {
                            continue;
                        }
                        tick_count += 1;
                        let _permit = adm.acquire_low().await;
                        let dir = cron_data_dir.clone();
                        let m_paths = cron_paths.clone();
                        let run_maint = tick_count.is_multiple_of(360);
                        let _ = tokio::task::spawn_blocking(move || {
                            if run_maint {
                                let _ = crate::v4::system::run_auto_maintenance(&m_paths);
                            }
                            tick_due_tasks(&dir, |task| {
                                let payload = serde_json::from_str::<Value>(&task.payload_json)
                                    .unwrap_or_else(|_| json!({}));
                                match task.action_kind.as_str() {
                                    "rag_sync" => {
                                        let root = payload
                                            .get("root")
                                            .or_else(|| payload.get("prompt"))
                                            .and_then(|r| r.as_str())
                                            .map(str::trim)
                                            .filter(|s| !s.is_empty())
                                            .map(String::from)
                                            .unwrap_or_else(|| {
                                                dir.join("notlar").to_string_lossy().to_string()
                                            });
                                        if is_protected_windows_path(Path::new(&root)) {
                                            return Err("Güvenlik engeli: korumalı dizinde cron rag_sync çalıştırılamaz.".into());
                                        }
                                        let rag = RagStore::new(&dir);
                                        let res = rag.sync_folder(&PathBuf::from(root))?;
                                        Ok(res.to_string())
                                    }
                                    "prompt" => {
                                        let prompt = payload
                                            .get("prompt")
                                            .and_then(|v| v.as_str())
                                            .map(str::trim)
                                            .unwrap_or("");
                                        if prompt.is_empty() {
                                            return Err("Prompt içeriği boş.".to_string());
                                        }
                                        let qstore = minus_agent::GenerationRunStore::new(&dir);
                                        let qid = qstore.enqueue_prompt("default", prompt)?;
                                        Ok(format!("Kuyruğa eklendi (#{qid}): {prompt}"))
                                    }
                                    "health" => {
                                        let dbs = [
                                            ("session.db", m_paths.session_db.clone()),
                                            ("memory.db", m_paths.memory_db.clone()),
                                            ("rag.db", dir.join("veri").join("rag.db")),
                                            (
                                                "scheduled_tasks.db",
                                                dir.join("veri").join("scheduled_tasks.db"),
                                            ),
                                        ];
                                        let mut report = serde_json::Map::new();
                                        for (label, p) in dbs {
                                            let sz = std::fs::metadata(&p)
                                                .map(|m| m.len())
                                                .unwrap_or(0);
                                            report.insert(
                                                label.to_string(),
                                                json!({ "exists": p.exists(), "bytes": sz }),
                                            );
                                        }
                                        Ok(json!({ "ok": true, "dbs": report }).to_string())
                                    }
                                    other => {
                                        Ok(format!("Tetiklendi: {} ({other})", task.name))
                                    }
                                }
                            });
                        })
                        .await;
                    }
                });
            }

            let app = build_api_router(state);

            let chosen_port = find_available_port(hiz_paths.web_port, 50).unwrap_or(0);
            if chosen_port != hiz_paths.web_port {
                let blocker = find_blocking_pid_windows(hiz_paths.web_port);
                eprintln!(
                    "[minus] tercih edilen port {} dolu (engelleyen PID: {:?}), yedek port {} kullaniliyor.",
                    hiz_paths.web_port, blocker, chosen_port
                );
            }
            let want_bind_lan = crate::v4::auth_mw::global_auth_config()
                .read()
                .map(|g| g.bind_lan)
                .unwrap_or(false);
            let bind_host = if want_bind_lan { "0.0.0.0" } else { "127.0.0.1" };
            let bind_addr = format!("{bind_host}:{chosen_port}");
            let listener = match tokio::net::TcpListener::bind(&bind_addr).await {
                Ok(l) => l,
                Err(_) => match tokio::net::TcpListener::bind(format!("{bind_host}:0"))
                    .await
                    .or_else(|_| {
                        std::net::TcpListener::bind("127.0.0.1:0").and_then(|s| {
                            s.set_nonblocking(true)?;
                            tokio::net::TcpListener::from_std(s)
                        })
                    }) {
                    Ok(l) => l,
                    Err(e) => {
                        let _ = tx.send(Err(format!("Yerel port bağlanamadı: {e}")));
                        return;
                    }
                },
            };
            let local_addr = match listener.local_addr() {
                Ok(a) => a,
                Err(e) => {
                    let _ = tx.send(Err(format!("Dinlenen port okunamadı: {e}")));
                    return;
                }
            };
            let port = local_addr.port();
            record_actual_server_bind(port, local_addr.ip().is_unspecified());
            if env::var("JARVIS_AUTO_HIZ").unwrap_or_default() == "1" {
                let p_clone = hiz_paths.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(200));
                    if lifecycle::is_shutdown_requested() {
                        return;
                    }
                    let hiz_exe = p_clone.root.join("qwen4-hiz-rust.exe");
                    if hiz_exe.exists() {
                        let log_file = p_clone.logs_dir.join("strata-server.log");
                        let target_port = if port_open(p_clone.strata_port) {
                            p_clone.strata_port
                        } else {
                            port
                        };
                        let parent_pid = std::process::id().to_string();
                        let mut cmd = Command::new(&hiz_exe);
                        cmd.args([
                            "--port",
                            &target_port.to_string(),
                            "--parent-pid",
                            &parent_pid,
                            &log_file.to_string_lossy(),
                        ])
                        .current_dir(&p_clone.root);
                        #[cfg(windows)]
                        {
                            use std::os::windows::process::CommandExt;
                            cmd.creation_flags(0x0800_0000);
                        }
                        if let Ok(mut child) = cmd.spawn() {
                            if lifecycle::is_shutdown_requested() {
                                let _ = child.kill();
                                let _ = child.wait();
                                return;
                            }
                            let mut pending = Some(child);
                            {
                                let guard = supervisor_slot().lock().unwrap_or_else(|e| e.into_inner());
                                if let Some(sup) = guard.as_ref()
                                    && let Some(c) = pending.take()
                                {
                                    sup.register_child("qwen4-hiz-rust", c, true);
                                }
                            }
                            if let Some(mut c) = pending {
                                if lifecycle::is_shutdown_requested() {
                                    let _ = c.kill();
                                    let _ = c.wait();
                                    return;
                                }
                                let mut guard = hiz_child_slot().lock().unwrap_or_else(|e| e.into_inner());
                                *guard = Some(c);
                            }
                        }
                    }
                });
            }
            let _ = tx.send(Ok(format!("http://127.0.0.1:{port}/")));
            let _ = axum::serve(
                listener,
                app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
            )
            .with_graceful_shutdown(lifecycle::wait_for_shutdown())
            .await;
            shutdown_all_processes();
        });
    });
    rx.recv()
        .map_err(|e| format!("Arka uç başlatma kanalı beklenmedik şekilde kapandı: {e}"))?
}

#[cfg(test)]
use minus_agent::generate_summary_via_llm_with_auth;

#[cfg(test)]
mod tests;
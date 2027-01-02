//! Sağlık ve durum uçları.

use super::*;

pub(in super::super) async fn api_ping(State(state): State<Arc<AppState>>) -> Json<Value> {
    Json(json!({
        "ok": true,
        "engine": "rust-axum-workspace",
        "port": state.paths.web_port
    }))
}

pub(in super::super) async fn api_health(State(state): State<Arc<AppState>>) -> Json<Value> {
    let res = tokio::task::spawn_blocking(move || {
        let p = &state.paths;
        let managed: Vec<Value> = state
            .supervisor
            .snapshot()
            .into_iter()
            .map(|m| {
                json!({
                    "name": m.name,
                    "pid": m.pid,
                    "alive": m.alive,
                    "in_job": m.in_job,
                    "kill_on_close": m.kill_on_close,
                    "restarts": m.restarts,
                    "started_at_ms": m.started_at_ms,
                })
            })
            .collect();
        let [llama_open, embed_open, strata_open] = std::thread::scope(|s| {
            let llama = s.spawn(|| port_open(p.llama_port));
            let embed = s.spawn(|| port_open(DEFAULT_EMBED_PORT));
            let strata = s.spawn(|| port_open(p.strata_port));
            [llama, embed, strata].map(|t| t.join().unwrap_or(false))
        });
        json!({
            "ok": true,
            "engine": "rust-workspace",
            "checks": {
                "session_db": p.session_db.exists(),
                "memory_db": p.memory_db.exists(),
                "arac_index_db": p.arac_index_db.exists(),
                "modeller_ini": p.modeller_ini.exists(),
                "kurallar_md": p.kurallar_md.exists(),
                "skills_dir": p.skills_dir.is_dir(),
                "notes_dir": p.notes_dir.is_dir(),
                "data_dir_active": p.data_dir.is_dir(),
                "runtime_llama_exe": p.llama_server_exe.exists(),
                "llama_port_open": llama_open,
                "embed_port_open": embed_open,
                "strata_port_open": strata_open,
            },
            "binaries": {
                "llama_server": p.llama_server_exe.to_string_lossy(),
                "embed_model": find_local_embedding_gguf().map(|m| m.to_string_lossy().to_string()),
            },
            "managed_processes": managed
        })
    })
    .await
    .unwrap_or_else(|_| json!({ "ok": false }));
    Json(res)
}

pub(in super::super) async fn api_status(State(state): State<Arc<AppState>>) -> Json<Value> {
    let (strata_up, llama_up, (model, agent_name, ctx)) = probe_engines(&state).await;
    let models_url = if strata_up {
        Some(format!("{}/v1/models", state.paths.strata_base()))
    } else if llama_up {
        Some(format!("{}/models", state.paths.llama_base()))
    } else {
        None
    };
    let http_fut = async {
        loaded_models(&state, models_url, strata_up).await
    };
    let stats_fut = hardware_stats();
    let strata_metrics_fut = async {
        if strata_up {
            fetch_strata_metrics_json(&state.http, state.paths.strata_port, false).await
        } else {
            None
        }
    };
    let (models_json, stats_res, strata_metrics) = tokio::join!(http_fut, stats_fut, strata_metrics_fut);
    let (gpu, ram, cpu, disk) = stats_res.unwrap_or((None, None, None, None));

    let failed_start = failed_engine_start(&state);
    let strata_managed = is_strata_managed_by_minus(&state);
    let strata_starting = strata_managed && !strata_up;
    let llama_managed = state
        .supervisor
        .snapshot()
        .iter()
        .any(|m| m.name == "llama-server" && m.alive);
    let llama_starting = llama_managed && !llama_up;
    let llama_loading = llama_starting || (llama_up && models_json.is_null());
    let strata_loading = strata_starting || (strata_up && strata_metrics.is_none());
    let strata_live_val = strata_metrics.as_ref().map(|m| live_summary(m, ctx));
    let need_strata_log = strata_starting || (!strata_up && strata_managed);
    let (strata_log_tail, active_strata_info, active_cloud, strata_installed) = engine_extras(&state, need_strata_log).await;

    let model_up = strata_up || llama_up;
    let model_port = if strata_up {
        state.paths.strata_port
    } else {
        state.paths.llama_port
    };
    let model_backend = if strata_up { "strata" } else { "llama" };

    let strata_text = |key: &str| active_strata_info.as_ref().and_then(|v| v.get(key).and_then(|x| x.as_str())).unwrap_or("").to_string();
    let strata_active_cfg = strata_text("config_path");
    let strata_active_id = strata_text("model_id");
    let strata_active_name = strata_text("shape_title");
    let active_model_disp = shown_model(active_cloud.as_ref(), strata_up || strata_starting, &strata_active_id, model);
    let active_ctx_disp = active_cloud.as_ref().map(|c| c.context_size).unwrap_or(ctx);
    let model_loading = active_cloud.is_none() && (strata_loading || llama_loading);

    Json(json!({
        "ok": true,
        "engine": if active_cloud.is_some() { "cloud" } else { "rust" },
        "root_dir": state.paths.root.to_string_lossy(),
        "hardware": {
            "gpu": gpu,
            "ram": ram,
            "cpu": cpu,
            "disk": disk
        },
        "services": {
            "model_loading": model_loading,
            "failed_start": failed_start,
            "strata": {
                "running": strata_up,
                "starting": strata_starting,
                "loading": strata_loading,
                "ready": strata_up && strata_metrics.is_some(),
                "port": state.paths.strata_port,
                "managed_by_minus": strata_managed,
                "installed": strata_installed,
                "active_config_path": strata_active_cfg,
                "active_model_id": strata_active_id,
                "active_model_name": strata_active_name,
                "live": strata_live_val,
                "log_tail": strata_log_tail
            },
            "llama_server": { "running": model_up, "loading": model_loading, "port": model_port, "backend": model_backend, "llama_only_running": llama_up },
            "llama": { "running": llama_up, "starting": llama_starting, "loading": llama_loading, "port": state.paths.llama_port }
        },
        "active": {
            "model": active_model_disp,
            "agent": agent_name,
            "context_size": active_ctx_disp,
            "ctx_size": active_ctx_disp,
            "cloud_provider": active_cloud.as_ref().map(|c| c.id.clone()),
            "cloud_name": active_cloud.as_ref().map(|c| c.name.clone()),
            "commands": {}
        },
        "llama_models": models_json
    }))
}

async fn loaded_models(state: &AppState, models_url: Option<String>, strata_up: bool) -> Value {
    if let Some(url) = models_url {
        let mut req = state.http.get(url).timeout(Duration::from_secs(2));
        if strata_up
            && let Some(key) = minus_agent::get_strata_api_key() {
                req = req.bearer_auth(key);
            }
        match req
            .send()
            .await
            .ok()
            .and_then(|r| r.error_for_status().ok())
        {
            Some(r) => r.json::<Value>().await.unwrap_or(Value::Null),
            None => Value::Null,
        }
    } else {
        Value::Null
    }
}

type HardwareStats = (Option<Value>, Option<Value>, Option<Value>, Option<Value>);

fn hardware_stats() -> tokio::task::JoinHandle<HardwareStats> {
    
    tokio::task::spawn_blocking(|| {
        (
            query_gpu_stats_cached(),
            query_system_ram(),
            query_cpu_stats(),
            query_disk_stats(),
        )
    })
}

/// Disk ve süreç okuyan ek bilgiler; engelleyici iş parçacığında toplanır.
async fn engine_extras(state: &Arc<AppState>, need_strata_log: bool) -> (Vec<String>, Option<Value>, Option<minus_agent::cloud::CloudProviderConfig>, bool) {
    let st_io = state.clone();
    let (strata_log_tail, active_strata_info, active_cloud, strata_installed) =
        tokio::task::spawn_blocking(move || {
            let log_tail = if need_strata_log {
                minus_agent::read_strata_log_tail(&st_io.paths.logs_dir, 6)
            } else {
                Vec::new()
            };
            let strata_info = get_active_strata_info(&st_io);
            let cloud = minus_agent::cloud::get_active_cloud_provider(&st_io.paths.data_dir);
            let installed = find_strata_runtime().is_some();
            (log_tail, strata_info, cloud, installed)
        })
        .await
        .unwrap_or_else(|_| (Vec::new(), None, None, false));
    (strata_log_tail, active_strata_info, active_cloud, strata_installed)
}

fn shown_model(active_cloud: Option<&minus_agent::cloud::CloudProviderConfig>, prefer_strata: bool, strata_active_id: &str, model: String) -> String {
    
    active_cloud
        .as_ref()
        .map(|c| c.resolved_model())
        .unwrap_or_else(|| {
            if prefer_strata && !strata_active_id.is_empty() {
                strata_active_id.to_string()
            } else {
                model
            }
        })
}

/// Motor kapıları açık mı ve ayarda hangi model seçili: (strata, llama, (model, ajan, bağlam)).
async fn probe_engines(state: &Arc<AppState>) -> (bool, bool, (String, String, u64)) {
    let strata_port = state.paths.strata_port;
    let llama_port = state.paths.llama_port;
    let qwen_yaml = state.paths.qwen_yaml.clone();
    tokio::task::spawn_blocking(move || {
        std::thread::scope(|s| {
            let strata = s.spawn(|| port_open(strata_port));
            let llama = s.spawn(|| port_open(llama_port));
            let active = read_active_model_from_yaml(&qwen_yaml);
            (strata.join().unwrap_or(false), llama.join().unwrap_or(false), active)
        })
    })
    .await
    .unwrap_or_default()
}

/// Yüklenirken kapanan motor: arayüz bunu bir kez bildirir.
fn failed_engine_start(state: &AppState) -> Option<Value> {
    state
        .supervisor
        .snapshot()
        .into_iter()
        .find(|m| matches!(m.name.as_str(), "strata-server" | "llama-server") && !m.alive && !m.ready)
        .map(|m| json!({ "engine": if m.name == "strata-server" { "Strata" } else { "llama.cpp" }, "log": format!("logs\\{}.log", m.name), "started_at_ms": m.started_at_ms }))
}

/// Strata'nın o anki durumu ve bağlam doluluğu.
fn live_summary(m: &Value, ctx: u64) -> Value {
    let live = m.get("live").unwrap_or(&Value::Null);
    let cf = compute_strata_context_fill(m);
    let used = cf.as_ref().and_then(|c| c.get("used")).and_then(|v| v.as_u64()).unwrap_or(0);
    let limit = cf
        .as_ref()
        .and_then(|c| c.get("limit").or_else(|| c.get("max")).or_else(|| c.get("max_context")))
        .and_then(|v| v.as_u64())
        .filter(|&n| n > 0)
        .or(if ctx > 0 { Some(ctx) } else { None })
        .unwrap_or(0);
    let pct = cf
        .as_ref()
        .and_then(|c| c.get("pct"))
        .and_then(|v| v.as_u64())
        .filter(|&n| n > 0 || used == 0)
        .unwrap_or_else(|| used.saturating_mul(100).checked_div(limit).unwrap_or(0).min(100));
    json!({
        "state": live.get("state").and_then(|v| v.as_str()).unwrap_or("idle"),
        "phase": live.get("phase").and_then(|v| v.as_str()).unwrap_or(""),
        "tok_s": live.get("tok_s").and_then(|v| v.as_f64()).unwrap_or(0.0),
        "prefill_tok_s": live.get("prefill_tok_s").and_then(|v| v.as_f64()).unwrap_or(0.0),
        "ctx_used": used,
        "ctx_limit": limit,
        "ctx_pct": pct,
    })
}

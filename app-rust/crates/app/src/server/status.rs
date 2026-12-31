use super::*;
pub(super) async fn api_ping(State(state): State<Arc<AppState>>) -> Json<Value> {
    Json(json!({
        "ok": true,
        "engine": "rust-axum-workspace",
        "port": state.paths.web_port
    }))
}

pub(super) async fn api_health(State(state): State<Arc<AppState>>) -> Json<Value> {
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
        let ports_status = std::thread::scope(|s| {
            let a = s.spawn(|| port_open(p.agent_api_port));
            let l = s.spawn(|| port_open(p.llama_port));
            let e = s.spawn(|| port_open(DEFAULT_EMBED_PORT));
            let st = s.spawn(|| port_open(p.strata_port));
            let g = s.spawn(|| port_open(p.gemini_port));
            (
                a.join().unwrap_or(false),
                l.join().unwrap_or(false),
                e.join().unwrap_or(false),
                st.join().unwrap_or(false),
                g.join().unwrap_or(false),
            )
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
                "whisper_server_exe": p.whisper_server_exe.exists(),
                "audio_server_exe": p.audio_server_exe.exists(),
                "docker_agent_exe": p.docker_agent_exe.exists(),
                "job_object_active": state.supervisor.has_job_object(),
                "agent_port_open": ports_status.0,
                "llama_port_open": ports_status.1,
                "embed_port_open": ports_status.2,
                "strata_port_open": ports_status.3,
                "gemini_port_open": ports_status.4,
            },
            "binaries": {
                "llama_server": p.llama_server_exe.to_string_lossy(),
                "whisper_server": p.whisper_server_exe.to_string_lossy(),
                "audio_server": p.audio_server_exe.to_string_lossy(),
                "embed_model": find_local_embedding_gguf().map(|m| m.to_string_lossy().to_string()),
            },
            "managed_processes": managed,
            "screen_policy": {
                "max_image_width": screen_policy::MAX_IMAGE_WIDTH,
                "max_image_height": screen_policy::MAX_IMAGE_HEIGHT,
                "user_control_lock_enabled": screen_policy::USER_CONTROL_LOCK_ENABLED,
            }
        })
    })
    .await
    .unwrap_or_else(|_| json!({ "ok": false }));
    Json(res)
}

pub(super) async fn api_status(State(state): State<Arc<AppState>>) -> Json<Value> {
    let agent_port = state.paths.agent_api_port;
    let strata_port = state.paths.strata_port;
    let llama_port = state.paths.llama_port;
    let gemini_port = state.paths.gemini_port;
    let qwen_yaml = state.paths.qwen_yaml.clone();
    let (agent_up, strata_up, llama_up, gem_up, (model, agent_name, ctx)) =
        tokio::task::spawn_blocking(move || {
            std::thread::scope(|s| {
                let a = s.spawn(|| port_open(agent_port));
                let st = s.spawn(|| port_open(strata_port));
                let l = s.spawn(|| port_open(llama_port));
                let g = s.spawn(|| port_open(gemini_port));
                let y = read_active_model_from_yaml(&qwen_yaml);
                (
                    a.join().unwrap_or(false),
                    st.join().unwrap_or(false),
                    l.join().unwrap_or(false),
                    g.join().unwrap_or(false),
                    y,
                )
            })
        })
        .await
        .unwrap_or_else(|_| (false, false, false, false, (String::new(), String::new(), 0)));
    let models_url = if strata_up {
        Some(format!("{}/v1/models", state.paths.strata_base()))
    } else if llama_up {
        Some(format!("{}/models", state.paths.llama_base()))
    } else {
        None
    };
    let http_fut = async {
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
    };
    let stats_fut = tokio::task::spawn_blocking(|| {
        (
            query_gpu_stats_cached(),
            query_system_ram(),
            query_cpu_stats(),
            query_disk_stats(),
        )
    });
    let strata_metrics_fut = async {
        if strata_up {
            fetch_strata_metrics_json_fresh(&state.http, false).await
        } else {
            None
        }
    };
    let (models_json, stats_res, strata_metrics) = tokio::join!(http_fut, stats_fut, strata_metrics_fut);
    let (gpu, ram, cpu, disk) = stats_res.unwrap_or((None, None, None, None));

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
    let strata_live_val = strata_metrics.as_ref().map(|m| {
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
    });
    let need_strata_log = strata_starting || (!strata_up && strata_managed);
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

    let model_up = strata_up || llama_up;
    let model_port = if strata_up {
        state.paths.strata_port
    } else {
        state.paths.llama_port
    };
    let model_backend = if strata_up { "strata" } else { "llama" };

    let strata_active_cfg = active_strata_info
        .as_ref()
        .and_then(|v| v.get("config_path").and_then(|x| x.as_str()))
        .unwrap_or("")
        .to_string();
    let strata_active_id = active_strata_info
        .as_ref()
        .and_then(|v| v.get("model_id").and_then(|x| x.as_str()))
        .unwrap_or("")
        .to_string();
    let strata_active_name = active_strata_info
        .as_ref()
        .and_then(|v| v.get("shape_title").and_then(|x| x.as_str()))
        .unwrap_or("")
        .to_string();
    let active_model_disp = active_cloud
        .as_ref()
        .map(|c| c.resolved_model())
        .unwrap_or_else(|| {
            if (strata_up || strata_starting) && !strata_active_id.is_empty() {
                strata_active_id.clone()
            } else {
                model
            }
        });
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
            "agent_api": { "running": agent_up || model_up || active_cloud.is_some(), "direct_rust": true, "external_running": agent_up, "port": state.paths.agent_api_port },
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
            "llama": { "running": llama_up, "starting": llama_starting, "loading": llama_loading, "port": state.paths.llama_port },
            "gemini_pool": { "running": gem_up, "port": state.paths.gemini_port },
            "gemini": { "running": gem_up, "port": state.paths.gemini_port }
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

pub(super) fn parse_tail_llama_out_log(logs_dir: &Path) -> Value {
    use std::io::{Read, Seek, SeekFrom};
    let path = logs_dir.join("llama-server.out.log");
    let Ok(mut f) = fs::File::open(&path) else {
        return json!({});
    };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    let read_from = len.saturating_sub(32_768);
    if f.seek(SeekFrom::Start(read_from)).is_err() {
        return json!({});
    }
    let mut buf = Vec::new();
    if f.read_to_end(&mut buf).is_err() {
        return json!({});
    }
    let slice = if read_from > 0 {
        if let Some(nl) = buf.iter().position(|&b| b == b'\n') {
            &buf[nl + 1..]
        } else {
            &buf[..]
        }
    } else {
        &buf[..]
    };
    let txt = String::from_utf8_lossy(slice);
    let mut read_tps: f64 = 0.0;
    let mut write_tps: f64 = 0.0;
    let mut write_tps_3s: f64 = 0.0;
    let mut n_gen: u64 = 0;

    for line in txt.lines().rev() {
        if write_tps == 0.0 && line.contains("tg =") && line.contains("n_gen =") {
            if let Some(p) = line.find("n_gen =") {
                let s = line[p + 7..].trim();
                if let Some(tok) = s.split(',').next() {
                    n_gen = tok.trim().parse::<u64>().unwrap_or(0);
                }
            }
            if let Some(p) = line.find("tg =") {
                let s = line[p + 4..].trim();
                if let Some(tok) = s.split_whitespace().next() {
                    write_tps = tok.parse::<f64>().unwrap_or(0.0);
                }
            }
            if let Some(p) = line.find("tg_3s =") {
                let s = line[p + 7..].trim();
                if let Some(tok) = s.split_whitespace().next() {
                    write_tps_3s = tok.parse::<f64>().unwrap_or(0.0);
                }
            }
        }
        if write_tps == 0.0 && line.contains("eval time =") && !line.contains("prompt eval time =")
            && let Some(p) = line.rfind(',') {
                let s = line[p + 1..].trim();
                if let Some(tok) = s.split_whitespace().next() {
                    write_tps = tok.parse::<f64>().unwrap_or(0.0);
                }
            }
        if read_tps == 0.0 && line.contains("prompt eval time =")
            && let Some(p) = line.rfind(',') {
                let s = line[p + 1..].trim();
                if let Some(tok) = s.split_whitespace().next() {
                    read_tps = tok.parse::<f64>().unwrap_or(0.0);
                }
            }
        if read_tps > 0.0 && write_tps > 0.0 {
            break;
        }
    }

    json!({
        "read_tps": read_tps,
        "write_tps": write_tps,
        "write_tps_3s": write_tps_3s,
        "n_gen": n_gen
    })
}

pub(super) fn find_llama_worker_port(logs_dir: &Path) -> Option<u16> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = fs::File::open(logs_dir.join("llama-server.log")).ok()?;
    let len = f.metadata().ok()?.len();
    let tail_cap: u64 = 65_536;
    if len > tail_cap {
        let _ = f.seek(SeekFrom::End(-(tail_cap as i64)));
    }
    let mut buf = Vec::with_capacity(len.min(tail_cap) as usize);
    f.read_to_end(&mut buf).ok()?;
    let raw = String::from_utf8_lossy(&buf);
    for line in raw.lines().rev() {
        if line.contains("spawning server instance")
            && let Some(pos) = line.rfind(" on port ") {
                let port_str = line[pos + " on port ".len()..]
                    .split_whitespace()
                    .next()
                    .unwrap_or("");
                if let Ok(port) = port_str.parse::<u16>()
                    && port > 0 {
                        return Some(port);
                    }
            }
    }
    None
}

pub(super) fn load_strata_instances() -> Vec<(u16, String)> {
    use std::sync::OnceLock;
    use std::time::{Instant, SystemTime};
    type StrataInstancesCache = OnceLock<Mutex<Option<(Instant, Vec<(u16, String)>)>>>;
    static CACHE: StrataInstancesCache = OnceLock::new();
    let cell = CACHE.get_or_init(|| Mutex::new(None));
    if let Ok(guard) = cell.lock()
        && let Some((ts, ref val)) = *guard
            && ts.elapsed() < Duration::from_secs(5) {
                return val.clone();
            }
    let mut dated: Vec<(SystemTime, u16, String)> = Vec::new();
    // 1) Önce çalışan Strata sunucusunun aktif süreç dosyasından (procs/*.json, role=server) portu ve config yolunu oku.
    if let Ok(local_app) = env::var("LOCALAPPDATA") {
        let procs_dir = PathBuf::from(local_app).join("Strata").join("procs");
        if let Ok(entries) = fs::read_dir(procs_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()) != Some("json") {
                    continue;
                }
                let mtime = entry
                    .metadata()
                    .and_then(|m| m.modified())
                    .unwrap_or(SystemTime::UNIX_EPOCH);
                if let Ok(raw) = fs::read_to_string(&path)
                    && let Ok(v) = serde_json::from_str::<Value>(&raw) {
                        if v.get("role").and_then(|x| x.as_str()) != Some("server") {
                            continue;
                        }
                        if let Some(cmd) = v.get("cmd").and_then(|x| x.as_array()) {
                            let mut proc_port: u16 = 0;
                            let mut cfg_path: Option<String> = None;
                            let mut i = 0;
                            while i < cmd.len() {
                                if let Some(arg) = cmd[i].as_str() {
                                    if arg == "--port" && i + 1 < cmd.len() {
                                        if let Some(ps) = cmd[i + 1].as_str() {
                                            proc_port = ps.parse::<u16>().unwrap_or(0);
                                        }
                                        i += 1;
                                    } else if arg == "--config" && i + 1 < cmd.len() {
                                        if let Some(cs) = cmd[i + 1].as_str() {
                                            cfg_path = Some(cs.to_string());
                                        }
                                        i += 1;
                                    }
                                }
                                i += 1;
                            }
                            if proc_port > 0 {
                                let mut key = String::new();
                                if let Some(cp) = cfg_path
                                    && let Some(safe_cp) = validate_strata_proc_config_path(&cp)
                                    && let Ok(cfg_raw) = fs::read_to_string(&safe_cp)
                                    && let Ok(cfg_v) = serde_json::from_str::<Value>(&cfg_raw)
                                {
                                    key = cfg_v
                                        .get("api_key")
                                        .and_then(|x| x.as_str())
                                        .unwrap_or("")
                                        .trim()
                                        .to_string();
                                }
                                if key.is_empty()
                                    && let Some(gk) = minus_agent::get_strata_api_key() {
                                        key = gk;
                                    }
                                // Aktif süreç kaydını en öne almak için mtime + 60sn öncelik ver.
                                let boosted = mtime + Duration::from_secs(60);
                                dated.push((boosted, proc_port, key));
                            }
                        }
                    }
            }
        }
    }
    // 2) native-instances/*.json dosyalarındaki tüm (port, api_key) çiftlerini topla.
    if let Ok(home) = env::var("USERPROFILE") {
        let dir = PathBuf::from(home).join(".strata").join("data").join("native-instances");
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()) != Some("json") {
                    continue;
                }
                let mtime = entry
                    .metadata()
                    .and_then(|m| m.modified())
                    .unwrap_or(SystemTime::UNIX_EPOCH);
                if let Ok(raw) = fs::read_to_string(&path)
                    && let Ok(v) = serde_json::from_str::<Value>(raw.strip_prefix('\u{FEFF}').unwrap_or(&raw))
                {
                    let p = v
                        .get("port")
                        .and_then(|x| x.as_u64())
                        .and_then(|n| u16::try_from(n).ok())
                        .unwrap_or(0);
                    let key = v
                        .get("api_key")
                        .and_then(|x| x.as_str())
                        .unwrap_or("")
                        .trim()
                        .to_string();
                    if p > 0 {
                        dated.push((mtime, p, key));
                    }
                }
            }
        }
    }
    dated.sort_by_key(|a| std::cmp::Reverse(a.0));
    let mut found: Vec<(u16, String)> = Vec::new();
    // Aynı portta farklı api_key varsa hepsini dene (yalnızca birebir (port, key) çiftlerini tekilleştir).
    for (_, p, key) in dated {
        if found.iter().all(|(ep, ek)| *ep != p || *ek != key) {
            found.push((p, key));
        }
    }
    if let Ok(mut guard) = cell.lock() {
        *guard = Some((Instant::now(), found.clone()));
    }
    found
}

fn extract_strata_token_from_html(html: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let idx = lower.find("name=\"strata-token\"").or_else(|| lower.find("name='strata-token'"))?;
    let tag_start = html[..idx].rfind('<').unwrap_or(0);
    let tag_end = html[idx..].find('>').map(|o| idx + o).unwrap_or(html.len());
    let tag = &html[tag_start..tag_end];
    let tag_lower = tag.to_ascii_lowercase();
    let c_idx = tag_lower.find("content=")?;
    let after = &tag[c_idx + "content=".len()..];
    let quote = after.bytes().next()?;
    if quote != b'"' && quote != b'\'' {
        return None;
    }
    let rest = &after[1..];
    let end = rest.find(quote as char)?;
    let tok = rest[..end].trim();
    if tok.is_empty() { None } else { Some(tok.to_string()) }
}

async fn fetch_strata_control_token(http: &Client, strata_port: u16, force_refresh: bool) -> Option<String> {
    use std::sync::OnceLock;
    static TOKEN_CACHE: OnceLock<Mutex<Option<(u16, String)>>> = OnceLock::new();
    let cell = TOKEN_CACHE.get_or_init(|| Mutex::new(None));
    if !force_refresh
        && let Ok(guard) = cell.lock()
            && let Some((p, ref tok)) = *guard
                && p == strata_port && !tok.is_empty() {
                    return Some(tok.clone());
                }
    let resp = http
        .get(format!("http://127.0.0.1:{strata_port}/"))
        .timeout(Duration::from_millis(400))
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let html = resp.text().await.ok()?;
    let tok = extract_strata_token_from_html(&html)?;
    if let Ok(mut guard) = cell.lock() {
        *guard = Some((strata_port, tok.clone()));
    }
    Some(tok)
}

pub(super) async fn fetch_strata_loaded_ctx(http: &Client, strata_port: u16) -> Option<u64> {
    use std::sync::OnceLock;
    use std::time::Instant;
    type StrataCtxCache = OnceLock<Mutex<Option<(u16, Instant, Option<u64>)>>>;
    static CTX_CACHE: StrataCtxCache = OnceLock::new();
    let cell = CTX_CACHE.get_or_init(|| Mutex::new(None));
    if let Ok(guard) = cell.lock()
        && let Some((cached_port, ts, val)) = *guard
            && cached_port == strata_port && ts.elapsed() < Duration::from_secs(2) {
                return val;
            }
    let mut req = http
        .get(format!("http://127.0.0.1:{strata_port}/v1/models"))
        .timeout(Duration::from_millis(600));
    if let Some(key) = minus_agent::get_strata_api_key() {
        req = req.bearer_auth(key);
    }
    let out = match req.send().await {
        Ok(r) if r.status().is_success() => r.json::<Value>().await.ok().and_then(|v| {
            let arr = v.get("data")?.as_array()?;
            let loaded = arr
                .iter()
                .find(|m| m.pointer("/status/value").and_then(|s| s.as_str()) == Some("loaded"))
                .or_else(|| arr.first())?;
            loaded
                .pointer("/meta/n_ctx")
                .or_else(|| loaded.get("context_length"))
                .and_then(|x| x.as_u64())
                .filter(|&x| x > 0)
        }),
        _ => None,
    };
    if let Ok(mut guard) = cell.lock() {
        *guard = Some((strata_port, Instant::now(), out));
    }
    out
}

pub(super) async fn fetch_strata_monitor_json_fresh(
    http: &Client,
    strata_port: u16,
    bypass_cache: bool,
) -> Option<Value> {
    use std::sync::OnceLock;
    use std::time::Instant;
    type StrataJsonCache = OnceLock<Mutex<Option<(Instant, Option<Value>)>>>;
    static MON_CACHE: StrataJsonCache = OnceLock::new();
    let cell = MON_CACHE.get_or_init(|| Mutex::new(None));

    if !bypass_cache
        && let Ok(guard) = cell.lock()
            && let Some((ts, ref cached_val)) = *guard {
                let ttl = if cached_val.is_some() {
                    Duration::from_millis(200)
                } else {
                    Duration::from_secs(2)
                };
                if ts.elapsed() < ttl {
                    return cached_val.clone();
                }
            }

    for attempt in 0..2 {
        let Some(tok) = fetch_strata_control_token(http, strata_port, attempt == 1).await else {
            break;
        };
        let resp = http
            .get(format!("http://127.0.0.1:{strata_port}/api/monitor"))
            .header(header::ACCEPT, "application/json")
            .header("x-strata-token", tok)
            .timeout(Duration::from_millis(500))
            .send()
            .await;
        match resp {
            Ok(r) if r.status().is_success() => {
                if let Ok(v) = r.json::<Value>().await
                    && (v.get("phase").is_some() || v.get("requests").is_some()) {
                        if let Ok(mut guard) = cell.lock() {
                            *guard = Some((Instant::now(), Some(v.clone())));
                        }
                        return Some(v);
                    }
                break;
            }
            Ok(r) if r.status().as_u16() == 401 || r.status().as_u16() == 403 => {
                continue;
            }
            _ => break,
        }
    }

    if let Ok(mut guard) = cell.lock() {
        *guard = Some((Instant::now(), None));
    }
    None
}

pub(super) async fn fetch_strata_metrics_json(http: &Client) -> Option<Value> {
    fetch_strata_metrics_json_fresh(http, false).await
}

pub(super) async fn fetch_strata_metrics_json_fresh(http: &Client, bypass_cache: bool) -> Option<Value> {
    use std::sync::OnceLock;
    use std::time::Instant;
    static LAST_OK: OnceLock<Mutex<Option<(u16, String)>>> = OnceLock::new();
    type StrataRespCache = OnceLock<Mutex<Option<(Instant, Option<Value>)>>>;
    static RESP_CACHE: StrataRespCache = OnceLock::new();
    let cache = LAST_OK.get_or_init(|| Mutex::new(None));
    let resp_cache = RESP_CACHE.get_or_init(|| Mutex::new(None));

    if !bypass_cache
        && let Ok(guard) = resp_cache.lock()
            && let Some((ts, ref cached_val)) = *guard {
                let ttl = if cached_val.is_some() {
                    Duration::from_millis(200)
                } else {
                    Duration::from_millis(500)
                };
                if ts.elapsed() < ttl {
                    return cached_val.clone();
                }
            }

    let mut candidates: Vec<(u16, String)> = Vec::with_capacity(8);
    if let Ok(guard) = cache.lock()
        && let Some(ref prev) = *guard {
            candidates.push(prev.clone());
        }
    for (inst_port, key) in load_strata_instances() {
        if candidates.iter().all(|(cp, ck)| *cp != inst_port || *ck != key) {
            candidates.push((inst_port, key));
        }
    }
    let global_key = minus_agent::get_strata_api_key().unwrap_or_default();
    let configured_port = env::var("MINUS_STRATA_PORT")
        .or_else(|_| env::var("JARVIS_STRATA_PORT"))
        .ok()
        .and_then(|s| s.trim().parse::<u16>().ok())
        .filter(|&p| p >= 1024)
        .unwrap_or(47831);
    let mut probe_ports: Vec<u16> = vec![configured_port];
    if let Some(ap) = minus_agent::strata_mgr::get_active_strata_port()
        && !probe_ports.contains(&ap)
    {
        probe_ports.push(ap);
    }
    for p in [47831u16, 18500u16, 18501u16] {
        if !probe_ports.contains(&p) {
            probe_ports.push(p);
        }
    }
    for p in probe_ports {
        if !global_key.is_empty() && candidates.iter().all(|(cp, ck)| *cp != p || *ck != global_key) {
            candidates.push((p, global_key.clone()));
        }
        if candidates.iter().all(|(cp, ck)| *cp != p || !ck.is_empty()) {
            candidates.push((p, String::new()));
        }
    }
    for (p, key) in candidates {
        let open = tokio::task::spawn_blocking(move || port_open(p))
            .await
            .unwrap_or(false);
        if !open {
            continue;
        }
        let mut req = http
            .get(format!("http://127.0.0.1:{p}/metrics"))
            .header(header::ACCEPT, "application/json")
            .timeout(Duration::from_millis(800));
        if !key.is_empty() {
            req = req.header(header::AUTHORIZATION, format!("Bearer {key}"));
        }
        if let Ok(resp) = req.send().await
            && resp.status().is_success()
                && let Ok(v) = resp.json::<Value>().await
                    && (v.get("live").is_some() || v.get("totals").is_some()) {
                        if let Ok(mut guard) = cache.lock() {
                            *guard = Some((p, key));
                        }
                        if let Ok(mut guard) = resp_cache.lock() {
                            *guard = Some((Instant::now(), Some(v.clone())));
                        }
                        return Some(v);
                    }
    }
    if let Ok(mut guard) = resp_cache.lock() {
        *guard = Some((Instant::now(), None));
    }
    None
}

pub(super) fn strata_prefill_of(obj: &Value) -> Option<f64> {
    if let Some(direct) = obj
        .get("prefill_tok_s")
        .or_else(|| obj.get("prompt_tok_s"))
        .or_else(|| obj.get("prefill_tok_s_mean"))
        .and_then(|v| v.as_f64())
        .filter(|&x| x.is_finite() && x > 0.0)
    {
        return Some(direct);
    }
    let pm = obj.get("prompt_ms").and_then(|v| v.as_f64())?;
    let uncached = obj
        .get("prompt_read")
        .and_then(|v| v.as_f64())
        .unwrap_or_else(|| {
            let pt = obj.get("prompt_tokens").and_then(|v| v.as_f64()).unwrap_or(0.0);
            let reused = obj.get("reused").and_then(|v| v.as_f64()).unwrap_or(0.0);
            (pt - reused).max(0.0)
        });
    if pm > 0.0 && uncached > 0.0 {
        Some(uncached / (pm / 1000.0))
    } else {
        None
    }
}

fn validate_strata_proc_config_path(raw: &str) -> Option<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let canon = fs::canonicalize(Path::new(trimmed)).ok()?;
    if !canon.is_file() {
        return None;
    }
    let ext_ok = canon
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("json"));
    if !ext_ok || crate::server::tools_fs::is_protected_windows_path(&canon) {
        return None;
    }
    if fs::metadata(&canon).map(|m| m.len() > 2 * 1024 * 1024).unwrap_or(true) {
        return None;
    }
    let mut allowed_roots: Vec<PathBuf> = Vec::new();
    if let Ok(local_app) = env::var("LOCALAPPDATA") {
        allowed_roots.push(PathBuf::from(local_app).join("Strata"));
    }
    if let Ok(app_data) = env::var("APPDATA") {
        allowed_roots.push(PathBuf::from(app_data).join("Strata"));
    }
    if let Ok(home) = env::var("USERPROFILE").or_else(|_| env::var("HOME")) {
        let h = PathBuf::from(home);
        allowed_roots.push(h.join(".strata"));
        allowed_roots.push(h.join("AppData").join("Local").join("Strata"));
        allowed_roots.push(h.join("AppData").join("Roaming").join("Strata"));
    }
    let in_allowed = allowed_roots
        .into_iter()
        .filter_map(|r| fs::canonicalize(r).ok())
        .any(|cr| canon.starts_with(&cr));
    if in_allowed { Some(canon) } else { None }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_strata_proc_config_path_rejects_outside_and_non_json() {
        let tmp = std::env::temp_dir().join(format!(
            "minus_p23_3_outside_{}.json",
            std::process::id()
        ));
        let _ = fs::write(&tmp, r#"{"api_key":"secret"}"#);
        assert!(
            validate_strata_proc_config_path(&tmp.to_string_lossy()).is_none(),
            "Temp dizindeki rastgele JSON dosyası Strata kökü dışında olduğu için reddedilmeli"
        );
        let _ = fs::remove_file(&tmp);
        assert!(validate_strata_proc_config_path("").is_none());
        assert!(validate_strata_proc_config_path("C:\\Windows\\System32\\drivers\\etc\\hosts").is_none());
    }
}

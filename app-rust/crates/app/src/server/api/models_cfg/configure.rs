//! Model ayarını kaydeder ve modeli açar.

use super::*;

mod model_ini;
use model_ini::*;
mod load_strata;
use load_strata::*;
mod load_llama;
use load_llama::*;

pub(in super::super) async fn api_models_server(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Json<Value> {
    let action = body.get("action").and_then(|v| v.as_str()).unwrap_or("start");
    match action {
        "start" => {
            let st = state.clone();
            let res = tokio::task::spawn_blocking(move || {
                let _lock = lock_engine_lifecycle();
                start_llama_server(&st)
            })
                .await
                .unwrap_or_else(|e| minus_core::fail(e.to_string()));
            Json(res)
        }
        "stop" => {
            let st = state.clone();
            let res = tokio::task::spawn_blocking(move || {
                let _lock = lock_engine_lifecycle();
                stop_llama_server(&st)
            })
                .await
                .unwrap_or_else(|e| minus_core::fail(e.to_string()));
            Json(res)
        }
        "restart" => {
            let st = state.clone();
            let res = tokio::task::spawn_blocking(move || {
                let _lock = lock_engine_lifecycle();
                let _ = stop_llama_server(&st);
                std::thread::sleep(Duration::from_millis(800));
                start_llama_server(&st)
            })
                .await
                .unwrap_or_else(|e| minus_core::fail(e.to_string()));
            Json(res)
        }
        "load" | "unload" => {
            let model = body.get("model").and_then(|v| v.as_str()).unwrap_or("");
            let mut started_server = false;
            if action == "load" && !port_open(state.paths.llama_port) {
                let st = state.clone();
                let start_res = tokio::task::spawn_blocking(move || {
                    let _lock = lock_engine_lifecycle();
                    start_llama_server(&st)
                })
                    .await
                    .unwrap_or_else(|e| minus_core::fail(e.to_string()));
                if !port_open(state.paths.llama_port) {
                    return Json(json!({
                        "ok": false,
                        "started_server": false,
                        "error": start_res.get("error").and_then(|v| v.as_str()).unwrap_or("llama-server başlatılamadı; logs\\llama-server.log dosyasını kontrol et."),
                        "start_result": start_res
                    }));
                }
                started_server = true;
            }
            let res = state
                .http
                .post(format!("{}/models/{action}", state.paths.llama_base()))
                .json(&json!({ "model": model }))
                .timeout(Duration::from_secs(if action == "load" { 120 } else { 30 }))
                .send()
                .await;
            match res {
                Ok(r) => {
                    let ok = r.status().is_success();
                    let data = r.json::<Value>().await.unwrap_or(json!({}));
                    Json(json!({ "ok": ok, "started_server": started_server, "data": data }))
                }
                Err(e) => Json(json!({ "ok": false, "started_server": started_server, "error": e.to_string() })),
            }
        }
        _ => Json(minus_core::fail(format!("Bilinmeyen action: {action}"))),
    }
}

/// llama-server yükleme isteğini hemen kabul eder, modeli sonra açar; sonucu modelin durumundan okunur.
pub(super) async fn wait_llama_model(state: &AppState, id: &str) -> Result<(), String> {
    let deadline = std::time::Instant::now() + Duration::from_secs(180);
    while std::time::Instant::now() < deadline {
        let reply = state.http.get(format!("{}/models", state.paths.llama_base())).timeout(Duration::from_secs(5)).send().await;
        let list = match reply {
            Ok(r) => r.json::<Value>().await.unwrap_or_default(),
            Err(_) if !port_open(state.paths.llama_port) => return Err("llama-server kapandı; logs\\llama-server.log dosyasını kontrol et.".into()),
            Err(_) => Value::Null,
        };
        if let Some(all) = list["data"].as_array() {
            match all.iter().find(|m| m["id"] == id).and_then(|m| m.pointer("/status/value")).and_then(Value::as_str) {
                Some("unloaded") => return Err("Model açılamadı; logs\\llama-server.log dosyasını kontrol et.".into()),
                // Tek modelli sunucu durum bildirmez; isteği kabul etmesi yeterlidir.
                Some("loaded") | None => return Ok(()),
                Some(_) => {}
            }
        }
        tokio::time::sleep(Duration::from_millis(400)).await;
    }
    Err("Model 3 dakikada açılmadı; logs\\llama-server.log dosyasını kontrol et.".into())
}

pub(in super::super) async fn api_models_configure(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Response {
    let id = body
        .get("id")
        .or_else(|| body.get("model"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let raw_path = body.get("path").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    let raw_mmproj = body.get("mmproj").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    let activate = body.get("activate").and_then(|v| v.as_bool()).unwrap_or(false);
    let load_vram = body.get("load_vram").and_then(|v| v.as_bool()).unwrap_or(false);
    let is_strata_id = targets_strata(&state, &body, &id);
    // Strata / parçalı (sharded) modeller klasör yolu kullanır; mmproj her zaman dosya olmalıdır.
    let path = match validate_model_file_path(&raw_path, &state, true) {
        Ok(p) => p,
        Err(e) => return crate::server::api_error(StatusCode::BAD_REQUEST, e),
    };
    let mmproj = match validate_model_file_path(&raw_mmproj, &state, false) {
        Ok(p) => p,
        Err(e) => return crate::server::api_error(StatusCode::BAD_REQUEST, e),
    };

    let ini_keys = ini_keys();

    let get_str_field = |k: &str| body_text(&body, k);
    
    if let Err(e) = check_numeric_params(&get_str_field) {
        return crate::server::api_error(StatusCode::BAD_REQUEST, e);
    }

    let explicit_cfg = match get_str_field("strata_config_path").filter(|s| !s.is_empty() && !id.is_empty()) {
        Some(raw) => match allowed_strata_config(&state, &raw) {
            Ok(path) => Some(path),
            Err(e) => return crate::server::api_error(StatusCode::BAD_REQUEST, e),
        },
        None => None,
    };
    let shown = match &explicit_cfg {
        Some(path) => minus_agent::parse_strata_native_config_summary(path),
        None if is_strata_id => find_strata_config_for_model(&id),
        None => None,
    };
    if let Err(e) = minus_agent::validate_strata_patch(&body, shown.as_ref()) {
        return crate::server::api_error(StatusCode::BAD_REQUEST, e);
    }
    if !id.is_empty() && !is_strata_id
        && let Err(refused) = write_model_ini(&state, &id, &path, &mmproj, &ini_keys, &get_str_field)
    {
        return refused;
    }

    // Bulut modeli ancak istek geçerliyse kapanır; geçersiz istek sohbeti modelsiz bırakmaz.
    if activate {
        let _ = minus_agent::cloud::deactivate_all_cloud_providers(&state.paths.data_dir);
    }

    if !id.is_empty()
        && let Err(e) = sync_model_yaml(&state, &id, activate, &get_str_field)
    {
        return crate::server::api_error(StatusCode::INTERNAL_SERVER_ERROR, e);
    }

    let mut outcome = LoadOutcome::default();
    if !id.is_empty() && is_strata_id {
        outcome = apply_strata(&state, &body, &id, activate, is_strata_id, explicit_cfg).await;
    }

    if (activate || load_vram) && !id.is_empty() && !is_strata_id {
        outcome = load_llama(outcome, &state, &id, activate, load_vram, is_strata_id).await;
    }
    configure_reply(&state, &id, activate, outcome)
}

fn ini_keys() -> [&'static str; 12] {
    
    [
        "ctx-size",
        "n-gpu-layers",
        "flash-attn",
        "cache-type-k",
        "cache-type-v",
        "batch-size",
        "ubatch-size",
        "parallel",
        "temp",
        "top-p",
        "top-k",
        "reasoning-effort",
    ]
}

fn body_text(body: &Value, k: &str) -> Option<String> {
    body.get(k).map(|val| val.as_str().map(|x| x.trim().to_string()).unwrap_or_else(|| val.to_string()))
}

fn configure_reply(state: &AppState, id: &str, activate: bool, outcome: LoadOutcome) -> Response {
    let LoadOutcome { started_server, load_ok, load_triggered, load_error, strata_note, strata_cfg_updated, restart_required } = outcome;

    Json(json!({
        "ok": load_error.is_none(),
        "id": id,
        "activated": activate,
        "started_server": started_server,
        "load_triggered": load_triggered,
        "load_ok": load_ok,
        "load_error": load_error,
        "llama_running": port_open(state.paths.llama_port),
        "strata_running": port_open(state.paths.strata_port),
        "strata_managed": is_strata_managed_by_minus(state),
        "strata_config": strata_cfg_updated,
        "restart_required": restart_required,
        "note": strata_note.map(Value::String).unwrap_or(Value::Null),
        "error": load_error
    }))
    .into_response()
}

/// İstek Strata modelini mi yapılandırıyor: kimlikten, verilen ayar dosyasından ya da açık Strata kapısından anlaşılır.
fn targets_strata(state: &AppState, body: &Value, id: &str) -> bool {
    let (active_model, _, _) = read_active_model_from_yaml(&state.paths.qwen_yaml);
    let has_strata_cfg_path = body
        .get("strata_config_path")
        .and_then(|v| v.as_str())
        .is_some_and(|s| !s.trim().is_empty());
    id.starts_with("strata-")
        || id.eq_ignore_ascii_case("strata")
        || has_strata_cfg_path
        || (id == active_model.as_str()
            && port_open(state.paths.strata_port)
            // Etkin llama.cpp modeline yeniden basınca da Strata portu açık olabilir.
            && (find_strata_config_for_model(id).is_some()
                || !read_ini(&state.paths.modeller_ini).is_ok_and(|raw| parse_ini_sections(&raw).contains_key(id))))
}

fn check_numeric_params(field: &dyn Fn(&str) -> Option<String>) -> Result<(), String> {
    for k in [
        "ctx-size",
        "max_tokens",
        "n-gpu-layers",
        "batch-size",
        "ubatch-size",
        "parallel",
        "temp",
        "top-p",
        "top-k",
    ] {
        if let Some(s) = field(k)
            && let Err(e) = validate_numeric_model_param(k, &s)
        {
            return Err(e);
        }
    }
    Ok(())
}

/// İstekteki Strata ayar dosyası yalnız izin verilen kökler altında kabul edilir.
fn allowed_strata_config(state: &AppState, raw_cfg: &str) -> Result<PathBuf, &'static str> {
    let p = PathBuf::from(raw_cfg);
    let Ok(canon) = std::fs::canonicalize(&p) else {
        return Err("Geçersiz strata_config_path: dosya bulunamadı");
    };
    let ext_ok = canon
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "toml" | "json" | "yaml" | "yml"));
    let mut allowed_roots = collect_allowed_model_roots(state);
    if let Ok(home) = minus_core::home_var() {
        let h = PathBuf::from(&home);
        for extra in [
            h.join("AppData").join("Local").join("Strata"),
            h.join("AppData").join("Roaming").join("Strata"),
        ] {
            if let Ok(c) = std::fs::canonicalize(&extra) {
                allowed_roots.push(c);
            }
        }
    }
    let in_allowed = allowed_roots.iter().any(|cr| canon.starts_with(cr));
    if !canon.is_file() || !ext_ok || !in_allowed || crate::server::tools_fs::is_protected_windows_path(&canon) {
        return Err("Güvenlik engeli: strata_config_path izin verilen Strata/Minus kök dizini dışında");
    }
    Ok(canon)
}

/// Etkin model ile örnekleme ve belirteç sınırları `qwen4.yaml` dosyasına yazılır.
fn sync_model_yaml(state: &AppState, id: &str, activate: bool, field: &dyn Fn(&str) -> Option<String>) -> Result<(), String> {
    let max_tok = field("max_tokens");
    let ctx_sz = field("ctx-size");
    let temp = field("temp");
    let top_p = field("top-p");
    let top_k = field("top-k");
    let effort = field("reasoning-effort");
    update_model_in_yaml(
        &state.paths.qwen_yaml,
        id,
        activate,
        max_tok.as_deref(),
        ctx_sz.as_deref(),
        temp.as_deref(),
        top_p.as_deref(),
        top_k.as_deref(),
        effort.as_deref(),
    )
}

/// llama-server `modeller.ini` dosyasını yalnızca açılırken okur; bu istek olmadan, açıkken değişen ayar eski hâliyle yüklenir.
pub(super) async fn reread_llama_settings(http: &reqwest::Client, base: &str) {
    if let Err(e) = http.get(format!("{base}/models?reload=1")).timeout(Duration::from_secs(20)).send().await {
        eprintln!("[minus-llama] ayar dosyası yeniden okutulamadı: {e}");
    }
}

pub(super) fn warm_up_if_started(state: &Arc<AppState>, result: &Value) {
    if result["ok"] == true {
        chat::prefix_pin::spawn_warmup(state.clone());
    }
}

/// Motor hangi modelle açıldıysa sohbet de onun örnekleme, özetleme ve düşünme ayarlarını kullanır.
pub(super) async fn activate_started_model(state: &Arc<AppState>, body: &Value, started: &Value) {
    let model = body["model"].as_str().unwrap_or("").trim().to_string();
    if model.is_empty() || started["ok"] != true || started["already_running"] == true {
        return;
    }
    let yaml = state.paths.qwen_yaml.clone();
    let saved = tokio::task::spawn_blocking(move || update_model_in_yaml(&yaml, &model, true, None, None, None, None, None, None)).await;
    if let Ok(Err(e)) = saved {
        eprintln!("[minus-strata] etkin model kaydedilemedi: {e}");
    }
}

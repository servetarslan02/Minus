//! Strata modelinin yapılandırılıp yüklenmesi.

use super::*;

/// Strata profilini günceller ve istenmişse modeli açar.
pub(super) async fn apply_strata(state: &Arc<AppState>, body: &Value, id: &str, activate: bool, _is_strata_id: bool, explicit_cfg: Option<PathBuf>) -> LoadOutcome {
    let LoadOutcome { mut started_server, mut load_ok, mut load_triggered, mut load_error, mut strata_note, mut strata_cfg_updated, .. } = LoadOutcome::default();
    let resolved_cfg = explicit_cfg.or_else(|| {
        find_strata_config_for_model(id)
            .and_then(|v| v.get("config_path").and_then(|x| x.as_str()).map(PathBuf::from))
    });

    if let Some(ref cfg_p) = resolved_cfg {
        match minus_agent::strata_mgr::update_strata_native_config(cfg_p, body) {
            Ok(updated) => {
                strata_cfg_updated = Some(updated);
            }
            Err(e) => {
                load_error = Some(e);
            }
        }
    }

    let mut restart_required = strata_cfg_updated.as_ref().is_some_and(|c| c["needs_restart"] == true)
        && resolved_cfg.as_deref().is_some_and(minus_agent::strata_mgr::is_active_strata_config)
        && port_open(state.paths.strata_port);
    let restart_strata = body
        .get("restart_strata")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    if activate || restart_strata {
        let cfg_str = resolved_cfg.as_ref().map(|p| p.to_string_lossy().to_string());
        let strata_is_up = port_open(state.paths.strata_port);
        let managed = is_strata_managed_by_minus(state);

        let switching_profile = resolved_cfg
            .as_deref()
            .is_some_and(|p| !minus_agent::strata_mgr::is_active_strata_config(p));

        if !strata_is_up {
            let res = start_engine(state, cfg_str).await;
            if res.get("ok").and_then(|v| v.as_bool()).unwrap_or(false) {
                started_server = true;
                chat::prefix_pin::spawn_warmup(state.clone());
                load_triggered = true;
                load_ok = true;
                strata_note = res
                    .get("output")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string())
                    .or_else(|| Some("Strata motoru Minus tarafından başlatıldı.".to_string()));
            } else {
                load_error = res
                    .get("error")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string())
                    .or_else(|| Some("Strata headless motoru başlatılamadı.".to_string()));
            }
        } else if (restart_strata || (activate && switching_profile)) && managed {
            let res = restart_engine(state, cfg_str).await;
            if res.get("ok").and_then(|v| v.as_bool()).unwrap_or(false) {
                started_server = true;
                chat::prefix_pin::spawn_warmup(state.clone());
                load_triggered = true;
                load_ok = true;
                strata_note = Some(if switching_profile && !restart_strata {
                    "Yeni Strata modeline geçildi ve motor Minus tarafından yeniden başlatıldı.".to_string()
                } else {
                    "Strata ayarları kaydedildi ve motor Minus tarafından yeniden başlatıldı.".to_string()
                });
            } else {
                load_error = res.get("error").and_then(|v| v.as_str()).map(|s| s.to_string());
            }
        } else {
            let st_stop = state.clone();
            let _ = tokio::task::spawn_blocking(move || {
                let _lock = lock_engine_lifecycle();
                stop_llama_server(&st_stop)
            })
            .await;
            load_triggered = true;
            load_ok = true;
            strata_note = Some(if managed {
                "Strata ayarları kaydedildi. Motor değişikliğinin uygulanması için Strata'yı yeniden başlatabilirsiniz.".to_string()
            } else {
                "Strata ayarları doğrudan yapılandırmaya kaydedildi (harici Strata yeniden başlatıldığında geçerli olur).".to_string()
            });
        }
    } else if strata_cfg_updated.is_some() {
        strata_note = Some(if restart_required {
            "Kaydedildi. Model yeniden başlatılınca geçerli olur.".to_string()
        } else {
            "Kaydedildi.".to_string()
        });
    }
    restart_required &= !started_server;
    LoadOutcome { started_server, load_ok, load_triggered, load_error, strata_note, strata_cfg_updated, restart_required }
}

async fn start_engine(state: &Arc<AppState>, cfg_str: Option<String>) -> Value {
    let st_start = state.clone();
    tokio::task::spawn_blocking(move || {
        let _lock = lock_engine_lifecycle();
        let _ = stop_llama_server(&st_start);
        start_strata_server(&st_start, cfg_str.as_deref())
    })
    .await
    .unwrap_or_else(|e| minus_core::fail(e.to_string()))
}

async fn restart_engine(state: &Arc<AppState>, cfg_str: Option<String>) -> Value {
    let st_re = state.clone();
    tokio::task::spawn_blocking(move || {
        let _lock = lock_engine_lifecycle();
        let _ = stop_llama_server(&st_re);
        let _ = stop_strata_server(&st_re);
        std::thread::sleep(Duration::from_millis(500));
        start_strata_server(&st_re, cfg_str.as_deref())
    })
    .await
    .unwrap_or_else(|e| minus_core::fail(e.to_string()))
}

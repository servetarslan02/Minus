//! llama.cpp modelinin yüklenmesi.

use super::*;

/// Modeli yükleme adımının sonucu.
#[derive(Default)]
pub(super) struct LoadOutcome {
    pub(super) started_server: bool,
    pub(super) load_ok: bool,
    pub(super) load_triggered: bool,
    pub(super) load_error: Option<String>,
    pub(super) strata_note: Option<String>,
    pub(super) strata_cfg_updated: Option<Value>,
    pub(super) restart_required: bool,
}

/// llama.cpp modelini yükler.
pub(super) async fn load_llama(prev: LoadOutcome, state: &Arc<AppState>, id: &str, _activate: bool, _load_vram: bool, _is_strata_id: bool) -> LoadOutcome {
    let LoadOutcome { mut started_server, mut load_ok, mut load_triggered, mut load_error, strata_note, strata_cfg_updated, restart_required } = prev;
    // Strata açılırken llama.cpp'yi durdurur; tersi de gerekir, yoksa iki model birden VRAM'de kalır.
    if is_strata_managed_by_minus(state) {
        let st = state.clone();
        let _ = tokio::task::spawn_blocking(move || {
            let _lock = lock_engine_lifecycle();
            stop_strata_server(&st)
        })
        .await;
    }
    if !port_open(state.paths.llama_port) {
        let st = state.clone();
        let start_res = tokio::task::spawn_blocking(move || {
            let _lock = lock_engine_lifecycle();
            start_llama_server(&st)
        })
            .await
            .unwrap_or_else(|e| minus_core::fail(e.to_string()));
        if port_open(state.paths.llama_port) {
            started_server = true;
        } else {
            load_error = start_res
                .get("error")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
                .or_else(|| Some("llama-server başlatılamadı; logs\\llama-server.log dosyasını kontrol et.".to_string()));
        }
    }
    if port_open(state.paths.llama_port) {
        load_triggered = true;
        reread_llama_settings(&state.http, &state.paths.llama_base()).await;
        let res = state
            .http
            .post(format!("{}/models/load", state.paths.llama_base()))
            .json(&json!({ "model": id }))
            .timeout(Duration::from_secs(120))
            .send()
            .await;
        match res {
            Ok(r) if r.status().is_success() => match wait_llama_model(state, id).await {
                Ok(()) => load_ok = true,
                Err(e) => load_error = Some(e),
            },
            _ => {
                // Tekli llama-server modunda /models/load başarısızsa sunucuyu yeni modeller.ini ile yeniden başlat
                let st = state.clone();
                let restart_res = tokio::task::spawn_blocking(move || {
                    let _lock = lock_engine_lifecycle();
                    let _ = stop_llama_server(&st);
                    std::thread::sleep(Duration::from_millis(350));
                    start_llama_server(&st)
                })
                .await
                .unwrap_or_else(|e| minus_core::fail(e.to_string()));
                if port_open(state.paths.llama_port) {
                    started_server = true;
                    let r2 = state
                        .http
                        .post(format!("{}/models/load", state.paths.llama_base()))
                        .json(&json!({ "model": id }))
                        .timeout(Duration::from_secs(120))
                        .send()
                        .await;
                    match r2 {
                        Ok(r) if r.status().is_success() => match wait_llama_model(state, id).await {
                            Ok(()) => load_ok = true,
                            Err(e) => load_error = Some(e),
                        },
                        Ok(r) => load_error = Some(format!("HTTP {}", r.status())),
                        Err(e) => load_error = Some(e.to_string()),
                    }
                } else {
                    load_error = restart_res
                        .get("error")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string())
                        .or_else(|| Some("llama-server yeniden başlatılamadı".to_string()));
                }
            }
        }
    }
    LoadOutcome { started_server, load_ok, load_triggered, load_error, strata_note, strata_cfg_updated, restart_required }
}

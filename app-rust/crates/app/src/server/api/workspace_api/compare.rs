//! İki modeli aynı soruyla karşılaştırır.

use super::*;

/// Yanıt boşsa model düşünürken sınıra takılmıştır; düşünce, yanıt sanılmasın diye öyle olduğu yazılır.
pub(super) fn compare_answer(val: &Value) -> String {
    let field = |name: &str| val.pointer(name).and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty());
    if let Some(text) = field("/choices/0/message/content") {
        return text.to_string();
    }
    field("/choices/0/message/reasoning_content")
        .map(|thought| format!("*Model yanıtı yazamadan sınıra takıldı. Düşündükleri:*\n\n{thought}"))
        .unwrap_or_default()
}

pub(in super::super) async fn api_chat_compare(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Response {
    const MAX_COMPARE_PROMPT_CHARS: usize = 32_000;
    let prompt = body.get("prompt").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    if prompt.is_empty() {
        return crate::server::api_error(StatusCode::BAD_REQUEST, "Karşılaştırma istemi boş.");
    }
    if prompt.chars().count() > MAX_COMPARE_PROMPT_CHARS {
        return crate::server::api_error(StatusCode::BAD_REQUEST, format!("Karşılaştırma istemi en fazla {MAX_COMPARE_PROMPT_CHARS} karakter olabilir."));
    }
    let max_tokens = body
        .get("max_tokens")
        .and_then(|v| v.as_u64())
        .map(|n| n.clamp(1, 32_768))
        .unwrap_or(4096);
    let targets = body
        .get("targets")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    if targets.is_empty() {
        return crate::server::api_error(StatusCode::BAD_REQUEST, "En az 1 hedef model seçin.");
    }
    let started_total = std::time::Instant::now();
    let setup = Arc::new(compare_setup(&state, prompt, max_tokens).await);
    let futs = targets.into_iter().take(2).map(|t| compare_one(state.clone(), setup.clone(), t));
    let results = futures_util::future::join_all(futs).await;
    let any_ok = results.iter().any(|r| r.get("ok").and_then(|v| v.as_bool()) == Some(true));
    let mut out = json!({ "ok": any_ok, "results": results });
    if !any_ok {
        out["error"] = json!("Tüm hedef modeller başarısız oldu.");
        eprintln!(
            "[minus-compare] tüm hedef modeller başarısız (total_ms={})",
            started_total.elapsed().as_millis() as u64
        );
    } else {
        eprintln!(
            "[minus-compare] tamamlandı (total_ms={})",
            started_total.elapsed().as_millis() as u64
        );
    }
    Json(out).into_response()
}

/// Karşılaştırmanın iki hedefte de ortak olan verileri.
struct CompareSetup {
    prompt: String,
    max_tokens: u64,
    cloud_providers: Vec<(minus_agent::cloud::CloudProviderConfig, bool)>,
    strata_up: bool,
    llama_up: bool,
    default_model: String,
    strata_key: Option<String>,
    /// Yerel modeller sırayla çalışır.
    local_serial: tokio::sync::Mutex<()>,
}

struct Target {
    id: String,
    label: String,
    model: String,
    provider_id: String,
}

async fn compare_setup(state: &Arc<AppState>, prompt: String, max_tokens: u64) -> CompareSetup {
    let strata_port = state.paths.strata_port;
    let llama_port = state.paths.llama_port;
    let data_dir = state.paths.data_dir.clone();
    let qwen_yaml = state.paths.qwen_yaml.clone();
    let (cloud_providers, strata_up, llama_up, yaml_default_model) = tokio::task::spawn_blocking(move || {
        let cps = minus_agent::cloud::load_cloud_providers(&data_dir);
        let su = port_open(strata_port);
        let lu = port_open(llama_port);
        let (dm, _, _) = minus_core::read_active_model_from_yaml(&qwen_yaml);
        (cps, su, lu, dm)
    })
    .await
    .unwrap_or_else(|_| (Vec::new(), false, false, String::new()));
    let strata_key = if strata_up {
        minus_agent::get_strata_api_key()
    } else {
        None
    };
    CompareSetup {
        prompt,
        max_tokens,
        cloud_providers,
        strata_up,
        llama_up,
        default_model: yaml_default_model,
        strata_key,
        local_serial: tokio::sync::Mutex::new(()),
    }
}

async fn compare_one(state: Arc<AppState>, setup: Arc<CompareSetup>, t: Value) -> Value {
    let text = |key: &str| t.get(key).and_then(|v| v.as_str()).unwrap_or("").to_string();
    let id = t.get("id").and_then(|v| v.as_str()).unwrap_or("model").to_string();
    let label = t.get("label").and_then(|v| v.as_str()).unwrap_or(&id).to_string();
    let target = Target { id, label, model: text("model"), provider_id: text("provider_id") };
    if t.get("kind").and_then(|v| v.as_str()) == Some("cloud") {
        ask_cloud(&state, &setup, &target).await
    } else {
        ask_local(&state, &setup, &target).await
    }
}

async fn ask_cloud(state: &AppState, setup: &CompareSetup, target: &Target) -> Value {
    let started = std::time::Instant::now();
    let Some((cp, _)) = setup.cloud_providers.iter().find(|(p, _)| p.id.eq_ignore_ascii_case(&target.provider_id)) else {
        return json!({ "id": target.id, "label": target.label, "model": target.model, "ok": false, "error": "Bulut sağlayıcı bulunamadı", "ms": started.elapsed().as_millis() as u64 });
    };
    if !cp.enabled || cp.api_key.trim().is_empty() {
        return json!({ "id": target.id, "label": target.label, "model": target.model, "ok": false, "error": "Bulut sağlayıcı devre dışı veya API anahtarı eksik", "ms": started.elapsed().as_millis() as u64 });
    }
    let eff_model = if target.model.is_empty() { cp.resolved_model() } else { target.model.clone() };
    let payload = json!({
        "model": eff_model,
        "max_tokens": setup.max_tokens,
        "messages": [{ "role": "user", "content": setup.prompt }]
    });
    let res = minus_agent::cloud::send_cloud_chat_once(&state.http, cp, &payload).await;
    let ms = started.elapsed().as_millis() as u64;
    match res {
        Ok(val) => {
            let txt = compare_answer(&val);
            let usage = val.get("usage").cloned().unwrap_or(Value::Null);
            json!({ "id": target.id, "label": target.label, "model": eff_model, "ok": true, "text": txt, "usage": usage, "ms": ms })
        }
        Err(e) => json!({ "id": target.id, "label": target.label, "model": eff_model, "ok": false, "error": e, "ms": ms }),
    }
}

/// Yerel model düşünerek uzun yanıt verebilir; süre her model için kendi sırası gelince başlar.
const LOCAL_COMPARE_TIMEOUT_SECS: u64 = 600;

async fn ask_local(state: &AppState, setup: &CompareSetup, target: &Target) -> Value {
    let started = std::time::Instant::now();
    if !setup.strata_up && !setup.llama_up {
        return json!({
            "id": target.id,
            "label": target.label,
            "model": target.model,
            "ok": false,
            "error": "Aktif yerel motor (strata / llama.cpp) bulunamadı.",
            "ms": started.elapsed().as_millis() as u64
        });
    }
    let _local_guard = setup.local_serial.lock().await;
    let _admit = crate::v4::engine::global_admission().acquire_low().await;
    let started = std::time::Instant::now();
    let base = if setup.strata_up { state.paths.strata_base() } else { state.paths.llama_base() };
    let eff_model = if !target.model.is_empty() {
        target.model.clone()
    } else if !setup.default_model.trim().is_empty() {
        setup.default_model.clone()
    } else if setup.strata_up {
        "strata".to_string()
    } else {
        "default".to_string()
    };
    let url = format!("{}/v1/chat/completions", base.trim_end_matches('/'));
    let mut req = state.http.post(&url)
        .timeout(Duration::from_secs(LOCAL_COMPARE_TIMEOUT_SECS))
        .json(&json!({
            "model": eff_model,
            "max_tokens": setup.max_tokens,
            "stream": false,
            "messages": [{ "role": "user", "content": setup.prompt }]
        }));
    if let Some(tk) = &setup.strata_key {
        req = req.bearer_auth(tk);
    }
    let res = req.send().await;
    let ms = started.elapsed().as_millis() as u64;
    local_reply(target, &eff_model, res, ms).await
}

async fn local_reply(target: &Target, eff_model: &str, res: reqwest::Result<reqwest::Response>, ms: u64) -> Value {
    match res {
        Ok(resp) => {
            let status = resp.status();
            if !status.is_success() {
                let err_body = resp.text().await.unwrap_or_default();
                let snippet: String = err_body.chars().take(200).collect();
                let err_msg = if snippet.trim().is_empty() {
                    format!("HTTP {status}")
                } else {
                    format!("HTTP {status}: {snippet}")
                };
                return json!({ "id": target.id, "label": target.label, "model": eff_model, "ok": false, "error": err_msg, "ms": ms });
            }
            let val: Value = match resp.json().await {
                Ok(v) => v,
                Err(e) => {
                    return json!({
                        "id": target.id,
                        "label": target.label,
                        "model": eff_model,
                        "ok": false,
                        "error": format!("Geçersiz JSON yanıtı: {e}"),
                        "ms": ms
                    });
                }
            };
            let txt = compare_answer(&val);
            let usage = val.get("usage").cloned().unwrap_or(Value::Null);
            json!({ "id": target.id, "label": target.label, "model": eff_model, "ok": true, "text": txt, "usage": usage, "ms": ms })
        }
        Err(e) => json!({ "id": target.id, "label": target.label, "model": eff_model, "ok": false, "error": e.to_string(), "ms": ms }),
    }
}

use axum::{extract::State, Json};
use minus_agent::{
    cloud::{get_active_cloud_provider, send_cloud_chat_once},
    get_strata_api_key, AppState,
};
use minus_browser::{execute_deep_research, fetch_youtube_transcript, ResearchStore, WebAccessPolicy};
use minus_core::{port_open, read_active_model_from_yaml};
use minus_mcp_server::{import_mcp_config, McpRegistryStore};
use serde_json::{json, Value};
use std::{sync::Arc, time::Duration};
pub async fn api_research_run(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Json<Value> {
    const MAX_RESEARCH_QUERY_CHARS: usize = 2000;
    const MAX_RESEARCH_URLS: usize = 10;
    let query = body.get("query").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    let urls: Vec<String> = body
        .get("urls")
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(String::from))
                .take(MAX_RESEARCH_URLS)
                .collect()
        })
        .unwrap_or_default();
    if query.is_empty() {
        return Json(json!({ "ok": false, "error": "Araştırma sorgusu gerekli." }));
    }
    if query.chars().count() > MAX_RESEARCH_QUERY_CHARS {
        return Json(json!({
            "ok": false,
            "error": format!("Araştırma sorgusu en fazla {MAX_RESEARCH_QUERY_CHARS} karakter olabilir.")
        }));
    }
    let data_dir = state.paths.data_dir.clone();
    let store = match tokio::task::spawn_blocking(move || ResearchStore::new(&data_dir)).await {
        Ok(s) => s,
        Err(e) => return Json(json!({ "ok": false, "error": format!("Araştırma deposu açılamadı: {e}") })),
    };
    let pol = WebAccessPolicy::for_public_web();
    Json(execute_deep_research(&state.http, &store, &query, &urls, &pol).await)
}

pub async fn api_youtube_transcript(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Json<Value> {
    let url = body.get("url").and_then(|v| v.as_str()).unwrap_or("");
    match fetch_youtube_transcript(&state.http, url).await {
        Ok(v) => Json(v),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

pub async fn api_mcp_import(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Json<Value> {
    const MAX_IMPORT_BYTES: usize = 256 * 1024;
    let raw = body.get("config").and_then(|v| v.as_str()).unwrap_or("").to_string();
    if raw.len() > MAX_IMPORT_BYTES {
        return Json(json!({ "ok": false, "error": "MCP yapılandırması 256 KB sınırını aşıyor." }));
    }
    let data_dir = state.paths.data_dir.clone();
    match tokio::task::spawn_blocking(move || {
        let store = McpRegistryStore::new(&data_dir);
        import_mcp_config(&store, &raw)
    })
    .await
    {
        Ok(Ok(v)) => Json(v),
        Ok(Err(e)) => Json(json!({ "ok": false, "error": e })),
        Err(e) => Json(json!({ "ok": false, "error": format!("MCP içe aktarma hatası: {e}") })),
    }
}

fn extract_content_string(val: &Value) -> String {
    match val {
        Value::String(s) => s.clone(),
        Value::Array(arr) => arr
            .iter()
            .filter_map(|item| {
                item.as_str()
                    .or_else(|| item.get("text").and_then(|t| t.as_str()))
            })
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

pub async fn api_battle_compare(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Json<Value> {
    const MAX_COMPARE_PROMPT_CHARS: usize = 32_000;
    const LOCAL_COMPARE_TIMEOUT_SECS: u64 = 120;
    let started_total = std::time::Instant::now();
    let prompt = body.get("prompt").and_then(|v| v.as_str()).unwrap_or("").trim();
    if prompt.is_empty() {
        return Json(json!({ "ok": false, "error": "Karşılaştırma için prompt gerekli." }));
    }
    if prompt.chars().count() > MAX_COMPARE_PROMPT_CHARS {
        return Json(json!({
            "ok": false,
            "error": format!("Prompt en fazla {MAX_COMPARE_PROMPT_CHARS} karakter olabilir.")
        }));
    }
    let temp_a = body
        .get("temp_a")
        .and_then(|v| v.as_f64())
        .filter(|t| t.is_finite())
        .map(|t| t.clamp(0.0, 2.0))
        .unwrap_or(0.2);
    let temp_b = body
        .get("temp_b")
        .and_then(|v| v.as_f64())
        .filter(|t| t.is_finite())
        .map(|t| t.clamp(0.0, 2.0))
        .unwrap_or(0.8);
    let max_tokens = body
        .get("max_tokens")
        .and_then(|v| v.as_u64())
        .map(|n| n.clamp(1, 32_768))
        .unwrap_or(4096);
    let backend_pref = body
        .get("backend")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or("auto")
        .to_ascii_lowercase();

    let strata_port = state.paths.strata_port;
    let llama_port = state.paths.llama_port;
    let data_dir = state.paths.data_dir.clone();
    let qwen_yaml = state.paths.qwen_yaml.clone();
    let (strata_up, llama_up, active_cloud, default_model) = tokio::task::spawn_blocking(move || {
        let su = port_open(strata_port);
        let lu = port_open(llama_port);
        let cloud = get_active_cloud_provider(&data_dir);
        let (dm, _, _) = read_active_model_from_yaml(&qwen_yaml);
        (su, lu, cloud, dm)
    })
    .await
    .unwrap_or((false, false, None, String::new()));

    // Öncelik: açık `backend` tercihi > aktif bulut sağlayıcı (chat/mod.rs ile uyumlu) > yerel motor (strata / llama.cpp).
    let cloud_cfg = match backend_pref.as_str() {
        "local" => None,
        "cloud" => active_cloud,
        _ => active_cloud,
    };
    let use_cloud = cloud_cfg.is_some();

    if !use_cloud && !strata_up && !llama_up {
        let msg = if backend_pref == "cloud" {
            "Aktif ve API anahtarı tanımlı bir bulut sağlayıcı bulunamadı."
        } else {
            "Aktif yerel motor (strata / llama.cpp) veya yapılandırılmış bulut sağlayıcı bulunamadı."
        };
        return Json(json!({ "ok": false, "error": msg }));
    }

    let cloud_fallback = cloud_cfg
        .as_ref()
        .map(|c| c.resolved_model())
        .filter(|s| !s.trim().is_empty());
    let fallback_model = cloud_fallback.as_deref().unwrap_or(&default_model);
    let model_a = body
        .get("model_a")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(fallback_model);
    let model_b = body
        .get("model_b")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(fallback_model);

    let backend_name = if let Some(ref cp) = cloud_cfg {
        format!("cloud:{}", cp.provider)
    } else if strata_up {
        "strata".to_string()
    } else {
        "llama.cpp".to_string()
    };

    let ((res_a, ms_a), (res_b, ms_b)) = if let Some(ref cp) = cloud_cfg {
        let run_cloud = |model: String, temp: f64| {
            let http = state.http.clone();
            let cfg = cp.clone();
            let p = prompt.to_string();
            async move {
                let t0 = std::time::Instant::now();
                let payload = json!({
                    "model": model,
                    "messages": [{ "role": "user", "content": p }],
                    "temperature": temp,
                    "max_tokens": max_tokens,
                    "stream": false
                });
                let v = match send_cloud_chat_once(&http, &cfg, &payload).await {
                    Ok(v) => v,
                    Err(e) => json!({ "error": e }),
                };
                (v, t0.elapsed().as_millis() as u64)
            }
        };
        tokio::join!(
            run_cloud(model_a.to_string(), temp_a),
            run_cloud(model_b.to_string(), temp_b)
        )
    } else {
        // Tek GPU yerel sunucuda KV-cache/slot çakışmasını önlemek için düşük öncelikli admission kilidi al ve sıralı yürüt.
        let _admit = crate::v4::engine::global_admission().acquire_low().await;
        let base_url = if strata_up {
            state.paths.strata_base()
        } else {
            state.paths.llama_base()
        };
        let base_trimmed = base_url.trim_end_matches('/').to_string();
        let key = if strata_up { get_strata_api_key() } else { None };
        let run_one = |model: String, temp: f64| {
            let http = state.http.clone();
            let url = format!("{base_trimmed}/v1/chat/completions");
            let k = key.clone();
            let p = prompt.to_string();
            async move {
                let t0 = std::time::Instant::now();
                let mut req = http
                    .post(url)
                    .json(&json!({
                        "model": model,
                        "messages": [{ "role": "user", "content": p }],
                        "temperature": temp,
                        "max_tokens": max_tokens,
                        "stream": false
                    }))
                    .timeout(Duration::from_secs(LOCAL_COMPARE_TIMEOUT_SECS));
                if let Some(ref tk) = k {
                    req = req.bearer_auth(tk);
                }
                let secret_ref = k.as_deref().unwrap_or("");
                let v = match req.send().await {
                    Ok(r) if r.status().is_success() => {
                        match minus_browser::read_response_text_limited(r, 2 * 1024 * 1024).await {
                            Ok(txt) => serde_json::from_str::<Value>(&txt)
                                .unwrap_or_else(|e| json!({ "error": e.to_string() })),
                            Err(e) => json!({ "error": minus_agent::cloud::redact_error_secrets(&e, secret_ref) }),
                        }
                    }
                    Ok(r) => {
                        let code = r.status().as_u16();
                        let txt = minus_browser::read_response_text_limited(r, 32 * 1024)
                            .await
                            .unwrap_or_default();
                        let safe = minus_agent::cloud::redact_error_secrets(&txt, secret_ref);
                        let snippet: String = safe.chars().take(200).collect();
                        json!({ "error": format!("HTTP {code}: {snippet}") })
                    }
                    Err(e) => json!({ "error": minus_agent::cloud::redact_error_secrets(&e.to_string(), secret_ref) }),
                };
                (v, t0.elapsed().as_millis() as u64)
            }
        };
        let a_pair = run_one(model_a.to_string(), temp_a).await;
        let b_pair = run_one(model_b.to_string(), temp_b).await;
        (a_pair, b_pair)
    };

    let extract_side = |res: &Value, model: &str, temp: f64, ms: u64| -> (bool, Value) {
        let mut err = res.get("error").cloned().unwrap_or(Value::Null);
        let content_str = res
            .pointer("/choices/0/message/content")
            .map(extract_content_string)
            .unwrap_or_default();
        let reasoning = res
            .pointer("/choices/0/message/reasoning_content")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let text = if !content_str.trim().is_empty() {
            Value::String(content_str)
        } else if let Some(r) = reasoning {
            Value::String(r.to_string())
        } else {
            Value::Null
        };
        if err.is_null() && res.pointer("/choices/0").is_none() {
            err = json!("Model sunucusundan boş veya geçersiz yanıt döndü (choices eksik).");
        }
        let ok = err.is_null();
        (
            ok,
            json!({
                "model": model,
                "temperature": temp,
                "ms": ms,
                "text": text,
                "reasoning": reasoning,
                "usage": res.get("usage").cloned().unwrap_or(Value::Null),
                "error": err
            }),
        )
    };
    let (ok_a, side_a) = extract_side(&res_a, model_a, temp_a, ms_a);
    let (ok_b, side_b) = extract_side(&res_b, model_b, temp_b, ms_b);
    let mut out = json!({
        "ok": ok_a || ok_b,
        "backend": backend_name,
        "max_tokens": max_tokens,
        "a": side_a,
        "b": side_b
    });
    if !ok_a && !ok_b {
        let err_a = out["a"]["error"].as_str().unwrap_or("bilinmeyen hata").to_string();
        let err_b = out["b"]["error"].as_str().unwrap_or("bilinmeyen hata").to_string();
        out["error"] = json!(format!("Her iki model yanıtı da başarısız oldu (A: {err_a}, B: {err_b})"));
        eprintln!(
            "[minus-battle] her iki taraf başarısız (backend={backend_name}, total_ms={}, err_a={err_a}, err_b={err_b})",
            started_total.elapsed().as_millis() as u64
        );
    } else {
        eprintln!(
            "[minus-battle] tamamlandı (backend={backend_name}, ok_a={ok_a}, ok_b={ok_b}, ms_a={ms_a}, ms_b={ms_b}, total_ms={})",
            started_total.elapsed().as_millis() as u64
        );
    }
    Json(out)
}

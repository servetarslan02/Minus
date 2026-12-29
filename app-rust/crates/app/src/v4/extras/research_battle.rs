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
    let query = body.get("query").and_then(|v| v.as_str()).unwrap_or("").trim();
    let urls: Vec<String> = body
        .get("urls")
        .and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
        .unwrap_or_default();
    if query.is_empty() {
        return Json(json!({ "ok": false, "error": "Araştırma sorgusu gerekli." }));
    }
    let store = ResearchStore::new(&state.paths.data_dir);
    let pol = WebAccessPolicy::for_public_web();
    Json(execute_deep_research(&state.http, &store, query, &urls, &pol).await)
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
    let raw = body.get("config").and_then(|v| v.as_str()).unwrap_or("");
    let store = McpRegistryStore::new(&state.paths.data_dir);
    match import_mcp_config(&store, raw) {
        Ok(v) => Json(v),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

pub async fn api_battle_compare(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Json<Value> {
    const MAX_COMPARE_PROMPT_CHARS: usize = 32_000;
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

    let strata_port = state.paths.strata_port;
    let llama_port = state.paths.llama_port;
    let (strata_up, llama_up) = tokio::task::spawn_blocking(move || {
        (port_open(strata_port), port_open(llama_port))
    })
    .await
    .unwrap_or((false, false));

    let cloud_cfg = if !strata_up && !llama_up {
        get_active_cloud_provider(&state.paths.data_dir)
    } else {
        None
    };

    if !strata_up && !llama_up && cloud_cfg.is_none() {
        return Json(json!({
            "ok": false,
            "error": "Aktif yerel motor (strata / llama.cpp) veya yapılandırılmış bulut sağlayıcı bulunamadı."
        }));
    }

    let (default_model, _, _) = read_active_model_from_yaml(&state.paths.qwen_yaml);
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

    let backend_name = if strata_up {
        "strata".to_string()
    } else if llama_up {
        "llama.cpp".to_string()
    } else {
        cloud_cfg
            .as_ref()
            .map(|c| format!("cloud:{}", c.provider))
            .unwrap_or_else(|| "cloud".to_string())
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
                    .timeout(Duration::from_secs(300));
                if let Some(tk) = k {
                    req = req.bearer_auth(tk);
                }
                let v = match req.send().await {
                    Ok(r) if r.status().is_success() => {
                        r.json::<Value>().await.unwrap_or_else(|e| json!({ "error": e.to_string() }))
                    }
                    Ok(r) => {
                        let code = r.status().as_u16();
                        let txt = r.text().await.unwrap_or_default();
                        let snippet: String = txt.chars().take(200).collect();
                        json!({ "error": format!("HTTP {code}: {snippet}") })
                    }
                    Err(e) => json!({ "error": e.to_string() }),
                };
                (v, t0.elapsed().as_millis() as u64)
            }
        };
        tokio::join!(
            run_one(model_a.to_string(), temp_a),
            run_one(model_b.to_string(), temp_b)
        )
    };

    let extract_side = |res: &Value, model: &str, temp: f64, ms: u64| -> (bool, Value) {
        let mut err = res.get("error").cloned().unwrap_or(Value::Null);
        let content = res.pointer("/choices/0/message/content").cloned().unwrap_or(Value::Null);
        let reasoning = res
            .pointer("/choices/0/message/reasoning_content")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let text = match &content {
            Value::String(s) if !s.is_empty() => content.clone(),
            _ => match reasoning {
                Some(r) => Value::String(r.to_string()),
                None => content,
            },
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
        out["error"] = json!(format!("Her iki model yanıtı da başarısız oldu (A: {}, B: {})", out["a"]["error"], out["b"]["error"]));
    }
    Json(out)
}

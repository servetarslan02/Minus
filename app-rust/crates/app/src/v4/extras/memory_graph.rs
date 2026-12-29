use axum::{
    extract::{Path as AxumPath, Query, State},
    Json,
};
use minus_agent::AppState;
use minus_core::now_ms;

use minus_memory::{
    add_memory, delete_memory_edge, query_memory_edges, set_memory_embedding, upsert_memory_edge,
};
use minus_rag::{
    discover_cloudflare_creds, discover_gemini_keys, fetch_embeddings_smart, load_embed_config,
};
use serde_json::{json, Value};
use std::{collections::HashMap, path::PathBuf, sync::Arc, time::Duration};
fn memory_extract_config_path(data_dir: &std::path::Path) -> PathBuf {
    data_dir.join("memory-extract-config.json")
}

fn load_memory_extract_enabled(data_dir: &std::path::Path) -> bool {
    let p = memory_extract_config_path(data_dir);
    std::fs::read_to_string(p)
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v.get("enabled").and_then(|b| b.as_bool()))
        .unwrap_or(true)
}

fn last_memory_extract_state() -> &'static std::sync::Mutex<Value> {
    static STATE: std::sync::OnceLock<std::sync::Mutex<Value>> = std::sync::OnceLock::new();
    STATE.get_or_init(|| std::sync::Mutex::new(json!({ "status": "idle", "memories_added": 0, "edges_added": 0 })))
}

pub async fn api_memory_auto_extract_config_get(State(state): State<Arc<AppState>>) -> Json<Value> {
    let enabled = load_memory_extract_enabled(&state.paths.data_dir);
    let last = last_memory_extract_state()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    Json(json!({ "ok": true, "enabled": enabled, "last": last }))
}

pub async fn api_memory_auto_extract_config_post(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Json<Value> {
    let enabled = body.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true);
    let p = memory_extract_config_path(&state.paths.data_dir);
    let res = tokio::task::spawn_blocking(move || {
        if let Some(parent) = p.parent() {
            if let Err(e) = std::fs::create_dir_all(parent) {
                return json!({ "ok": false, "error": e.to_string() });
            }
        }
        let payload = serde_json::to_string_pretty(&json!({ "enabled": enabled })).unwrap_or_default();
        match std::fs::write(&p, payload) {
            Ok(()) => json!({ "ok": true, "enabled": enabled }),
            Err(e) => json!({ "ok": false, "error": e.to_string() }),
        }
    })
    .await
    .unwrap_or_else(|e| json!({ "ok": false, "error": e.to_string() }));
    Json(res)
}

pub async fn api_memory_graph_list(
    State(state): State<Arc<AppState>>,
    Query(q): Query<HashMap<String, String>>,
) -> Json<Value> {
    let query = q.get("q").map(|s| s.as_str()).unwrap_or("");
    let include_history = q
        .get("include_history")
        .map(|s| s == "1" || s.eq_ignore_ascii_case("true"))
        .unwrap_or(false);
    let raw_limit = q
        .get("limit")
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(50);
    let edges = if raw_limit == 0 {
        Vec::new()
    } else {
        query_memory_edges(&state.paths.memory_db, query, include_history, raw_limit.clamp(1, 200))
    };
    Json(json!({ "ok": true, "edges": edges }))
}

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};

pub async fn api_memory_graph_add(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Response {
    let subject = body.get("subject").and_then(|v| v.as_str()).unwrap_or("").trim();
    let predicate = body
        .get("predicate")
        .or_else(|| body.get("relation"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    let object = body.get("object").and_then(|v| v.as_str()).unwrap_or("").trim();
    let raw_conf = body.get("confidence").and_then(|v| v.as_f64()).unwrap_or(0.9);
    let confidence = if raw_conf.is_finite() { raw_conf.clamp(0.0, 1.0) } else { 0.9 };
    match upsert_memory_edge(&state.paths.memory_db, subject, predicate, object, confidence) {
        Ok((id, superseded)) => {
            crate::server::invalidate_memory_tool_caches(&state);
            Json(json!({ "ok": true, "id": id, "superseded": superseded })).into_response()
        }
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "ok": false, "error": e }))).into_response(),
    }
}

pub async fn api_memory_graph_delete(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<i64>,
) -> Response {
    match delete_memory_edge(&state.paths.memory_db, id) {
        Ok(removed) => {
            if removed > 0 {
                crate::server::invalidate_memory_tool_caches(&state);
            }
            Json(json!({ "ok": true, "removed": removed })).into_response()
        }
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "ok": false, "error": e }))).into_response(),
    }
}

/// Yeni eklenen veya güncellenen bir hafıza kaydı için mevcut bulut gömme API'si
/// (`fetch_embeddings_smart`: Gemini / Cloudflare Workers AI) üzerinden arka planda
/// sıfır yerel VRAM kullanımıyla embedding hesaplayıp `memory_items.embedding` sütununa yazar.
pub fn spawn_memory_embedding_for_id(
    http: reqwest::Client,
    data_dir: PathBuf,
    memory_db: PathBuf,
    id: i64,
    content: String,
) {
    let trimmed = content.trim().to_string();
    if id <= 0 || trimmed.is_empty() {
        return;
    }
    let Ok(handle) = tokio::runtime::Handle::try_current() else {
        return;
    };
    handle.spawn(async move {
        let safe_text = minus_browser::redact_sensitive_text(&trimmed);
        if safe_text.trim().is_empty() {
            return;
        }
        let (mut vecs, _) = fetch_embeddings_smart(&http, &data_dir, &[safe_text]).await;
        if let Some(emb) = vecs.as_mut().and_then(|v| v.pop()) {
            if !emb.is_empty() {
                let _ = set_memory_embedding(&memory_db, id, &emb);
            }
        }
    });
}

/// Sohbet turu sonrası sıfır gecikmeli, PII-redaksiyonlu bulut API hafıza ve bilgi grafı çıkarımı.
/// (4 Gemini API anahtarı rotasyonu -> Cloudflare Workers AI failover; yerel VRAM = 0!)
pub fn spawn_background_memory_extraction(
    http: reqwest::Client,
    data_dir: PathBuf,
    memory_db: PathBuf,
    user_text: String,
    assistant_text: String,
) {
    let u = user_text.trim().to_string();
    if u.starts_with('/') || u.chars().count() < 25 {
        return;
    }
    if !load_memory_extract_enabled(&data_dir) {
        return;
    }
    let Ok(handle) = tokio::runtime::Handle::try_current() else {
        return;
    };
    handle.spawn(async move {
        let safe_user = minus_browser::redact_sensitive_text(&u);
        let safe_asst: String = minus_browser::redact_sensitive_text(&assistant_text)
            .chars()
            .take(1200)
            .collect();
        let prompt = format!(
            "Aşağıdaki tek sohbet turundan YALNIZCA uzun vadede (haftalar/aylar sonra da) geçerli olacak kalıcı kullanıcı tercihlerini, donanım/sistem sabitlerini, kalıcı mimari kararları ve ana proje yollarını çıkar.\n\
             KESİNLİKLE ÇIKARMA (boş dizi döndür):\n\
             - Tek seferlik sohbet olayları/soruları (\"kullanıcı X sordu\", \"Y puanlattı\", \"Z tasarladı\", \"PC değil Minus'tan bahsediyor\")\n\
             - Geçici todo/plan adımları, test komutları (Start-Sleep, job_1, test-note) ve anlık derleme/hata/audit bulguları\n\
             - Sohbete özel geçici sandbox dosya yolları (calismalar\\sohbetler\\...) veya silinebilir demo klasörleri\n\
             - Zaten bilinen bilgilerin tekrarı veya önemsiz selamlaşma\n\
             SADECE şu JSON şemasını döndür: {{\"memories\":[{{\"content\":\"...\",\"category\":\"tercih|karar|proje|sistem\",\"keywords\":\"k1,k2\",\"importance\":0.85}}],\"edges\":[{{\"subject\":\"...\",\"predicate\":\"...\",\"object\":\"...\",\"confidence\":0.9}}]}}\n\n\
             KULLANICI: {safe_user}\nASİSTAN: {safe_asst}"
        );

        let cfg = load_embed_config(&data_dir);
        let gem_keys = discover_gemini_keys(&cfg);
        let mut raw_json_text: Option<String> = None;

        for key in gem_keys.iter().take(4) {
            let url = format!(
                "https://generativelanguage.googleapis.com/v1beta/models/gemini-2.5-flash:generateContent?key={key}"
            );
            let body = json!({
                "contents": [{ "parts": [{ "text": prompt }] }],
                "generationConfig": {
                    "responseMimeType": "application/json",
                    "temperature": 0.1
                }
            });
            if let Ok(resp) = http.post(&url).json(&body).timeout(Duration::from_secs(60)).send().await {
                if resp.status().is_success() {
                    if let Ok(v) = resp.json::<Value>().await {
                        if let Some(t) = v.pointer("/candidates/0/content/parts/0/text").and_then(|x| x.as_str()) {
                            raw_json_text = Some(t.to_string());
                            break;
                        }
                    }
                }
            }
        }

        if raw_json_text.is_none() {
            if let Some((acc_id, token)) = discover_cloudflare_creds(&cfg) {
                let url = format!(
                    "https://api.cloudflare.com/client/v4/accounts/{}/ai/run/@cf/meta/llama-3.1-8b-instruct",
                    acc_id.trim()
                );
                let body = json!({
                    "messages": [
                        { "role": "system", "content": "Sadece geçerli JSON döndür." },
                        { "role": "user", "content": prompt }
                    ]
                });
                if let Ok(resp) = http
                    .post(&url)
                    .bearer_auth(token)
                    .json(&body)
                    .timeout(Duration::from_secs(60))
                    .send()
                    .await
                {
                    if resp.status().is_success() {
                        if let Ok(v) = resp.json::<Value>().await {
                            if let Some(t) = v.pointer("/result/response").and_then(|x| x.as_str()) {
                                raw_json_text = Some(t.to_string());
                            }
                        }
                    }
                }
            }
        }

        let Some(txt) = raw_json_text else {
            return;
        };
        let cleaned = txt
            .trim()
            .trim_start_matches("```json")
            .trim_start_matches("```")
            .trim_end_matches("```")
            .trim();
        let Ok(parsed) = serde_json::from_str::<Value>(cleaned) else {
            return;
        };

        let is_ephemeral_noise = |text: &str| -> bool {
            let l = text.to_lowercase();
            const NOISE_PATTERNS: &[&str] = &[
                "calismalar\\sohbetler\\",
                "calismalar/sohbetler/",
                "jarvis-qwen4",
                "start-sleep",
                "arka_plan_tamam",
                "job_1",
                "job_2",
                "job_3",
                "puanlatmıştır",
                "puanlatmistir",
                "neden hala tamamlanmamış",
                "henüz derlenmedi",
                "test-note",
            ];
            NOISE_PATTERNS.iter().any(|p| l.contains(p))
        };

        let mut mem_added = 0usize;
        let mut edges_added = 0usize;
        if let Some(mems) = parsed.get("memories").and_then(|v| v.as_array()) {
            for m in mems.iter().take(4) {
                let content = m.get("content").and_then(|v| v.as_str()).unwrap_or("").trim();
                if content.chars().count() < 12 || is_ephemeral_noise(content) {
                    continue;
                }
                let cat = m.get("category").and_then(|v| v.as_str()).unwrap_or("genel");
                let kw = m.get("keywords").and_then(|v| v.as_str()).unwrap_or("");
                let raw_imp = m.get("importance").and_then(|v| v.as_f64()).unwrap_or(0.0);
                let imp = if raw_imp.is_finite() { raw_imp.clamp(0.1, 1.0) } else { 0.0 };
                if imp < 0.75 {
                    continue;
                }
                if let Ok(id) = add_memory(&memory_db, content, cat, kw, imp) {
                    mem_added += 1;
                    let safe_emb_text = minus_browser::redact_sensitive_text(content);
                    if !safe_emb_text.trim().is_empty() {
                        let (mut vecs, _) = fetch_embeddings_smart(&http, &data_dir, &[safe_emb_text]).await;
                        if let Some(emb) = vecs.as_mut().and_then(|v| v.pop()) {
                            let _ = set_memory_embedding(&memory_db, id, &emb);
                        }
                    }
                }
            }
        }
        if let Some(edges) = parsed.get("edges").and_then(|v| v.as_array()) {
            for e in edges.iter().take(5) {
                let s = e.get("subject").and_then(|v| v.as_str()).unwrap_or("").trim();
                let p = e.get("predicate").and_then(|v| v.as_str()).unwrap_or("").trim();
                let o = e.get("object").and_then(|v| v.as_str()).unwrap_or("").trim();
                let raw_conf = e.get("confidence").and_then(|v| v.as_f64()).unwrap_or(0.0);
                let conf = if raw_conf.is_finite() { raw_conf.clamp(0.0, 1.0) } else { 0.0 };
                if conf < 0.85
                    || s.is_empty()
                    || p.is_empty()
                    || o.is_empty()
                    || is_ephemeral_noise(s)
                    || is_ephemeral_noise(o)
                {
                    continue;
                }
                if upsert_memory_edge(&memory_db, s, p, o, conf).is_ok() {
                    edges_added += 1;
                }
            }
        }
        if mem_added > 0 || edges_added > 0 {
            let p1 = data_dir.join("veri").join("tool-onbellek.db");
            if p1.exists() {
                let _ = minus_tools::tool_cache::invalidate_ns(&p1, "agent_mem");
                let _ = minus_tools::tool_cache::invalidate_ns(&p1, "api_mem");
            }
            if let Some(root_dir) = data_dir.parent() {
                let p2 = root_dir.join("veri").join("tool-onbellek.db");
                if p2.exists() && p2 != p1 {
                    let _ = minus_tools::tool_cache::invalidate_ns(&p2, "agent_mem");
                    let _ = minus_tools::tool_cache::invalidate_ns(&p2, "api_mem");
                }
            }
        }
        let mut g = last_memory_extract_state().lock().unwrap_or_else(|e| e.into_inner());
        *g = json!({
            "status": "ok",
            "ts_ms": now_ms(),
            "memories_added": mem_added,
            "edges_added": edges_added
        });
    });
}

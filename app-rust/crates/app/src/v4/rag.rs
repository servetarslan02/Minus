//! Hibrit Vektör + FTS5 RAG rotaları (`/api/rag/*`) — Bulut API (Gemini/OpenAI/OpenRouter)
//! veya yerel BGE GGUF embedding sunucusu destekli.

use axum::{extract::State, Json};
use minus_agent::AppState;
use minus_core::{now_ms, port_open};
use minus_rag::{
    chunk_text_smart, discover_cloudflare_accounts, discover_gemini_keys, embed_texts, EmbedRole,
    find_local_embedding_gguf, load_embed_config, save_embed_config, start_embedding_server,
    test_cloud_embeddings, EmbedConfig, RagStore, DEFAULT_EMBED_PORT,
};
use serde_json::{json, Value};
use std::{path::PathBuf, sync::Arc};

fn mask_key(k: &str) -> String {
    let t = k.trim();
    if t.is_empty() {
        return String::new();
    }
    let chars: Vec<char> = t.chars().collect();
    if chars.len() <= 8 {
        "••••".to_string()
    } else {
        let head: String = chars[..4].iter().collect();
        let tail: String = chars[chars.len() - 4..].iter().collect();
        format!("{head}••••{tail}")
    }
}

pub async fn api_rag_stats(State(state): State<Arc<AppState>>) -> Json<Value> {
    let data_dir = state.paths.data_dir.clone();
    let res = tokio::task::spawn_blocking(move || {
        let rag = RagStore::new(&data_dir);
        let cfg = load_embed_config(&data_dir);
        let gem_keys = discover_gemini_keys(&cfg).len();
        let cf_ready = !discover_cloudflare_accounts(&cfg).is_empty();
        json!({
            "ok": true,
            "stats": rag.stats(),
            "embed_server_running": port_open(DEFAULT_EMBED_PORT),
            "embed_port": DEFAULT_EMBED_PORT,
            "embed_model": find_local_embedding_gguf().map(|p| p.to_string_lossy().to_string()),
            "embed_provider": cfg.provider,
            "embed_api_model": cfg.model,
            "embed_cf_model": cfg.cf_model,
            "embed_has_key": !cfg.api_key.trim().is_empty(),
            "gemini_env_keys_count": gem_keys,
            "cloudflare_env_ready": cf_ready
        })
    })
    .await
    .unwrap_or_else(|_| json!({ "ok": false }));
    Json(res)
}

pub async fn api_rag_embed_config_get(State(state): State<Arc<AppState>>) -> Json<Value> {
    let cfg = load_embed_config(&state.paths.data_dir);
    let gem_keys = discover_gemini_keys(&cfg).len();
    let cf_ready = !discover_cloudflare_accounts(&cfg).is_empty();
    Json(json!({
        "ok": true,
        "provider": cfg.provider,
        "api_url": cfg.api_url,
        "model": cfg.model,
        "has_api_key": !cfg.api_key.trim().is_empty(),
        "api_key_masked": mask_key(&cfg.api_key),
        "cf_model": cfg.cf_model,
        "cf_account_id_masked": mask_key(&cfg.cf_account_id),
        "has_cf_token": !cfg.cf_api_token.trim().is_empty(),
        "gemini_env_keys_count": gem_keys,
        "cloudflare_env_ready": cf_ready
    }))
}

pub async fn api_rag_embed_config_post(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Json<Value> {
    let mut cfg: EmbedConfig = load_embed_config(&state.paths.data_dir);
    if let Some(p) = body.get("provider").and_then(|v| v.as_str()) {
        let norm = match p.trim().to_ascii_lowercase().as_str() {
            "auto" => "auto",
            "gemini" => "gemini",
            "cloudflare" => "cloudflare",
            "cloud" => "cloud",
            "local" => "local",
            "disabled" => "disabled",
            other => {
                return Json(json!({
                    "ok": false,
                    "error": format!("Geçersiz sağlayıcı modu: {other}")
                }));
            }
        };
        cfg.provider = norm.to_string();
    }
    if let Some(u) = body.get("api_url").and_then(|v| v.as_str()) {
        let trimmed = u.trim();
        if !trimmed.is_empty()
            && let Err(err) = minus_rag::validate_cloud_embed_url(trimmed)
        {
            return Json(json!({
                "ok": false,
                "error": err
            }));
        }
        cfg.api_url = trimmed.to_string();
    }
    if let Some(m) = body.get("model").and_then(|v| v.as_str())
        && !m.trim().is_empty() {
            cfg.model = m.trim().to_string();
        }
    if let Some(cm) = body.get("cf_model").and_then(|v| v.as_str())
        && !cm.trim().is_empty() {
            cfg.cf_model = cm.trim().to_string();
        }
    if body.get("clear_api_key").and_then(|v| v.as_bool()) == Some(true) {
        cfg.api_key.clear();
    } else if let Some(k) = body.get("api_key").and_then(|v| v.as_str())
        && !k.trim().is_empty() {
            cfg.api_key = k.trim().to_string();
        }
    if let Some(acc) = body.get("cf_account_id").and_then(|v| v.as_str())
        && !acc.trim().is_empty() {
            if !minus_rag::is_valid_cf_account_id(acc) {
                return Json(json!({
                    "ok": false,
                    "error": "Geçersiz Cloudflare Account ID: yalnızca harf, rakam, '_' ve '-' (en fazla 64 karakter) kullanılabilir."
                }));
            }
            cfg.cf_account_id = acc.trim().to_string();
        }
    if let Some(tok) = body.get("cf_api_token").and_then(|v| v.as_str())
        && !tok.trim().is_empty() {
            cfg.cf_api_token = tok.trim().to_string();
        }
    match save_embed_config(&state.paths.data_dir, &cfg) {
        Ok(()) => Json(json!({
            "ok": true,
            "provider": cfg.provider,
            "api_url": cfg.api_url,
            "model": cfg.model,
            "has_api_key": !cfg.api_key.trim().is_empty(),
            "api_key_masked": mask_key(&cfg.api_key),
            "cf_model": cfg.cf_model,
            "cf_account_id_masked": mask_key(&cfg.cf_account_id),
            "has_cf_token": !cfg.cf_api_token.trim().is_empty(),
            "gemini_env_keys_count": discover_gemini_keys(&cfg).len(),
            "cloudflare_env_ready": !discover_cloudflare_accounts(&cfg).is_empty()
        })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

pub async fn api_rag_embed_test(State(state): State<Arc<AppState>>) -> Json<Value> {
    Json(test_cloud_embeddings(&state.paths.data_dir).await)
}

pub async fn api_rag_embed_control(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Json<Value> {
    let action = body.get("action").and_then(|v| v.as_str()).unwrap_or("stop");
    match action {
        "start" => {
            let paths = state.paths.clone();
            let sup = state.supervisor.clone();
            let res = tokio::task::spawn_blocking(move || start_embedding_server(&paths, &sup))
                .await
                .unwrap_or_else(|e| json!({ "ok": false, "error": e.to_string() }));
            Json(res)
        }
        "stop" => {
            let sup = state.supervisor.clone();
            let (stopped, running) = tokio::task::spawn_blocking(move || {
                let stopped = sup.stop_child("embed-server");
                let running = port_open(DEFAULT_EMBED_PORT);
                (stopped, running)
            })
            .await
            .unwrap_or((false, false));
            Json(json!({
                "ok": true,
                "stopped": stopped,
                "embed_server_running": running,
                "port": DEFAULT_EMBED_PORT
            }))
        }
        _ => Json(json!({ "ok": false, "error": "Sadece start veya stop desteklenir." })),
    }
}

pub async fn api_rag_ingest(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Json<Value> {
    const MAX_INGEST_BYTES: usize = 2 * 1024 * 1024;
    const MAX_CHUNKS: usize = 500;
    let path = body.get("path").and_then(|v| v.as_str()).unwrap_or("inline.md");
    let text = body.get("text").and_then(|v| v.as_str()).unwrap_or("");
    if text.len() > MAX_INGEST_BYTES {
        return Json(json!({ "ok": false, "error": "Metin 2 MB RAG ingest sınırını aşıyor." }));
    }
    let mut chunks = chunk_text_smart(text, 900, 120);
    if chunks.len() > MAX_CHUNKS {
        chunks.truncate(MAX_CHUNKS);
    }
    let embedded = embed_texts(&state.paths.data_dir, EmbedRole::Document, &chunks).await;
    let mode = embedded.as_ref().map_or("fts5_hash", |e| e.source.label());
    let neural_vecs = embedded.map(|e| e.vectors);
    let dim = neural_vecs.as_ref().and_then(|v| v.first()).map(|x| x.len()).unwrap_or(128);
    let data_dir = state.paths.data_dir.clone();
    let path_owned = path.to_string();
    let text_owned = text.to_string();
    let res = tokio::task::spawn_blocking(move || {
        let rag = RagStore::new(&data_dir);
        rag.ingest_text(&path_owned, "api", &text_owned, now_ms(), neural_vecs.as_deref())
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));
    match res {
        Ok(n) => Json(json!({ "ok": true, "chunks_added": n, "embedding_mode": mode, "embedding_dim": dim })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

pub async fn api_rag_search(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Json<Value> {
    let q = body.get("query").and_then(|v| v.as_str()).unwrap_or("");
    let limit = (body.get("limit").and_then(|v| v.as_u64()).unwrap_or(5) as usize).clamp(1, 50);
    let embedded = if q.trim().is_empty() { None } else { embed_texts(&state.paths.data_dir, EmbedRole::Query, &[q.to_string()]).await };
    let mode = embedded.as_ref().map_or("fts5_hash", |e| e.source.label());
    let q_emb = embedded.and_then(|mut e| e.vectors.pop());
    let dim = q_emb.as_ref().map(|v| v.len()).unwrap_or(128);
    let data_dir = state.paths.data_dir.clone();
    let q_owned = q.to_string();
    let hits = tokio::task::spawn_blocking(move || {
        let rag = RagStore::new(&data_dir);
        rag.search_hybrid(&q_owned, q_emb.as_deref(), limit)
    })
    .await
    .unwrap_or_default();
    Json(json!({
        "ok": true,
        "embedding_mode": mode,
        "embedding_dim": dim,
        "hits": hits
    }))
}

pub async fn api_rag_sync_folder(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Json<Value> {
    let dir = body.get("path").and_then(|v| v.as_str()).unwrap_or("").trim();
    if dir.is_empty() {
        return Json(json!({ "ok": false, "error": "Klasör yolu boş." }));
    }
    let raw_pb = PathBuf::from(dir);
    let cand = if raw_pb.is_absolute() { raw_pb } else { state.paths.root.join(raw_pb) };
    if crate::server::is_protected_windows_path(&cand) {
        return Json(json!({ "ok": false, "error": "Korumalı veya geçersiz klasör yolu indekslenemez." }));
    }
    if let Ok(meta) = std::fs::symlink_metadata(&cand)
        && meta.file_type().is_symlink()
    {
        return Json(json!({ "ok": false, "error": "Sembolik bağ (symlink) klasör indekslenemez." }));
    }
    let Ok(canon_root) = std::fs::canonicalize(&state.paths.root) else {
        return Json(json!({ "ok": false, "error": "Çalışma alanı kökü çözülemedi." }));
    };
    let Ok(canon_dir) = std::fs::canonicalize(&cand) else {
        return Json(json!({ "ok": false, "error": "Klasör bulunamadı." }));
    };
    if !canon_dir.starts_with(&canon_root) || crate::server::is_protected_windows_path(&canon_dir) {
        return Json(json!({ "ok": false, "error": "Güvenlik engeli: yalnızca çalışma alanı kökü içindeki klasörler indekslenebilir." }));
    }
    let rag = RagStore::new(&state.paths.data_dir);
    match rag.sync_folder_async(&canon_dir).await {
        Ok(v) => Json(v),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

#[cfg(test)]
mod tests {
    use super::mask_key;

    #[test]
    fn mask_key_handles_empty_short_and_multibyte_utf8() {
        assert_eq!(mask_key("   "), "");
        assert_eq!(mask_key("kısa123"), "••••");
        assert_eq!(mask_key("şğüöçİıAB123456"), "şğüö••••3456");
        assert_eq!(mask_key(concat!("AIza", "Sy1234567890")), "AIza••••7890");
    }

    #[test]
    fn embed_config_url_and_cf_account_validation_rejects_ssrf_and_path_traversal() {
        assert!(minus_rag::validate_cloud_embed_url(concat!("https", "://api.openai.com/v1/embeddings")).is_ok());
        assert!(minus_rag::validate_cloud_embed_url(concat!("http", "://api.openai.com/v1/embeddings")).is_err());
        assert!(minus_rag::validate_cloud_embed_url(concat!("https", "://127.0.0.1:18081/api")).is_err());
        assert!(minus_rag::validate_cloud_embed_url(concat!("https", "://169.254.169.254/latest/meta-data")).is_err());
        assert!(minus_rag::validate_cloud_embed_url(concat!("https", "://user:pass@api.openai.com/v1")).is_err());
        assert!(minus_rag::is_valid_cf_account_id("a1b2c3d4e5f6_09"));
        assert!(!minus_rag::is_valid_cf_account_id("../admin"));
        assert!(!minus_rag::is_valid_cf_account_id("acc?x=1"));
    }
}

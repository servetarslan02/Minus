//! Web araması uçları ve yedek kaynak ayarı (`data/web-search-config.json`).

use super::*;

fn config_path(data_dir: &Path) -> PathBuf {
    data_dir.join("web-search-config.json")
}

/// DuckDuckGo yanıt veremeyince anahtarsız Exa'ya sorulsun mu? Varsayılan açık. Dosya okunamıyorsa kapalı sayılır:
/// kullanıcı kapatmış olabilir, aramaları sormadan ikinci bir şirkete gitmesin.
pub(super) fn backup_enabled(data_dir: &Path) -> bool {
    match fs::read_to_string(config_path(data_dir)) {
        Ok(raw) => serde_json::from_str::<Value>(&raw).ok().and_then(|v| v["backup_enabled"].as_bool()).unwrap_or(false),
        Err(e) => e.kind() == std::io::ErrorKind::NotFound,
    }
}

fn config_json(backup: bool) -> Value {
    json!({ "ok": true, "backup_enabled": backup, "sources": web_search::status(backup) })
}

pub(super) async fn api_web_search_config_get(State(state): State<Arc<AppState>>) -> Json<Value> {
    Json(config_json(backup_enabled(&state.paths.data_dir)))
}

pub(super) async fn api_web_search_config_post(State(state): State<Arc<AppState>>, Json(body): Json<Value>) -> Response {
    let Some(backup) = body["backup_enabled"].as_bool() else {
        return (StatusCode::BAD_REQUEST, Json(json!({ "ok": false, "error": "backup_enabled true ya da false olmalı." }))).into_response();
    };
    let text = json!({ "backup_enabled": backup }).to_string();
    match write_atomic(&config_path(&state.paths.data_dir), text.as_bytes()) {
        Ok(()) => Json(config_json(backup)).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "ok": false, "error": format!("Ayar yazılamadı: {e}") }))).into_response(),
    }
}

pub(super) async fn api_web_search(State(state): State<Arc<AppState>>, Json(body): Json<Value>) -> Response {
    let query = body["query"].as_str().unwrap_or("").trim().to_string();
    let max_results = body["max_results"].as_u64().unwrap_or(5).min(20) as usize;
    let query_bg = query.clone();
    let found = tokio::task::spawn_blocking(move || web_search::search(&query_bg, max_results, backup_enabled(&state.paths.data_dir)))
        .await
        .unwrap_or_else(|e| Err(format!("Web arama görev hatası: {e}")));
    match found {
        Ok(mut found) => {
            for r in &mut found.results {
                if let Some(s) = r["snippet"].as_str() {
                    r["snippet"] = json!(minus_browser::redact_sensitive_text(s));
                }
            }
            Json(json!({ "ok": true, "query": query, "count": found.results.len(), "source": found.source, "results": found.results })).into_response()
        }
        Err(e) => (StatusCode::BAD_GATEWAY, Json(json!({ "ok": false, "error": e }))).into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_backup_is_on_until_switched_off_and_a_broken_file_means_off() {
        let (state, dir) = crate::server::tests::make_test_state("arama_yedek");
        let data = state.paths.data_dir.clone();
        assert!(backup_enabled(&data), "varsayılan açık");
        let post = |body: Value| api_web_search_config_post(State(state.clone()), Json(body));
        assert_eq!(post(json!({ "backup_enabled": false })).await.status(), StatusCode::OK);
        assert!(!backup_enabled(&data));
        let seen = api_web_search_config_get(State(state.clone())).await.0;
        assert_eq!(seen["backup_enabled"], false);
        assert!(!seen["sources"].to_string().contains("exa-free"), "{seen}");
        assert_eq!(post(json!({ "backup_enabled": "evet" })).await.status(), StatusCode::BAD_REQUEST);
        assert!(!backup_enabled(&data), "geçersiz istek ayarı değiştirmez");
        fs::write(config_path(&data), "{bozuk").unwrap();
        assert!(!backup_enabled(&data));
        assert_eq!(post(json!({ "backup_enabled": true })).await.status(), StatusCode::OK);
        assert!(backup_enabled(&data));
        let _ = fs::remove_dir_all(dir);
    }
}

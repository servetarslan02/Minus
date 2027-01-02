use super::*;

pub(super) fn build_api_router(state: Arc<AppState>) -> Router {
    let router = crate::v4::attach_v4_routes(Router::new())
        .merge(core_routes())
        .merge(model_routes())
        .merge(file_routes())
        .merge(data_routes());
    router
        .fallback(serve_static)
        .layer(axum::extract::DefaultBodyLimit::max(36 * 1024 * 1024))
        .layer(axum::middleware::from_fn(crate::v4::auth_mw::remote_auth_middleware))
        .layer(
            CorsLayer::new()
                .allow_origin(tower_http::cors::AllowOrigin::predicate(|origin, _| {
                    crate::v4::auth_mw::is_allowed_origin(origin.to_str().unwrap_or(""))
                }))
                .allow_methods([
                    axum::http::Method::GET,
                    axum::http::Method::POST,
                    axum::http::Method::PUT,
                    axum::http::Method::PATCH,
                    axum::http::Method::DELETE,
                    axum::http::Method::OPTIONS,
                ])
                .allow_headers([
                    header::AUTHORIZATION,
                    header::CONTENT_TYPE,
                    axum::http::HeaderName::from_static("x-api-key"),
                ])
                .max_age(std::time::Duration::from_secs(600)),
        )
        .with_state(state)
}

/// Durum, ölçüm ve sohbet uçları.
fn core_routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/metrics", get(api_metrics))
        .route("/api/ping", get(api_ping))
        .route("/api/health", get(api_health))
        .route("/api/status", get(api_status))
        .route("/api/slots", get(api_slots))
        .route("/api/sessions", get(api_list_sessions).post(api_create_session))
        .route("/api/sessions/{id}", get(api_get_session).delete(api_delete_session))
        .route("/api/sessions/{id}/character", get(characters::api_session_character).post(characters::api_set_session_character))
        .route("/api/sessions/{id}/sandbox", get(api_session_sandbox))
        .route("/api/sessions/{id}/checkpoint", get(api_session_checkpoint))
        .route("/api/sessions/{id}/send", post(api_send_message))
        .route("/api/sessions/{id}/stream", get(api_stream_reattach))
        .route("/api/sessions/{id}/stop", post(api_stop_stream))
        .route("/api/sessions/{id}/star", post(api_star_session))
        .route("/api/sessions/{id}/rename", post(api_rename_session))
        .route("/api/sessions/{id}/truncate", post(api_truncate_session))
        .route("/api/sessions/{id}/fork", post(api_fork_session))
        .route("/api/sessions/{id}/compact", post(api_compact_session))
        .route("/api/sessions/{id}/metrics", post(api_session_metrics))
        .route("/api/health-report", get(api_health_report))
}

/// Model, motor, bulut ve MCP uçları.
fn model_routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/models", get(api_models))
        .route("/api/models/configure", post(api_models_configure))
        .route("/api/models/compaction", post(api_models_compaction))
        .route("/api/models/server", post(api_models_server))
        .route("/api/strata/server", post(api_strata_server))
        .route("/api/strata/scan", post(api_strata_scan))
        .route("/api/strata/adopt", post(api_strata_adopt))
        .route("/api/strata/profile/delete", post(api_strata_profile_delete))
        .route("/api/strata/updates", get(api_strata_updates))
        .route("/api/strata/update", post(api_strata_update))
        .route("/api/strata/update/progress", get(api_strata_update_progress))
        .route("/api/strata/io-guard", get(api_io_guard_get).post(api_io_guard_post))
        .route("/api/dialog/pick", post(api_dialog_pick))
        .route("/api/cloud/providers", get(api_cloud_providers_list).post(api_cloud_providers_upsert))
        .route("/api/cloud/providers/activate", post(api_cloud_providers_activate))
        .route("/api/cloud/providers/test", post(api_cloud_providers_test))
        .route("/api/cloud/providers/{id}", delete(api_cloud_providers_delete))
        .route("/api/mcps", get(api_mcps_list).post(api_mcps_add))
        .route("/api/mcps/index", post(mcp_call::api_mcps_index))
        .route("/api/mcps/pool", get(api_mcps_pool_get))
        .route("/api/mcps/pool/reset", post(api_mcps_pool_reset))
        .route("/api/mcps/{name}", delete(api_mcps_delete))
        .route("/api/config", get(api_get_config).post(api_post_config))
        .route("/api/self-review/config", get(chat::self_review::api_self_review_config_get).post(chat::self_review::api_self_review_config_post))
        .route("/api/tools", get(api_tools))
        .route("/api/skills", get(api_skills))
        .route("/api/skills/{name}", post(api_save_skill).delete(api_delete_skill))
}

/// Dosya, çalışma alanı ve karşılaştırma uçları.
fn file_routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/file", get(api_file_read).post(api_file_write))
        .route("/api/local-image", get(api_local_image))
        .route("/api/local-media", get(api_local_media))
        .route("/api/preview", get(api_preview_page).post(api_preview_create))
        .route("/api/reveal-file", post(api_reveal_file))
        .route("/api/open-file", post(api_open_file))
        // 100 MB'lık dosya base64 ile 134 MB olur; genel gövde sınırı bu uca yetmez.
        .route("/api/upload-drop", post(api_upload_drop).layer(axum::extract::DefaultBodyLimit::max(141 * 1024 * 1024)))
        .route("/api/undo/revert-files", post(api_undo_revert_files))
        .route("/api/file-history/diff", get(api_file_history_diff))
        .route("/api/chat/compare", post(api_chat_compare))
        .route("/api/workspace/symbols", get(api_workspace_symbols))
        .route("/api/workspace/symbol-body", get(api_workspace_symbol_body))
}

/// Hafıza, not, görev, günlük, arama ve Kaggle uçları.
fn data_routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/memory", get(api_memory_list).post(api_memory_add))
        .route("/api/memory/backup", post(api_memory_backup))
        .route("/api/memory/consolidate", post(api_memory_consolidate))
        .route("/api/memory/episodic", get(api_memory_episodic_list))
        .route("/api/memory/episodic/{id}/to-skill", post(api_memory_episodic_to_skill))
        .route("/api/memory/prune", post(api_memory_prune))
        .route("/api/sessions/retention", post(api_sessions_retention))
        .route("/api/sessions/clean-images", post(api_sessions_clean_images))
        .route("/api/memory/{id}", delete(api_memory_del))
        .route("/api/memory/{id}/archive", post(api_memory_archive))
        .route("/api/notes", get(api_notes_list).post(api_notes_save))
        .route("/api/notes/{name}", get(api_notes_get).delete(api_notes_delete))
        .route("/api/todos", get(api_todos).post(api_todos_add))
        .route("/api/todos/update", post(api_todos_update))
        .route("/api/todos/delete", post(api_todos_delete))
        .route("/api/todos/clear", post(api_todos_clear))
        .route("/api/logs", get(api_logs_list))
        .route("/api/logs/{name}", get(api_logs_get))
        .route("/api/shell", post(api_shell))
        .route("/api/tools/call", post(api_tools_call))
        .route("/api/tools/cache/stats", get(api_tools_cache_stats))
        .route("/api/tools/cache/clear", post(api_tools_cache_clear))
        .route("/api/tools/health", get(api_tools_health))
        .route("/api/maintenance/rotate-logs", post(api_maintenance_rotate_logs))
        .route("/api/web-search", post(api_web_search))
        .route("/api/web-search/config", get(api_web_search_config_get).post(api_web_search_config_post))
        .route("/api/kaggle/pending", get(api_kaggle_pending))
        .route("/api/kaggle/resume", post(api_kaggle_resume))
        .route("/api/kaggle/dismiss", post(api_kaggle_dismiss))
}
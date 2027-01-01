//! v4 Modüler API & Protokol Merkezi Rotaları.

pub mod auth_mw;
pub mod engine;
pub mod extras;
pub mod proxy;
pub mod rag;
pub mod remote_api;
pub mod remote_gate;
pub mod system;
pub mod ops_remote;

use axum::{
    routing::{delete, get, post},
    Router,
};
use minus_agent::AppState;
use std::sync::Arc;

pub fn attach_v4_routes(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        // Çok protokollü dış ajan köprüsü (OpenAI Chat, Responses/Codex, Anthropic/Claude + /lean düşük bağlam)
        .route("/v1/models", get(proxy::v1_models))
        .route("/v1/chat/completions", post(proxy::v1_chat_completions))
        .route("/v1/responses", post(proxy::v1_responses))
        .route("/v1/messages", post(proxy::v1_messages))
        .route("/v1/embeddings", post(proxy::v1_embeddings))
        .route("/lean/v1/models", get(proxy::v1_models))
        .route("/lean/v1/chat/completions", post(proxy::v1_chat_completions_lean))
        .route("/lean/v1/responses", post(proxy::v1_responses_lean))
        .route("/lean/v1/messages", post(proxy::v1_messages_lean))
        .route("/api/monitor", get(proxy::api_monitor))
        .route("/api/monitor/replay/{id}", get(proxy::api_monitor_replay))
        .route("/api/stats", get(proxy::api_profile_stats))
        .route("/api/agents/launch-profile", post(proxy::api_agent_launch_profile))
        // Motor, VRAM planlayıcı & KV-slot
        .route("/api/engine/route", get(engine::api_engine_route))
        .route("/api/engine/offload-plan", post(engine::api_engine_offload_plan))
        .route("/api/engine/kv-slot/save", post(engine::api_kv_slot_save))
        .route("/api/engine/kv-slot/restore", post(engine::api_kv_slot_restore))
        // Hibrit RAG
        .route("/api/rag/stats", get(rag::api_rag_stats))
        .route("/api/rag/embed/config", get(rag::api_rag_embed_config_get).post(rag::api_rag_embed_config_post))
        .route("/api/rag/embed/test", post(rag::api_rag_embed_test))
        .route("/api/rag/embed/control", post(rag::api_rag_embed_control))
        .route("/api/rag/ingest", post(rag::api_rag_ingest))
        .route("/api/rag/search", post(rag::api_rag_search))
        .route("/api/rag/sync-folder", post(rag::api_rag_sync_folder))
        // Scheduler, Ses, Tarayıcı, Git, MCP, Auth, Eval
        .route("/api/scheduled-tasks", get(system::api_scheduled_tasks_list).post(system::api_scheduled_tasks_create))
        .route("/api/scheduled-tasks/{id}", delete(system::api_scheduled_tasks_delete))
        .route("/api/scheduled-tasks/{id}/toggle", post(system::api_scheduled_tasks_toggle))
        .route("/api/tool-tasks", get(system::api_tool_tasks_list))
        .route("/api/tool-tasks/{id}/cancel", post(system::api_tool_tasks_cancel))
        .route("/api/audio/control", post(system::api_audio_control))
        .route("/api/browser/cdp/start", post(system::api_browser_cdp_start))
        .route("/api/research/runs", get(system::api_research_list))
        .route("/api/project/git", post(system::api_project_git))
        .route("/mcp", post(system::api_mcp_server_endpoint))
        .route("/api/capabilities", get(system::api_capabilities))
        .route("/api/remote/tunnel", get(system::api_remote_tunnel_status))
        .route("/api/remote/tunnel/start", post(system::api_remote_tunnel_start))
        .route("/api/remote/tunnel/stop", post(system::api_remote_tunnel_stop))
        .route("/api/remote/config", get(auth_mw::api_remote_config_get).post(auth_mw::api_remote_config_post))
        // Telefon eşleştirme, cihazlar, onaylar ve acil kesme
        .route("/api/remote/pair/start", post(remote_api::api_pair_start))
        .route("/api/remote/pair/cancel", post(remote_api::api_pair_cancel))
        .route("/api/remote/pair/decide", post(remote_api::api_pair_decide))
        .route("/api/remote/pair/claim", post(remote_api::api_pair_claim))
        .route("/api/remote/pair/poll", post(remote_api::api_pair_poll))
        .route("/api/remote/pending", get(remote_api::api_pending))
        .route("/api/remote/devices/{id}", post(remote_api::api_device))
        .route("/api/remote/approvals/{id}", post(remote_api::api_approval))
        .route("/api/remote/cut", post(remote_api::api_cut))
        .route("/api/remote/me", get(remote_api::api_me))
        .route("/api/remote/me/forget", post(remote_api::api_forget_me))
        .route("/api/remote/sessions", get(remote_api::api_remote_sessions))
        .route("/api/remote/sessions/{id}/trust", post(remote_api::api_trust_session))
        .route("/api/remote/log", get(remote_api::api_remote_log))
        .route("/api/eval/run", post(system::api_eval_run))
        .route("/api/file-history", get(system::api_file_history_list))
        .route("/api/file-history/undo", post(system::api_file_history_undo))
        .route("/api/maintenance/backup-all", post(system::api_maintenance_backup_all))
        .route("/api/maintenance/auto-clean", post(system::api_maintenance_auto_clean))
        // Ek v4 rotaları (arşiv/dosya RAG, kütüphane, karakterler, kuyruk, ses, CDP, araştırma, YouTube, MCP import, Battle)
        .route("/api/rag/archive-sessions", post(extras::api_rag_archive_sessions))
        .route("/api/rag/ingest-file", post(extras::api_rag_ingest_file))
        .route("/api/library/templates", get(extras::api_library_list).post(extras::api_library_add))
        .route("/api/library/templates/{id}", delete(extras::api_library_delete))
        .route("/api/characters", get(extras::api_characters_list).post(extras::api_characters_upsert))
        .route("/api/characters/{id}", delete(extras::api_characters_delete))
        .route("/api/queue/{sid}", get(extras::api_queue_list).post(extras::api_queue_enqueue))
        .route("/api/queue/{sid}/pop", post(extras::api_queue_pop))
        .route("/api/queue/{sid}/{item_id}", delete(extras::api_queue_delete))
        .route("/api/workspace/files", get(extras::api_workspace_files))
        .route("/api/workspace/file", get(extras::api_workspace_file_read))
        .route("/api/chat/extract-attachment", post(extras::api_chat_extract_attachment))
        .route("/api/audio/tts", post(extras::api_audio_tts))
        .route("/api/audio/tts/stream-sentences", post(extras::api_audio_tts_stream_sentences))
        .route("/api/audio/stt", post(extras::api_audio_stt))
        .route("/api/audio/status", get(extras::api_audio_stt_status))
        .route("/api/browser/cdp/tabs", get(extras::api_cdp_tabs))
        .route("/api/browser/cdp/open", post(extras::api_cdp_open))
        .route("/api/browser/live/start", post(extras::api_browser_live_start))
        .route("/api/browser/live/stop", post(extras::api_browser_live_stop))
        .route("/api/browser/live/state", get(extras::api_browser_live_state))
        .route("/api/browser/live/frame", get(extras::api_browser_live_frame))
        .route("/api/browser/live/action", post(extras::api_browser_live_action))
        .route("/browser-home", get(extras::api_browser_home_page))
        .route("/api/browser/native/layout", post(extras::api_browser_native_layout))
        .route("/api/browser/native/action", post(extras::api_browser_native_action))
        .route("/api/browser/native/state", get(extras::api_browser_native_state))
        .route("/api/browser/native/extract", post(extras::api_browser_native_extract))
        .route("/api/browser/native/rag-save", post(extras::api_browser_native_rag_save))
        .route("/api/browser/parallel-fetch", post(extras::api_browser_parallel_fetch))
        .route("/api/memory/graph", get(extras::api_memory_graph_list).post(extras::api_memory_graph_add))
        .route("/api/memory/graph/{id}", delete(extras::api_memory_graph_delete))
        .route("/api/memory/auto-extract/config", get(extras::api_memory_auto_extract_config_get).post(extras::api_memory_auto_extract_config_post))
        .route("/api/research/run", post(extras::api_research_run))
        .route("/api/youtube/transcript", post(extras::api_youtube_transcript))
        .route("/api/mcp/import", post(extras::api_mcp_import))
        .route("/api/battle/compare", post(extras::api_battle_compare))
}

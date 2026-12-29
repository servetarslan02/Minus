//! Ek v4 domain modülleri: ses, canlı tarayıcı, kütüphane/kuyruk, çalışma alanı dosyaları, hafıza grafı, araştırma/battle.

pub mod audio;
pub mod browser_home;
mod browser_live;
pub use browser_home::api_browser_home_page;
pub mod library_queue;
pub mod memory_graph;
pub mod research_battle;
pub mod workspace_files;

pub use audio::{api_audio_stt, api_audio_stt_status, api_audio_tts, api_audio_tts_stream_sentences};
pub use browser_live::{
    api_browser_live_action, api_browser_live_frame, api_browser_live_start, api_browser_live_state,
    api_browser_live_stop, api_browser_native_action, api_browser_native_extract,
    api_browser_native_layout, api_browser_native_rag_save, api_browser_native_state,
    api_browser_parallel_fetch, api_cdp_open, api_cdp_tabs, parallel_fetch_pages,
    record_live_browser_action,
};
pub use library_queue::{
    api_characters_delete, api_characters_list, api_characters_upsert, api_library_add,
    api_library_delete, api_library_list, api_queue_delete, api_queue_enqueue, api_queue_list,
    api_queue_pop, api_rag_archive_sessions, api_rag_ingest_file,
};
pub use memory_graph::{
    api_memory_auto_extract_config_get, api_memory_auto_extract_config_post, api_memory_graph_add,
    api_memory_graph_delete, api_memory_graph_list, spawn_background_memory_extraction,
    spawn_background_memory_extraction_scoped, spawn_memory_embedding_for_id,
};
pub use research_battle::{
    api_battle_compare, api_mcp_import, api_research_run, api_youtube_transcript,
};
pub use workspace_files::{
    api_chat_extract_attachment, api_workspace_file_read, api_workspace_files,
};
pub(crate) use workspace_files::decode_base64_simple;
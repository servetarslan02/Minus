
mod text;
pub use text::*;
mod web_metrics;
pub use web_metrics::*;
mod records;
pub use records::*;

pub mod extras;

mod schema;

mod search;

pub mod sqlite_gate;

pub use extras::{
    episodic_run_to_skill, list_episodic_runs, recall_similar_episodic_run, record_episodic_run, CharacterCard,
    CharacterStore, LibraryStore,
};

pub use sqlite_gate::{open_sqlite_wal, with_db_write};

pub use context::normalize_workspace_key;

use rusqlite::{params, Connection, OptionalExtension};

use serde_json::{Map, Value};

use std::{
    fs,
    path::Path,
    time::SystemTime,
};

/// `yedek.py` kuralı: en fazla 4 haftalık/tarihli yedek klasörü tutulur.
pub const MAX_BACKUPS: usize = 4;

/// `global_ozet.py` / `hooks_bridge.py` kuralı: Büyük Özet bağlam bütçesi (karakter).
pub const GLOBAL_SUMMARY_MAX_CHARS: usize = 1800;

/// Oturum başında verilen hafızanın en çok kayıt sayısı ve toplam uzunluğu.
pub const SESSION_START_MEMORY_LIMIT: usize = 40;

pub const SESSION_START_MAX_CHARS: usize = 3000;

pub const MEMORY_LINE_MAX_CHARS: usize = 600;

/// Mesaja kendiliğinden eklenen en fazla kayıt sayısı.
pub const PROMPT_MEMORY_LIMIT: usize = 4;

pub use sqlite_gate::open_sqlite_ro;

pub mod compactions;

pub mod context;

pub mod graph;

pub mod maintenance;

mod notes;

pub mod notes_skills;

mod retention;

mod snapshot;

pub mod skills;

pub use context::{build_project_memory, build_prompt_context, build_session_start_context};

#[cfg(test)]
pub use graph::query_memory_edges;

pub use graph::{
    delete_memory_edge, find_memory_edges, memory_edge_stats, record_memory_edge, upsert_memory_edge, EdgeInput,
    EdgeQuery,
};

pub use search::{
    duplicate_of, memories_changed_since, memories_without_vector, search_memories, MemoryChanges, set_memory_vector, similarity_floor, vectors_complete, MemoryQuery, QueryVector, Relevance,
};

pub use maintenance::{
    compute_memory_quality_score, consolidate_memories, forget_session_episodes, prune_old_memories,
    record_memory_episode, search_sessions_history,
};

pub use notes::{
    delete_note, list_notes, note_versions, read_note, read_note_version, save_note, search_notes, similar_notes, NoteVersion, MAX_NOTE_BYTES,
};

pub use retention::{clean_old_images, Images, TOOL_IMAGE_NOTE, retention_clean_sessions_excluding};

#[cfg(test)]
pub use retention::{retention_clean_sessions, retention_find_old_sessions};

pub use snapshot::{backup_memory_db, check_db, outdated, overwrite_db, snapshot_db};

pub use notes_skills::{
    load_global_summary, save_global_summary,
};

pub use skills::{
    build_skill_catalog, create_skill, delete_skill, extract_skill_description, is_valid_skill_name,
    list_skill_catalog_entries, list_skills, read_skill, resolve_skill_dir, resolve_skill_mentions, save_skill, search_skills,
    skill_slug, skipped_skills, suggest_skill, MAX_SKILL_BYTES,
};

/// Testlerin kısa yazımı: genel alan, vektörsüz.
#[cfg(test)]
pub(crate) mod test_support;

#[cfg(test)]
mod workspace_tests;

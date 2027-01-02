//! Modele sunulan araçların adları. Bir aracın adı yalnız burada değişir.

pub const BROWSER_CONTROL: &str = "browser_control";
pub const CALL_EXPERT_TOOL: &str = "call_expert_tool";
pub const DESKTOP_CONTROL: &str = "desktop_control";
pub const EDIT_FILE: &str = "edit_file";
pub const FIND_FILES: &str = "find_files";
pub const FIND_TOOL: &str = "find_tool";
pub const LIST_BACKGROUND_JOBS: &str = "list_background_jobs";
pub const LIST_DIRECTORY: &str = "list_directory";
pub const MANAGE_TODOS: &str = "manage_todos";
pub const MEMORY_ADD: &str = "memory_add";
pub const MEMORY_SEARCH: &str = "memory_search";
pub const POWERSHELL: &str = "powershell";
pub const RAG_SEARCH: &str = "rag_search";
pub const READ_FILE: &str = "read_file";
pub const READ_SKILL: &str = "read_skill";
pub const RUN_BACKGROUND_JOB: &str = "run_background_job";
pub const SEARCH_FILES: &str = "search_files";
pub const STOP_BACKGROUND_JOB: &str = "stop_background_job";
pub const VIEW_BACKGROUND_JOB: &str = "view_background_job";
pub const WEB_FETCH_CONTENT: &str = "web_fetch_content";
pub const WEB_SEARCH: &str = "web_search";
pub const WRITE_FILE: &str = "write_file";

/// Bütün araç adları; kayıt ve arayüz eşleşmesi bununla sınanır.
pub const ALL: [&str; 22] = [
    BROWSER_CONTROL,
    CALL_EXPERT_TOOL,
    DESKTOP_CONTROL,
    EDIT_FILE,
    FIND_FILES,
    FIND_TOOL,
    LIST_BACKGROUND_JOBS,
    LIST_DIRECTORY,
    MANAGE_TODOS,
    MEMORY_ADD,
    MEMORY_SEARCH,
    POWERSHELL,
    RAG_SEARCH,
    READ_FILE,
    READ_SKILL,
    RUN_BACKGROUND_JOB,
    SEARCH_FILES,
    STOP_BACKGROUND_JOB,
    VIEW_BACKGROUND_JOB,
    WEB_FETCH_CONTENT,
    WEB_SEARCH,
    WRITE_FILE,
];

//! Minus'un ortak temeli: yollar, portlar, süreç yönetimi, ayar dosyaları.

mod files;
mod ini;
/// Ortak sınırlar ve sabitler.
pub mod limits;
mod instance;
mod model_config;
mod paths;
mod ports;
/// Araç adlarının tek kaynağı.
pub mod tool_names;
mod process;
mod self_kill;
mod shared;
mod supervisor;
pub mod text;
mod user_env;

pub use files::{persist_file, safe_open_under, safe_resolve_under, write_atomic};
pub use ini::{merge_ini_sections, parse_ini_sections, render_ini_sections, IniSections};
pub use instance::{InstanceError, InstanceInfo, InstanceLock};
pub use model_config::{
    find_field, read_active_model_from_yaml, read_compaction_threshold_from_yaml, read_max_iterations_from_yaml, write_compaction_threshold,
    read_max_tokens_from_yaml, read_reasoning_effort_from_yaml, ModelConfig,
};
pub use paths::AppPaths;
pub use ports::{
    find_available_port, is_browser_restricted_port, is_minus_port,
    llama_port, pid_listening_on, port_open, strata_port, web_port,
};
pub use process::{assign_child_to_global_job, assign_shell_to_job, kill_process_tree, Job};
pub use self_kill::{normalize_shell, self_kill_guard, SelfKillGuard};
pub use supervisor::{ManagedProcessInfo, ProcessSupervisor};
pub use shared::{drain_limited, wait_with_deadline, fail, home_var, local_url, since_epoch, sse_data, Locked, CREATE_NO_WINDOW};
pub use user_env::user_env;

use std::{
    env, fs,
    path::PathBuf,
    time::SystemTime,
};

/// Küçük harfe çevirir; Türkçe `İ`, `I` ve `ı` aynı `i` olur.
pub fn fold_tr_lower(s: &str) -> String {
    s.to_lowercase().replace('\u{0307}', "").replace('ı', "i")
}

pub fn now_ms() -> i64 {
    since_epoch(SystemTime::now()).as_millis() as i64
}

/// Betikler, ekler ve ara dosyalar için `%TEMP%\minus`.
pub fn minus_temp_dir() -> PathBuf {
    ensured(env::temp_dir().join("minus"))
}

fn ensured(dir: PathBuf) -> PathBuf {
    if let Err(e) = fs::create_dir_all(&dir) {
        eprintln!("[minus-core] {} oluşturulamadı: {e}", dir.display());
    }
    dir
}

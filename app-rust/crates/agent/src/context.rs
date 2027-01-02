//! Bağlam mühendisliği (`context.rs`):
//! - `AGENTS.md` / `CLAUDE.md` talimat dosyalarının okunması
//! - Prefix-Stable Prompt Caching (`prefix_boundary`: sabit önek vs dinamik sonek ayrımı)
//! - Paralel salt-okunur araç sınıflandırması (`is_read_only_tool`)
//! - `chat_generation_runs.db` checkpoint/resume + Prompt Queue deposu

use crate::{estimate_tokens, trim_head_tail};

use minus_core::now_ms;

use minus_memory::{open_sqlite_ro, with_db_write};

use rusqlite::params;

use serde::{Deserialize, Serialize};

use serde_json::{json, Value};

use std::{
    fs,
    path::{Path, PathBuf},
};

mod prompt;
pub use prompt::*;
mod prune;
pub use prune::*;
mod offload;
pub use offload::*;
mod tokens;
pub use tokens::*;
mod notices;
pub use notices::*;
mod clamp;
pub use clamp::*;
mod runs;
pub use runs::*;
mod metrics;
pub use metrics::*;

#[cfg(test)]
#[path = "context_tests.rs"]
mod tests;

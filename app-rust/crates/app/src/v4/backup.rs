//! Tam yedek: veritabanları, ayarlar, notlar ve beceriler tek klasörde, sıkıştırılmış ve doğrulanmış durur; geri yüklenir.

use axum::{extract::State, http::StatusCode, response::{IntoResponse, Response}, Json};

use minus_agent::AppState;

use minus_core::{now_ms, write_atomic, AppPaths};

use minus_memory::{outdated, overwrite_db, snapshot_db};

use minus_tools::audit_and_maintenance::{is_secret_name, mask_secrets};

use serde::{Deserialize, Serialize};

use serde_json::{json, Value};

use std::{
    collections::BTreeSet,
    fs::{self, File},
    io::{self, Write},
    path::{Component, Path, PathBuf},
    sync::{atomic::{AtomicUsize, Ordering}, Arc, Mutex},
};

mod manifest;
use manifest::*;
mod sources;
use sources::*;
mod save;
pub use save::*;
mod restore;
pub use restore::*;
mod heal;
pub use heal::*;
mod adopt;
pub use adopt::*;
mod api;
pub use api::*;

#[path = "backup_compare.rs"]
mod compare;

#[path = "backup_mirror.rs"]
mod mirror;

#[cfg(test)]
mod tests;

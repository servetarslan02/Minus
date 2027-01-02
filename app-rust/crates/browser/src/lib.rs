//! Tarayıcı otomasyonu (`minus-browser`):
//! - YouTube altyazısı
//! - Alan adı erişim politikası (`WebAccessPolicy`)
//! - Node.js gerektirmeyen CDP Edge/Chrome başlatıcı (`launch_cdp_browser`)
//! - Kişisel bilgi ve gizli anahtar gizleme

mod net_policy;
pub use net_policy::*;
mod redaction;
pub use redaction::*;
mod launch;
pub use launch::*;

pub mod cdp;

pub use cdp::{
    cdp_ensure_page_target_for_url, cdp_run_agent_tool, cdp_ws_command, fetch_youtube_transcript, youtube_video_id,
};

use minus_core::ProcessSupervisor;

use serde::{Deserialize, Serialize};

use serde_json::{json, Value};

use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::Arc,
};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(test)]
mod tests;

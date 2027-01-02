//! Headless Strata Motor Yöneticisi (`strata_mgr.rs`):
//! Strata masaüstü arayüzünü (:47831) açmadan doğrudan `python.exe -m serve.server --engine strata`
//! (→ `strata.exe` + `strata-vision.exe`) sürecini Minus alt süreci olarak başlatır, durdurur ve
//! `%USERPROFILE%\.strata\data\native-instances\*.json` yapılandırmalarını güvenle okur/günceller.

use crate::{start_llama_server, stop_llama_server, strata_settings, AppState};

use minus_core::port_open;

use serde_json::{json, Value};

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Mutex, OnceLock},
    time::Duration,
};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

mod active;
pub use active::*;
mod paths;
pub use paths::*;
mod args;
pub(crate) use args::*;
mod budget;
use budget::*;
mod profile_read;
pub use profile_read::*;
mod profile_save;
pub use profile_save::*;
mod profile_store;
pub use profile_store::*;
mod process;
pub use process::*;
mod lifecycle;
pub use lifecycle::*;
mod adopt;
pub use adopt::*;

#[cfg(test)]
mod tests;

#[cfg(test)]
mod left_over_tests;

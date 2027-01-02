//! Düzenleme öncesi dosya geçmişi (geri alma) ve salt okunur Git.

use minus_core::now_ms;

use serde_json::{json, Value};

use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        atomic::Ordering,
        Mutex,
    },
};

mod paths;
use paths::*;
mod entry;
pub use entry::*;
mod disk;
use disk::*;
mod history;
pub use history::*;
mod git;
pub use git::*;

#[cfg(test)]
mod tests;

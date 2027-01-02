//! Strata güncellemesi. İş arka planda yürür: arayüz `progress()` ile izler, kapanıp açılsa da
//! süren işe yeniden bağlanır. Çalışan model iş için durdurulur, iş nasıl biterse bitsin yeniden açılır.

use crate::{
    strata_mgr::{
        active_strata_profile, allowed_strata_profile_roots, canonicalize_script_in_dir, configure_isolated_python_cmd, find_strata_runtime,
        is_strata_managed_by_minus, local_appdata_dir, parse_semver_key, run_command_output_with_timeout, start_strata_server,
        stop_strata_server, strip_utf8_bom,
    },
    AppState,
};

use minus_core::port_open;

use serde::Serialize;

use serde_json::{json, Value};

use std::{
    fs,
    io::{BufRead, BufReader, Read},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, RecvTimeoutError},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

mod progress;
pub use progress::*;
mod run;
pub use run::*;
mod cleanup;
use cleanup::*;

#[cfg(test)]
mod tests;

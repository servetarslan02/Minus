use minus_core::ProcessSupervisor;

use serde::{Deserialize, Serialize};

use serde_json::{json, Value};

use std::{
    collections::{HashMap, HashSet, VecDeque},
    fs,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, OnceLock,
    },
    time::{Duration, Instant},
};

mod config;
pub use config::*;
mod throttle;
pub use throttle::*;
mod service;
pub use service::*;
mod monitor;
use monitor::*;

#[cfg(not(windows))]
mod win_io {
    pub struct SystemDiskMonitor;
    impl SystemDiskMonitor {
        pub fn new() -> Self {
            Self
        }
        pub fn sample(&mut self) -> (f64, f64) {
            (0.0, 0.0)
        }
        pub fn total_bytes(&self) -> Option<u64> {
            None
        }
        pub fn busiest_heat(&mut self) -> Option<(i32, i32)> {
            None
        }
    }
    pub fn discover_external_engine_pids(_strata_port: u16, _llama_port: u16) -> Vec<(u32, String)> {
        Vec::new()
    }
    pub fn collect_process_tree(roots: &[u32]) -> (Vec<u32>, Vec<u32>) {
        (roots.to_vec(), Vec::new())
    }
    pub fn get_process_io_counters(_pid: u32) -> Option<(u64, u64)> {
        None
    }
    pub fn paged_bytes(_pid: u32) -> Option<u64> {
        None
    }
    pub struct SuspendGuard;
    impl SuspendGuard {
        pub fn suspend_pids(_pids: &[u32]) -> Self {
            Self
        }
    }
}

#[cfg(windows)]
mod win_io;

#[cfg(test)]
mod tests;

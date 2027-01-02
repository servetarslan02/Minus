//! Windows sistem telemetrisi (1 saniyelik arka plan örnekleyici: RAM, CPU + sıcaklık, Disk, NVML GPU).

use serde_json::{json, Value};

use std::{
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex, OnceLock,
    },
    time::Duration,
};

mod snapshot;
pub use snapshot::*;
mod ram;
use ram::*;
mod cpu;
use cpu::*;
mod disk;
use disk::*;
mod gpu;
use gpu::*;

#[cfg(test)]
mod tests;

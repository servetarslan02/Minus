//! Arka planda süren komutlar: `run_background_job` ile açılanlar ve süresi dolup arka plana alınan kabuk komutları.
//! Her işi bir izleyici bekler; bitince sonucu sohbete kendisi ulaştırır.

use super::*;

use std::io::Read;

use std::process::{Child, ExitStatus};

use std::sync::atomic::{AtomicU64, Ordering};

use std::sync::{Condvar, LazyLock, MutexGuard};

use std::thread::JoinHandle;

use std::time::Instant;

mod job;
pub(crate) use job::*;
mod recall;
pub(super) use recall::*;
mod process;
pub(super) use process::*;
mod tool;
pub(super) use tool::*;

#[cfg(test)]
pub(super) mod tests;

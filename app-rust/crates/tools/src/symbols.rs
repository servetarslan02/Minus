//! Kod zekâsı: dosyadaki tanımlar, bir adın tanımı ve kullanıldığı yerler. Gerçek ayrıştırıcıya (tree-sitter) dayanır.
//! Yalnızca sorulunca çalışır; arka planda iş parçacığı, zamanlayıcı ya da dosya izleyicisi yoktur.
use ignore::{WalkBuilder, WalkState};

use minus_memory::normalize_tr_lower;

use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc, LazyLock, Mutex, MutexGuard,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant, SystemTime},
};

use tree_sitter::{Language, Node, ParseOptions, ParseState, Parser, Tree};

mod lang;
pub use lang::*;
mod parse;
use parse::*;
mod cache;
use cache::*;
mod find;
pub use find::*;

const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;

/// Bellekte tutulan en çok sembol; yaklaşık 50 MB eder.
const MAX_CACHED_SYMBOLS: usize = 200_000;

/// Çok geniş bir klasör (ör. bütün disk) verilirse arama burada kesilir ve eksik olduğu söylenir.
const SCAN_BUDGET: Duration = Duration::from_secs(10);

/// Bir dosyanın ayrıştırılması en çok bu kadar sürer; bozuk ya da üretilmiş tek dosya aramayı bekletmez.
const PARSE_BUDGET: Duration = Duration::from_secs(2);

const SIGNATURE_CHARS: usize = 140;

const SKIP_DIRS: &[&str] = &["node_modules", "target", "dist", "ui-dist", "__pycache__", "venv", "yedekler"];

#[cfg(test)]
mod tests;

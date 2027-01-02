//! ripgrep motoru (grep-searcher + grep-regex + ignore + globset) üzerinde dosya içi arama ve ada göre dosya bulma.
//! Harici süreç açmaz; paralel gezinir, `.gitignore` kurallarına uyar, UTF-16 (BOM) dosyaları çözer.

use globset::{GlobBuilder, GlobMatcher};

use grep_matcher::{LineTerminator, Matcher};

use grep_regex::{RegexMatcher, RegexMatcherBuilder};

use grep_searcher::{BinaryDetection, Searcher, SearcherBuilder, Sink, SinkContext, SinkMatch};

use crate::file_watch::{folder_state, FolderState, SKIP_DIRS as FOLDER_STATE_SKIPS};

use ignore::{WalkBuilder, WalkState};

use std::collections::HashMap;

use std::path::{Path, PathBuf};

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use std::sync::{Arc, Mutex, RwLock};

use std::time::{Duration, Instant, SystemTime};

mod matching;
pub use matching::*;
mod content;
pub use content::*;
mod listing;
pub use listing::*;

#[cfg(test)]
mod tests;

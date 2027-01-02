//! Beceriler: `beceriler/<ad>/SKILL.md` klasörleri (Agent Skills biçimi, agentskills.io).
//!
//! Tek gerçek kaynak dosyadır; kullanıcı klasörü elle de düzenler. Klasör her çağrıda taranır, yalnızca tarihi ya da
//! boyutu değişen dosya yeniden okunur. Katalog, arama, öneri, `@ad` çağrısı ve arayüz aynı listeyi kullanır.
//! Üzerine yazılan `SKILL.md` ve silinen beceri klasörü `veri/beceri-gecmisi/<ad>/` altında kalır.

use minus_core::safe_resolve_under;

use serde_json::{json, Map, Value};

use std::{
    collections::{HashMap, HashSet},
    fs, io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, OnceLock},
    time::{Duration, SystemTime},
};

mod parse;
pub use parse::*;
mod catalog;
pub use catalog::*;
mod mentions;
pub use mentions::*;
mod edit;
pub use edit::*;

#[cfg(test)]
mod tests;

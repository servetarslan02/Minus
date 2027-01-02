//! PowerShell ve cmd metnini çalıştırmadan okur: takma adları, değişkenleri, metin birleştirmelerini, borularla akan
//! yolları ve iç içe kabukları çözüp çalışacak komutları tek tek çıkarır. Bilinemeyen parça `UNKNOWN` ile işaretlenir.
//!
//! `tree-sitter-powershell` 0.26.6 denendi: en sık yazılan `$env:USERPROFILE\klasör` biçimini okuyamadığı için alınmadı.

use super::paths::{home, Place};

use std::collections::{HashMap, HashSet};

mod value;
pub use value::*;
mod interp;
pub use interp::*;
mod cmd;
pub use cmd::*;

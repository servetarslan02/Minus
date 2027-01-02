//! Profildeki ayarın motora gerçekten ulaşması.
//!
//! Strata'nın başlatıcısı profilin her anahtarını okumaz: kimini yalnızca kendi masaüstü uygulaması taşır, kimini
//! Qwen4 kuralları ezer, `user_args` ise hepsinin üstüne yazılır. Buradaki kurallar o başlatıcıya göre yazıldı
//! (`serve/server.py`, `serve/qwen4_kind.py`, `strata_control/user_args.py`; Strata 0.2.48).

use serde_json::{json, Map, Value};

mod kinds;
pub(crate) use kinds::*;
mod args;
pub(crate) use args::*;
mod speculation;
pub(crate) use speculation::*;
mod validate;
pub use validate::*;

#[cfg(test)]
#[path = "strata_kayit_testleri.rs"]
mod kayit_testleri;

#[cfg(test)]
mod tests;

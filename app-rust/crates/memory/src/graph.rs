//! Çift zamanlı bilgi grafı. Her ilişki iki ayrı zamanı taşır: gerçekte ne zaman geçerliydi (`valid_from`,
//! `valid_until`) ve biz bunu ne zaman öğrendik (`created_at`), ne zaman geçersiz saydık (`expired_at`).
//! Eski bilgi silinmez; "o gün ne doğruydu" ve "o gün ne biliyorduk" soruları ayrı ayrı yanıtlanır.

use crate::{
    normalize_workspace_key, open_sqlite_ro,
    search::{fold, words, Relevance, STOPWORDS},
    table_exists, with_db_write,
};

use rusqlite::{params, params_from_iter, types::Value as SqlValue, Connection, OptionalExtension, Row, TransactionBehavior};

use serde_json::{json, Value};

use std::{
    collections::{HashMap, HashSet},
    path::Path,
    sync::LazyLock,
};

mod store;
pub use store::*;
mod write;
pub use write::*;
mod stems;
use stems::*;
mod query;
pub use query::*;

/// Testlerin kısa yazımı.
#[cfg(test)]
pub(crate) mod test_support;

#[cfg(test)]
mod p13_graph_tests;

#[cfg(test)]
mod tests;

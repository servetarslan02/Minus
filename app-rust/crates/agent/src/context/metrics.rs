//! Sıkıştırma sayaçları.

use minus_core::Locked as _;
use super::*;

/// Bağlam sıkıştırma sayaçları (`/metrics`).
pub(super) static COMPACTION_COUNTS: std::sync::Mutex<std::collections::BTreeMap<&'static str, u64>> = std::sync::Mutex::new(std::collections::BTreeMap::new());

/// `reason`: `auto`, `manual`, `overflow_retry` ya da `length_exhausted_retry`; `source`: özeti kimin yazdığı.
pub fn record_compaction_metric(reason: &'static str, source: &'static str, tokens_saved: u64) {
    let mut counts = COMPACTION_COUNTS.locked();
    for (key, amount) in [("total", 1), (reason, 1), (source, 1), ("tokens_saved", tokens_saved)] {
        *counts.entry(key).or_default() += amount;
    }
}

pub fn compaction_metrics_snapshot() -> Value {
    json!(*COMPACTION_COUNTS.locked())
}

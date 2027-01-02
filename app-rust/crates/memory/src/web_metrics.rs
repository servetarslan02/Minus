//! Web ölçümlerini saklar.

use super::*;

pub(super) type WebMetricsCacheEntry = (Option<SystemTime>, u64, Map<String, Value>);

pub(super) fn web_metrics_cache() -> &'static std::sync::Mutex<std::collections::HashMap<std::path::PathBuf, WebMetricsCacheEntry>> {
    static CACHE: std::sync::OnceLock<
        std::sync::Mutex<std::collections::HashMap<std::path::PathBuf, WebMetricsCacheEntry>>,
    > = std::sync::OnceLock::new();
    CACHE.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

pub fn load_web_metrics(path: &Path) -> Map<String, Value> {
    let meta_sig = fs::metadata(path)
        .ok()
        .map(|m| (m.modified().ok(), m.len()));
    let Some((mtime, len)) = meta_sig else {
        if let Ok(mut g) = web_metrics_cache().lock() {
            g.remove(path);
        }
        return Map::new();
    };
    if let Ok(g) = web_metrics_cache().lock()
        && let Some((c_mtime, c_len, c_map)) = g.get(path)
        && *c_mtime == mtime
        && *c_len == len
    {
        return c_map.clone();
    }
    let map = fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();
    if let Ok(mut g) = web_metrics_cache().lock() {
        if g.len() >= 16 && !g.contains_key(path) {
            g.clear();
        }
        g.insert(path.to_path_buf(), (mtime, len, map.clone()));
    }
    map
}

pub fn save_web_metrics(path: &Path, map: &Map<String, Value>) {
    let Ok(s) = serde_json::to_string(&Value::Object(map.clone())) else {
        return;
    };
    if minus_core::write_atomic(path, s.as_bytes()).is_err() {
        return;
    }
    if let Ok(meta) = fs::metadata(path)
        && let Ok(mut g) = web_metrics_cache().lock()
    {
        if g.len() >= 16 && !g.contains_key(path) {
            g.clear();
        }
        g.insert(
            path.to_path_buf(),
            (meta.modified().ok(), meta.len(), map.clone()),
        );
    }
}

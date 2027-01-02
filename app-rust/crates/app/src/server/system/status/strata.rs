//! Çalışan Strata örneklerinden ölçüm okur.

use super::*;

pub(in super::super) fn load_strata_instances() -> Vec<(u16, String)> {
    use std::sync::OnceLock;
    use std::time::{Instant, SystemTime};
    type StrataInstancesCache = OnceLock<Mutex<Option<(Instant, Vec<(u16, String)>)>>>;
    static CACHE: StrataInstancesCache = OnceLock::new();
    let cell = CACHE.get_or_init(|| Mutex::new(None));
    if let Ok(guard) = cell.lock()
        && let Some((ts, ref val)) = *guard
            && ts.elapsed() < Duration::from_secs(5) {
                return val.clone();
            }
    let mut dated: Vec<(SystemTime, u16, String)> = Vec::new();
    add_running_instances(&mut dated);
    add_saved_instances(&mut dated);
    dated.sort_by_key(|a| std::cmp::Reverse(a.0));
    let mut found: Vec<(u16, String)> = Vec::new();
    // Aynı portta farklı api_key varsa hepsini dene (yalnızca birebir (port, key) çiftlerini tekilleştir).
    for (_, p, key) in dated {
        if found.iter().all(|(ep, ek)| *ep != p || *ek != key) {
            found.push((p, key));
        }
    }
    if let Ok(mut guard) = cell.lock() {
        *guard = Some((Instant::now(), found.clone()));
    }
    found
}

fn add_running_instances(dated: &mut Vec<(std::time::SystemTime, u16, String)>) {
    // 1) Önce çalışan Strata sunucusunun aktif süreç dosyasından (procs/*.json, role=server) portu ve config yolunu oku.
    if let Ok(local_app) = env::var("LOCALAPPDATA") {
        let procs_dir = PathBuf::from(local_app).join("Strata").join("procs");
        if let Ok(entries) = fs::read_dir(procs_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()) != Some("json") {
                    continue;
                }
                let mtime = entry
                    .metadata()
                    .and_then(|m| m.modified())
                    .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
                if let Ok(raw) = fs::read_to_string(&path)
                    && let Ok(v) = serde_json::from_str::<Value>(&raw) {
                        if v.get("role").and_then(|x| x.as_str()) != Some("server") {
                            continue;
                        }
                        if let Some(cmd) = v.get("cmd").and_then(|x| x.as_array()) {
                            let mut proc_port: u16 = 0;
                            let mut cfg_path: Option<String> = None;
                            let mut i = 0;
                            while i < cmd.len() {
                                if let Some(arg) = cmd[i].as_str() {
                                    if arg == "--port" && i + 1 < cmd.len() {
                                        if let Some(ps) = cmd[i + 1].as_str() {
                                            proc_port = ps.parse::<u16>().unwrap_or(0);
                                        }
                                        i += 1;
                                    } else if arg == "--config" && i + 1 < cmd.len() {
                                        if let Some(cs) = cmd[i + 1].as_str() {
                                            cfg_path = Some(cs.to_string());
                                        }
                                        i += 1;
                                    }
                                }
                                i += 1;
                            }
                            if proc_port > 0 {
                                let mut key = String::new();
                                if let Some(cp) = cfg_path
                                    && let Some(safe_cp) = validate_strata_proc_config_path(&cp)
                                    && let Ok(cfg_raw) = fs::read_to_string(&safe_cp)
                                    && let Ok(cfg_v) = serde_json::from_str::<Value>(&cfg_raw)
                                {
                                    key = cfg_v
                                        .get("api_key")
                                        .and_then(|x| x.as_str())
                                        .unwrap_or("")
                                        .trim()
                                        .to_string();
                                }
                                if key.is_empty()
                                    && let Some(gk) = minus_agent::get_strata_api_key() {
                                        key = gk;
                                    }
                                // Aktif süreç kaydını en öne almak için mtime + 60sn öncelik ver.
                                let boosted = mtime + Duration::from_secs(60);
                                dated.push((boosted, proc_port, key));
                            }
                        }
                    }
            }
        }
    }
}

fn add_saved_instances(dated: &mut Vec<(std::time::SystemTime, u16, String)>) {
    // 2) native-instances/*.json dosyalarındaki tüm (port, api_key) çiftlerini topla.
    if let Ok(home) = minus_core::home_var() {
        let dir = PathBuf::from(home).join(".strata").join("data").join("native-instances");
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()) != Some("json") {
                    continue;
                }
                let mtime = entry
                    .metadata()
                    .and_then(|m| m.modified())
                    .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
                if let Ok(raw) = fs::read_to_string(&path)
                    && let Ok(v) = serde_json::from_str::<Value>(raw.strip_prefix('\u{FEFF}').unwrap_or(&raw))
                {
                    let p = v
                        .get("port")
                        .and_then(|x| x.as_u64())
                        .and_then(|n| u16::try_from(n).ok())
                        .unwrap_or(0);
                    let key = v
                        .get("api_key")
                        .and_then(|x| x.as_str())
                        .unwrap_or("")
                        .trim()
                        .to_string();
                    if p > 0 {
                        dated.push((mtime, p, key));
                    }
                }
            }
        }
    }
}

pub(super) fn extract_strata_token_from_html(html: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let idx = lower.find("name=\"strata-token\"").or_else(|| lower.find("name='strata-token'"))?;
    let tag_start = html[..idx].rfind('<').unwrap_or(0);
    let tag_end = html[idx..].find('>').map(|o| idx + o).unwrap_or(html.len());
    let tag = &html[tag_start..tag_end];
    let tag_lower = tag.to_ascii_lowercase();
    let c_idx = tag_lower.find("content=")?;
    let after = &tag[c_idx + "content=".len()..];
    let quote = after.bytes().next()?;
    if quote != b'"' && quote != b'\'' {
        return None;
    }
    let rest = &after[1..];
    let end = rest.find(quote as char)?;
    let tok = rest[..end].trim();
    if tok.is_empty() { None } else { Some(tok.to_string()) }
}

pub(super) async fn fetch_strata_control_token(http: &Client, strata_port: u16, force_refresh: bool) -> Option<String> {
    use std::sync::OnceLock;
    static TOKEN_CACHE: OnceLock<Mutex<Option<(u16, String)>>> = OnceLock::new();
    let cell = TOKEN_CACHE.get_or_init(|| Mutex::new(None));
    if !force_refresh
        && let Ok(guard) = cell.lock()
            && let Some((p, ref tok)) = *guard
                && p == strata_port && !tok.is_empty() {
                    return Some(tok.clone());
                }
    let resp = http
        .get(format!("{}/", minus_core::local_url(strata_port)))
        .timeout(Duration::from_millis(400))
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let html = resp.text().await.ok()?;
    let tok = extract_strata_token_from_html(&html)?;
    if let Ok(mut guard) = cell.lock() {
        *guard = Some((strata_port, tok.clone()));
    }
    Some(tok)
}

pub(in super::super) async fn fetch_strata_loaded_ctx(http: &Client, strata_port: u16) -> Option<u64> {
    use std::sync::OnceLock;
    use std::time::Instant;
    type StrataCtxCache = OnceLock<Mutex<Option<(u16, Instant, Option<u64>)>>>;
    static CTX_CACHE: StrataCtxCache = OnceLock::new();
    let cell = CTX_CACHE.get_or_init(|| Mutex::new(None));
    if let Ok(guard) = cell.lock()
        && let Some((cached_port, ts, val)) = *guard
            && cached_port == strata_port && ts.elapsed() < Duration::from_secs(2) {
                return val;
            }
    let mut req = http
        .get(format!("{}/v1/models", minus_core::local_url(strata_port)))
        .timeout(Duration::from_millis(600));
    if let Some(key) = minus_agent::get_strata_api_key() {
        req = req.bearer_auth(key);
    }
    let out = match req.send().await {
        Ok(r) if r.status().is_success() => r.json::<Value>().await.ok().and_then(|v| {
            let arr = v.get("data")?.as_array()?;
            let loaded = arr
                .iter()
                .find(|m| m.pointer("/status/value").and_then(|s| s.as_str()) == Some("loaded"))
                .or_else(|| arr.first())?;
            loaded
                .pointer("/meta/n_ctx")
                .or_else(|| loaded.get("context_length"))
                .and_then(|x| x.as_u64())
                .filter(|&x| x > 0)
        }),
        _ => None,
    };
    if let Ok(mut guard) = cell.lock() {
        *guard = Some((strata_port, Instant::now(), out));
    }
    out
}

pub(in super::super) async fn fetch_strata_monitor_json_fresh(
    http: &Client,
    strata_port: u16,
    bypass_cache: bool,
) -> Option<Value> {
    use std::sync::OnceLock;
    use std::time::Instant;
    type StrataJsonCache = OnceLock<Mutex<Option<(u16, Instant, Option<Value>)>>>;
    static MON_CACHE: StrataJsonCache = OnceLock::new();
    let cell = MON_CACHE.get_or_init(|| Mutex::new(None));

    if !bypass_cache
        && let Ok(guard) = cell.lock()
            && let Some((cached_port, ts, ref cached_val)) = *guard
            && cached_port == strata_port {
                let ttl = if cached_val.is_some() {
                    Duration::from_millis(200)
                } else {
                    Duration::from_secs(2)
                };
                if ts.elapsed() < ttl {
                    return cached_val.clone();
                }
            }

    for attempt in 0..2 {
        let Some(tok) = fetch_strata_control_token(http, strata_port, attempt == 1).await else {
            break;
        };
        let resp = http
            .get(format!("{}/api/monitor", minus_core::local_url(strata_port)))
            .header(header::ACCEPT, "application/json")
            .header("x-strata-token", tok)
            .timeout(Duration::from_millis(500))
            .send()
            .await;
        match resp {
            Ok(r) if r.status().is_success() => {
                if let Ok(v) = r.json::<Value>().await
                    && (v.get("phase").is_some() || v.get("requests").is_some()) {
                        if let Ok(mut guard) = cell.lock() {
                            *guard = Some((strata_port, Instant::now(), Some(v.clone())));
                        }
                        return Some(v);
                    }
                break;
            }
            Ok(r) if r.status().as_u16() == 401 || r.status().as_u16() == 403 => {
                continue;
            }
            _ => break,
        }
    }

    if let Ok(mut guard) = cell.lock() {
        *guard = Some((strata_port, Instant::now(), None));
    }
    None
}

/// Ayarlı porttaki Strata'nın hız ve istek sayaçları.
pub(in super::super) async fn fetch_strata_metrics_json(http: &Client, strata_port: u16, bypass_cache: bool) -> Option<Value> {
    use std::time::Instant;
    type Cached = (u16, Instant, Option<Value>);
    static CACHE: Mutex<Option<Cached>> = Mutex::new(None);
    if !bypass_cache && let Some((port, at, value)) = &*CACHE.locked() {
        let ttl = Duration::from_millis(if value.is_some() { 200 } else { 500 });
        if *port == strata_port && at.elapsed() < ttl {
            return value.clone();
        }
    }
    let value = read_strata_metrics(http, strata_port).await;
    *CACHE.locked() = Some((strata_port, Instant::now(), value.clone()));
    value
}

pub(super) async fn read_strata_metrics(http: &Client, port: u16) -> Option<Value> {
    if !tokio::task::spawn_blocking(move || port_open(port)).await.unwrap_or(false) {
        return None;
    }
    let mut keys: Vec<String> = minus_agent::get_strata_api_key().into_iter().collect();
    keys.extend(load_strata_instances().into_iter().filter(|(p, _)| *p == port).map(|(_, key)| key));
    keys.push(String::new());
    let mut tried: Vec<String> = Vec::new();
    for key in keys {
        if tried.contains(&key) {
            continue;
        }
        let mut req = http
            .get(format!("{}/metrics", minus_core::local_url(port)))
            .header(header::ACCEPT, "application/json")
            .timeout(Duration::from_millis(800));
        if !key.is_empty() {
            req = req.bearer_auth(&key);
        }
        tried.push(key);
        if let Ok(resp) = req.send().await
            && resp.status().is_success()
            && let Ok(v) = resp.json::<Value>().await
            && (v.get("live").is_some() || v.get("totals").is_some())
        {
            return Some(v);
        }
    }
    None
}

pub(in super::super) fn strata_prefill_of(obj: &Value) -> Option<f64> {
    if let Some(direct) = obj
        .get("prefill_tok_s")
        .or_else(|| obj.get("prompt_tok_s"))
        .or_else(|| obj.get("prefill_tok_s_mean"))
        .and_then(|v| v.as_f64())
        .filter(|&x| x.is_finite() && x > 0.0)
    {
        return Some(direct);
    }
    let pm = obj.get("prompt_ms").and_then(|v| v.as_f64())?;
    let uncached = obj
        .get("prompt_read")
        .and_then(|v| v.as_f64())
        .unwrap_or_else(|| {
            let pt = obj.get("prompt_tokens").and_then(|v| v.as_f64()).unwrap_or(0.0);
            let reused = obj.get("reused").and_then(|v| v.as_f64()).unwrap_or(0.0);
            (pt - reused).max(0.0)
        });
    if pm > 0.0 && uncached > 0.0 {
        Some(uncached / (pm / 1000.0))
    } else {
        None
    }
}

pub(super) fn validate_strata_proc_config_path(raw: &str) -> Option<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let canon = fs::canonicalize(Path::new(trimmed)).ok()?;
    if !canon.is_file() {
        return None;
    }
    let ext_ok = canon
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("json"));
    if !ext_ok || crate::server::tools_fs::is_protected_windows_path(&canon) {
        return None;
    }
    if fs::metadata(&canon).map(|m| m.len() > 2 * 1024 * 1024).unwrap_or(true) {
        return None;
    }
    let mut allowed_roots: Vec<PathBuf> = Vec::new();
    if let Ok(local_app) = env::var("LOCALAPPDATA") {
        allowed_roots.push(PathBuf::from(local_app).join("Strata"));
    }
    if let Ok(app_data) = env::var("APPDATA") {
        allowed_roots.push(PathBuf::from(app_data).join("Strata"));
    }
    if let Ok(home) = minus_core::home_var() {
        let h = PathBuf::from(home);
        allowed_roots.push(h.join(".strata"));
        allowed_roots.push(h.join("AppData").join("Local").join("Strata"));
        allowed_roots.push(h.join("AppData").join("Roaming").join("Strata"));
    }
    let in_allowed = allowed_roots
        .into_iter()
        .filter_map(|r| fs::canonicalize(r).ok())
        .any(|cr| canon.starts_with(&cr));
    if in_allowed { Some(canon) } else { None }
}

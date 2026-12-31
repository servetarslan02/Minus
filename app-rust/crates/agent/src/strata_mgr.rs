//! Headless Strata Motor Yöneticisi (`strata_mgr.rs`):
//! Strata masaüstü arayüzünü (:47831) açmadan doğrudan `python.exe -m serve.server --engine strata`
//! (→ `strata.exe` + `strata-vision.exe`) sürecini Minus alt süreci olarak başlatır, durdurur ve
//! `%USERPROFILE%\.strata\data\native-instances\*.json` yapılandırmalarını güvenle okur/günceller.

use crate::{start_llama_server, stop_llama_server, AppState};
use minus_core::port_open;
use serde_json::{json, Value};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Mutex, OnceLock},
    time::Duration,
};
#[cfg(windows)]
use std::os::windows::process::CommandExt;

static ACTIVE_STRATA_CONFIG: OnceLock<Mutex<Option<PathBuf>>> = OnceLock::new();

fn set_active_strata_config(p: Option<PathBuf>) {
    let lock = ACTIVE_STRATA_CONFIG.get_or_init(|| Mutex::new(None));
    if let Ok(mut g) = lock.lock() {
        *g = p;
    }
    crate::invalidate_strata_api_key_cache();
}

pub fn get_active_strata_port() -> Option<u16> {
    let p = ACTIVE_STRATA_CONFIG
        .get()
        .and_then(|m| m.lock().ok())
        .and_then(|g| g.clone())?;
    let raw = fs::read_to_string(p).ok()?;
    let v: Value = serde_json::from_str(strip_utf8_bom(&raw)).ok()?;
    v.get("port")
        .and_then(|x| x.as_u64())
        .and_then(|x| u16::try_from(x).ok())
}

/// Verilen profil dosyasının şu anda Minus tarafından çalıştırılan aktif Strata profiliyle aynı olup olmadığını döner.
pub fn is_active_strata_config(config_path: &Path) -> bool {
    let Some(active_p) = ACTIVE_STRATA_CONFIG
        .get()
        .and_then(|m| m.lock().ok())
        .and_then(|g| g.clone())
    else {
        return false;
    };
    match (fs::canonicalize(&active_p), fs::canonicalize(config_path)) {
        (Ok(a), Ok(b)) => a == b,
        _ => active_p == config_path,
    }
}

/// Şu anda çalışan veya başlatılmakta olan Strata profilinin bilgilerini döner.
/// Strata ne çalışıyor ne de başlatılıyorsa `None` döner.
pub fn get_active_strata_info(state: &AppState) -> Option<Value> {
    let strata_up = port_open(state.paths.strata_port);
    let strata_starting = is_strata_managed_by_minus(state) && !strata_up;
    if !strata_up && !strata_starting {
        return None;
    }

    // 1. Minus tarafından başlatılan aktif config yolu
    if let Some(lock) = ACTIVE_STRATA_CONFIG.get()
        && let Ok(g) = lock.lock()
            && let Some(ref p) = *g
                && let Some(summary) = parse_strata_native_config_summary(p) {
                    let model_name = summary
                        .get("model_name")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    let shape_title = summary
                        .get("shape_title")
                        .and_then(|v| v.as_str())
                        .unwrap_or(&model_name)
                        .to_string();
                    return Some(json!({
                        "config_path": p.to_string_lossy(),
                        "model_id": model_name,
                        "shape_title": shape_title,
                        "running": strata_up,
                        "starting": strata_starting,
                    }));
                }

    // 2. Fallback: logs/strata-ready.json içindeki model_id
    let ready_file = state.paths.logs_dir.join("strata-ready.json");
    if let Ok(raw) = fs::read_to_string(&ready_file)
        && let Ok(v) = serde_json::from_str::<Value>(&raw)
            && let Some(model_id) = v
                .get("model_id")
                .and_then(|x| x.as_str())
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
            {
                let matched_cfg = list_strata_native_configs().into_iter().find(|c| {
                    c.get("model_name")
                        .and_then(|x| x.as_str())
                        .map(|mn| mn.eq_ignore_ascii_case(model_id))
                        .unwrap_or(false)
                });
                let cfg_path = matched_cfg
                    .as_ref()
                    .and_then(|c| c.get("config_path").and_then(|x| x.as_str()))
                    .unwrap_or("")
                    .to_string();
                let shape_title = matched_cfg
                    .as_ref()
                    .and_then(|c| c.get("shape_title").and_then(|x| x.as_str()))
                    .unwrap_or(model_id)
                    .to_string();
                return Some(json!({
                    "config_path": cfg_path,
                    "model_id": model_id,
                    "shape_title": shape_title,
                    "running": strata_up,
                    "starting": strata_starting,
                }));
            }

    None
}

fn read_api_key_from_file(path: &Path) -> Option<String> {
    let raw = fs::read_to_string(path).ok()?;
    let v: Value = serde_json::from_str(strip_utf8_bom(&raw)).ok()?;
    v.get("api_key")
        .and_then(|x| x.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// Aktif Strata (:18500) yapılandırmasının api_key değerini güvenli biçimde döner.
pub fn get_active_strata_api_key() -> Option<String> {
    if let Some(lock) = ACTIVE_STRATA_CONFIG.get()
        && let Ok(g) = lock.lock()
            && let Some(ref p) = *g
                && let Some(k) = read_api_key_from_file(p) {
                    return Some(k);
                }
    let configs = list_strata_native_configs();
    if let Some(c18500) = configs.iter().find(|c| c.get("port").and_then(|v| v.as_u64()) == Some(18500))
        && let Some(p) = c18500.get("config_path").and_then(|v| v.as_str())
            && let Some(k) = read_api_key_from_file(Path::new(p)) {
                return Some(k);
            }
    for c in configs {
        if let Some(p) = c.get("config_path").and_then(|v| v.as_str())
            && let Some(k) = read_api_key_from_file(Path::new(p)) {
                return Some(k);
            }
    }
    None
}

/// `logs/strata-server.log` son satırlarını yükleme ilerlemesi/hata takibi için okur.
pub fn read_strata_log_tail(logs_dir: &Path, max_lines: usize) -> Vec<String> {
    use std::io::{Read, Seek, SeekFrom};
    let path = logs_dir.join("strata-server.log");
    let Ok(mut file) = fs::File::open(&path) else {
        return Vec::new();
    };
    const MAX_TAIL_BYTES: u64 = 256 * 1024;
    let len = file.metadata().map(|m| m.len()).unwrap_or(0);
    if len > MAX_TAIL_BYTES {
        let _ = file.seek(SeekFrom::End(-(MAX_TAIL_BYTES as i64)));
    }
    let mut buf = Vec::with_capacity(len.min(MAX_TAIL_BYTES) as usize);
    if file.read_to_end(&mut buf).is_err() {
        return Vec::new();
    }
    let raw = String::from_utf8_lossy(&buf);
    let mut lines: Vec<String> = raw
        .lines()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty())
        .map(|l| l.to_string())
        .collect();
    if len > MAX_TAIL_BYTES && !lines.is_empty() {
        lines.remove(0);
    }
    let start = lines.len().saturating_sub(max_lines);
    lines[start..].to_vec()
}

fn local_appdata_dir() -> Option<PathBuf> {
    env::var("LOCALAPPDATA")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            env::var("USERPROFILE")
                .ok()
                .filter(|s| !s.trim().is_empty())
                .map(|p| PathBuf::from(p).join("AppData").join("Local"))
        })
}

fn user_home_dir() -> Option<PathBuf> {
    env::var("USERPROFILE")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            env::var("HOME")
                .ok()
                .filter(|s| !s.trim().is_empty())
                .map(PathBuf::from)
        })
}

/// Kurulu Strata headless çalışma zamanını (`python.exe`, `control_dir`) bulur.
pub fn find_strata_runtime() -> Option<(PathBuf, PathBuf)> {
    let local = local_appdata_dir()?;
    let primary_ctrl = local.join("Programs").join("Strata").join("control");
    let primary_py = primary_ctrl.join("python").join("python.exe");
    if primary_py.is_file() {
        return Some((primary_py, primary_ctrl));
    }
    let comp_ctrl = local.join("Strata").join("components").join("control");
    if let Ok(rd) = fs::read_dir(&comp_ctrl) {
        let mut versions: Vec<PathBuf> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir() && p.join("python").join("python.exe").is_file())
            .collect();
        versions.sort_by(|a, b| {
            let ka = parse_semver_key(a.file_name().and_then(|s| s.to_str()).unwrap_or(""));
            let kb = parse_semver_key(b.file_name().and_then(|s| s.to_str()).unwrap_or(""));
            ka.cmp(&kb).then_with(|| a.cmp(b))
        });
        if let Some(latest) = versions.pop() {
            return Some((latest.join("python").join("python.exe"), latest));
        }
    }
    None
}

fn parse_semver_key(name: &str) -> (u64, u64, u64) {
    let trimmed = name.trim().trim_start_matches(['v', 'V']);
    let mut parts = trimmed.split('.');
    let p0 = parts.next().and_then(|s| s.chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse().ok()).unwrap_or(0);
    let p1 = parts.next().and_then(|s| s.chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse().ok()).unwrap_or(0);
    let p2 = parts.next().and_then(|s| s.chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse().ok()).unwrap_or(0);
    (p0, p1, p2)
}

fn get_arg_val(args: &[Value], flag: &str) -> Option<String> {
    for i in 0..args.len().saturating_sub(1) {
        if args[i].as_str() == Some(flag)
            && let Some(v) = args[i + 1].as_str() {
                return Some(v.to_string());
            }
    }
    None
}

fn has_arg_flag(args: &[Value], flag: &str) -> bool {
    args.iter().any(|a| a.as_str() == Some(flag))
}

fn set_arg_val(args: &mut Vec<Value>, flag: &str, value: &str) {
    for i in 0..args.len().saturating_sub(1) {
        if args[i].as_str() == Some(flag) {
            args[i + 1] = json!(value);
            return;
        }
    }
    args.push(json!(flag));
    args.push(json!(value));
}

fn set_arg_bool_flag(args: &mut Vec<Value>, flag: &str, enabled: bool) {
    let present = has_arg_flag(args, flag);
    if enabled && !present {
        args.push(json!(flag));
    } else if !enabled && present {
        args.retain(|v| v.as_str() != Some(flag));
    }
}

fn remove_arg_val(args: &mut Vec<Value>, flag: &str) {
    while let Some(pos) = args.iter().position(|v| v.as_str() == Some(flag)) {
        args.remove(pos);
        if pos < args.len() && !args[pos].as_str().unwrap_or("").starts_with("--") {
            args.remove(pos);
        }
    }
}

fn sanitize_profile_path_input(val: &str) -> Result<String, String> {
    let trimmed = val.trim();
    if trimmed.chars().any(|c| c == '\0' || c == '\n' || c == '\r') {
        return Err("Dosya yolu geçersiz kontrol karakteri içeriyor.".to_string());
    }
    Ok(trimmed.to_string())
}

fn strip_utf8_bom(s: &str) -> &str {
    s.strip_prefix('\u{FEFF}').unwrap_or(s)
}

fn remove_arg_with_val(arr: &mut Vec<Value>, flag: &str) {
    remove_arg_val(arr, flag);
}

#[cfg(windows)]
fn detect_ram_gib() -> Option<(f64, f64)> {
    #[repr(C)]
    struct MemoryStatusEx {
        dw_length: u32,
        dw_memory_load: u32,
        ull_total_phys: u64,
        ull_avail_phys: u64,
        ull_total_page_file: u64,
        ull_avail_page_file: u64,
        ull_total_virtual: u64,
        ull_avail_virtual: u64,
        ull_avail_extended_virtual: u64,
    }
    unsafe extern "system" {
        fn GlobalMemoryStatusEx(lp_buffer: *mut MemoryStatusEx) -> i32;
    }
    let mut st = MemoryStatusEx {
        dw_length: std::mem::size_of::<MemoryStatusEx>() as u32,
        dw_memory_load: 0,
        ull_total_phys: 0,
        ull_avail_phys: 0,
        ull_total_page_file: 0,
        ull_avail_page_file: 0,
        ull_total_virtual: 0,
        ull_avail_virtual: 0,
        ull_avail_extended_virtual: 0,
    };
    let ok = unsafe { GlobalMemoryStatusEx(&mut st as *mut MemoryStatusEx) };
    if ok != 0 && st.ull_total_phys > 0 {
        const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
        Some((st.ull_total_phys as f64 / GIB, st.ull_avail_phys as f64 / GIB))
    } else {
        None
    }
}

#[cfg(not(windows))]
fn detect_ram_gib() -> Option<(f64, f64)> {
    None
}

/// 24 GiB ve altı sistemlerde `STRATA_RAM_KEEP_GIB` tek başına 15+ GB uzman arenasında
/// RAM'i kısıtlamadığı için gerçek `--resident-budget-gib` tavanını hesaplar.
fn compute_resident_budget_gib(total_ram_gib: f64, ram_keep_gib: u64) -> Option<u64> {
    if ram_keep_gib == 0 || total_ram_gib <= 0.0 || total_ram_gib > 24.5 {
        return None;
    }
    // Windows + Minus + WebView2 taban tüketimi (~6 GiB) + kullanıcının istediği boş RAM payı
    let budget = (total_ram_gib - (ram_keep_gib as f64) - 6.0).floor();
    Some((budget as i64).clamp(2, 12) as u64)
}

/// Anlık boş RAM (`avail_ram_gib`) verisi mevcutsa `--resident-budget-gib` değerini
/// boş RAM'i taşırıp swap'a düşürmeyecek şekilde (`avail - 1 GiB`) sınırlar.
fn compute_resident_budget_gib_with_avail(
    total_ram_gib: f64,
    avail_ram_gib: Option<f64>,
    ram_keep_gib: u64,
) -> Option<u64> {
    let total_cap = compute_resident_budget_gib(total_ram_gib, ram_keep_gib)?;
    if let Some(avail) = avail_ram_gib.filter(|a| a.is_finite() && *a > 0.0) {
        let avail_cap = ((avail - 1.0).floor() as i64).clamp(2, 12) as u64;
        Some(total_cap.min(avail_cap))
    } else {
        Some(total_cap)
    }
}

/// Bir `native-instances/*.json` dosyasından UI'a güvenli (api_key hariç!) yapılandırma özetini çıkarır.
pub fn parse_strata_native_config_summary(path: &Path) -> Option<Value> {
    let raw = fs::read_to_string(path).ok()?;
    let v: Value = serde_json::from_str(strip_utf8_bom(&raw)).ok()?;
    let args = v
        .get("args")
        .and_then(|x| x.as_array())
        .cloned()
        .unwrap_or_default();
    let model_name = v
        .get("model_name")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    let shape_title = v
        .get("shape_title")
        .and_then(|x| x.as_str())
        .unwrap_or(&model_name)
        .to_string();
    let port = v.get("port").and_then(|x| x.as_u64()).unwrap_or(18500);
    let max_context = get_arg_val(&args, "--max-context")
        .or_else(|| get_arg_val(&args, "--ctx"))
        .unwrap_or_else(|| "262144".to_string());
    let kv = get_arg_val(&args, "--kv").unwrap_or_else(|| "int8".to_string());
    let expert_cache = get_arg_val(&args, "--expert-cache").unwrap_or_else(|| "auto".to_string());
    let vram_reserve_mib =
        get_arg_val(&args, "--vram-reserve-mib").unwrap_or_else(|| "512".to_string());
    let prefill = get_arg_val(&args, "--prefill").unwrap_or_else(|| "4096".to_string());
    let spec = v
        .get("qwen4_mtp_spec")
        .and_then(|x| x.as_u64())
        .map(|n| n.to_string())
        .or_else(|| get_arg_val(&args, "--spec"))
        .unwrap_or_else(|| "3".to_string());
    let vision = v
        .get("ui_vision_enabled")
        .and_then(|x| x.as_bool())
        .unwrap_or_else(|| has_arg_flag(&args, "--vision") || get_arg_val(&args, "--mmproj").is_some());
    let thinking = v
        .get("thinking")
        .and_then(|x| x.as_str())
        .unwrap_or("on")
        .to_string();
    let effort = if thinking.eq_ignore_ascii_case("off") {
        "off".to_string()
    } else {
        v.get("effort")
            .or_else(|| v.get("reasoning_effort"))
            .and_then(|x| x.as_str())
            .unwrap_or("high")
            .to_string()
    };
    let ram_keep_gib = v
        .get("env")
        .and_then(|e| e.get("STRATA_RAM_KEEP_GIB"))
        .and_then(|x| x.as_str().map(|s| s.to_string()).or_else(|| x.as_u64().map(|n| n.to_string())))
        .unwrap_or_else(|| "5".to_string());
    let pack_path = get_arg_val(&args, "--pack").unwrap_or_default();
    let native_path = get_arg_val(&args, "--native")
        .or_else(|| get_arg_val(&args, "--model"))
        .unwrap_or_default();
    let ple_path = get_arg_val(&args, "--ple-gguf").unwrap_or_default();
    let expert_profile_path = get_arg_val(&args, "--expert-profile").unwrap_or_default();
    let mmproj_path = v
        .pointer("/vision/mmproj")
        .and_then(|x| x.as_str())
        .map(|s| s.to_string())
        .or_else(|| v.get("glimmer_mmproj").and_then(|x| x.as_str()).map(|s| s.to_string()))
        .or_else(|| get_arg_val(&args, "--mmproj"))
        .unwrap_or_default();
    let mtp_path = v
        .get("qwen4_mtp")
        .and_then(|x| x.as_str())
        .map(|s| s.to_string())
        .unwrap_or_default();
    let loop_path = v
        .get("qwen4_loop")
        .and_then(|x| x.as_str())
        .map(|s| s.to_string())
        .or_else(|| get_arg_val(&args, "--loop"))
        .unwrap_or_default();
    let arch = v.get("arch").and_then(|x| x.as_str()).unwrap_or("strata").to_string();
    let resource_profile = match v
        .get("ui_resource_profile")
        .and_then(|x| x.as_str())
        .unwrap_or("work")
        .to_ascii_lowercase()
        .as_str()
    {
        "performance" => "performance".to_string(),
        _ => "work".to_string(),
    };
    let spec_min_p = get_arg_val(&args, "--spec-min-p").unwrap_or_else(|| "0.5".to_string());
    let kv_grow = has_arg_flag(&args, "--kv-grow");
    let kv_resident = get_arg_val(&args, "--kv-resident").unwrap_or_else(|| "0".to_string());
    let prompt_cache_spread = v
        .get("prompt_cache_spread")
        .and_then(|x| x.as_bool())
        .unwrap_or_else(|| has_arg_flag(&args, "--prompt-cache-spread"));
    let vram_elastic = v
        .get("vram_elastic")
        .and_then(|x| x.as_bool())
        .unwrap_or_else(|| has_arg_flag(&args, "--vram-elastic"));
    let mtp_mode = if v.get("mtp").and_then(|x| x.as_bool()) == Some(false) {
        "off".to_string()
    } else if v.get("mtp").and_then(|x| x.as_bool()) == Some(true)
        || v.get("qwen4_mtp_mode").and_then(|x| x.as_str()) == Some("on")
    {
        "on".to_string()
    } else {
        "auto".to_string()
    };
    let drafting = v
        .get("drafting")
        .and_then(|x| x.as_str())
        .unwrap_or("auto")
        .to_string();
    let batch_mtp = v
        .get("batchMtp")
        .and_then(|x| x.as_bool())
        .unwrap_or_else(|| has_arg_flag(&args, "--batch-mtp"));
    let q4_loop = v
        .get("qwen4_loop")
        .and_then(|x| x.as_str())
        .map(|s| !s.is_empty())
        .unwrap_or_else(|| has_arg_flag(&args, "--loop-passes") || has_arg_flag(&args, "--loop"));
    let parallel = v
        .get("parallel")
        .and_then(|x| x.as_u64())
        .map(|n| n.to_string())
        .or_else(|| get_arg_val(&args, "--parallel"))
        .unwrap_or_else(|| "1".to_string());
    let reasoning_budget_tokens = v
        .get("reasoning_budget_tokens")
        .and_then(|x| x.as_u64())
        .map(|n| n.to_string())
        .unwrap_or_else(|| "0".to_string());
    let fit_max_tokens = v
        .get("fit_max_tokens")
        .and_then(|x| x.as_bool())
        .unwrap_or(true);
    let effort_position = v
        .get("effort_position")
        .and_then(|x| x.as_str())
        .unwrap_or("start")
        .to_string();
    let anthropic_thinking = v
        .get("anthropic_thinking")
        .and_then(|x| x.as_str())
        .unwrap_or("model")
        .to_string();
    let idle_unload_s = v
        .get("idle_unload_s")
        .and_then(|x| {
            x.as_u64().or_else(|| {
                x.as_f64()
                    .filter(|f| f.is_finite() && *f >= 0.0)
                    .map(|f| f as u64)
            })
        })
        .map(|n| n.to_string())
        .unwrap_or_else(|| "0".to_string());
    let lazy_load = v.get("lazy_load").and_then(|x| x.as_bool()).unwrap_or(false);
    let engine_silence_s = v
        .get("engine_silence_s")
        .and_then(|x| {
            x.as_u64().or_else(|| {
                x.as_f64()
                    .filter(|f| f.is_finite() && *f >= 0.0)
                    .map(|f| f as u64)
            })
        })
        .map(|n| n.to_string())
        .unwrap_or_else(|| "300".to_string());
    let api_monitor = v.get("api_monitor").and_then(|x| x.as_bool()).unwrap_or(false);
    let aliases = v
        .get("aliases")
        .and_then(|x| x.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|i| i.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        })
        .unwrap_or_default();
    let vision_tokens = v
        .get("vision_tokens")
        .and_then(|x| x.as_u64())
        .map(|n| n.to_string())
        .unwrap_or_else(|| "1024".to_string());
    let vision_min_tokens = v
        .get("vision_min_tokens")
        .and_then(|x| x.as_u64())
        .map(|n| n.to_string())
        .unwrap_or_else(|| "0".to_string());
    let sampling = v.get("sampling").cloned().unwrap_or_else(|| json!({}));
    let has_vision_mmproj = !mmproj_path.is_empty();
    let has_mtp = !mtp_path.is_empty() || v.get("mtp").and_then(|x| x.as_bool()) == Some(true);
    let config_id = path.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_string();
    let config_source = if path.to_string_lossy().to_ascii_lowercase().contains("native-instances") {
        "native-instance"
    } else {
        "install"
    };

    let mut files_map = serde_json::Map::new();
    if !native_path.is_empty() { files_map.insert("model".into(), json!(native_path)); }
    if !ple_path.is_empty() { files_map.insert("ple".into(), json!(ple_path)); }
    if !pack_path.is_empty() { files_map.insert("pack".into(), json!(pack_path)); }
    if !mmproj_path.is_empty() { files_map.insert("mmproj".into(), json!(mmproj_path)); }
    if !mtp_path.is_empty() { files_map.insert("mtp".into(), json!(mtp_path)); }
    if !expert_profile_path.is_empty() { files_map.insert("expert_profile".into(), json!(expert_profile_path)); }
    if !loop_path.is_empty() { files_map.insert("loop".into(), json!(loop_path)); }

    let mut out = serde_json::Map::new();
    out.insert("config_id".into(), json!(config_id));
    out.insert("config_path".into(), json!(path.to_string_lossy()));
    out.insert("config_source".into(), json!(config_source));
    out.insert("model_name".into(), json!(model_name));
    out.insert("shape_title".into(), json!(shape_title));
    out.insert("arch".into(), json!(arch));
    out.insert("port".into(), json!(port));
    out.insert("max_context".into(), json!(max_context));
    out.insert("kv".into(), json!(kv));
    out.insert("kv_grow".into(), json!(kv_grow));
    out.insert("kv_resident".into(), json!(kv_resident));
    out.insert("prompt_cache_spread".into(), json!(prompt_cache_spread));
    out.insert("vram_elastic".into(), json!(vram_elastic));
    out.insert("mtp_mode".into(), json!(mtp_mode));
    out.insert("drafting".into(), json!(drafting));
    out.insert("batch_mtp".into(), json!(batch_mtp));
    out.insert("q4_loop".into(), json!(q4_loop));
    out.insert("parallel".into(), json!(parallel));
    out.insert("reasoning_budget_tokens".into(), json!(reasoning_budget_tokens));
    out.insert("fit_max_tokens".into(), json!(fit_max_tokens));
    out.insert("effort_position".into(), json!(effort_position));
    out.insert("anthropic_thinking".into(), json!(anthropic_thinking));
    out.insert("idle_unload_s".into(), json!(idle_unload_s));
    out.insert("lazy_load".into(), json!(lazy_load));
    out.insert("engine_silence_s".into(), json!(engine_silence_s));
    out.insert("api_monitor".into(), json!(api_monitor));
    out.insert("aliases".into(), json!(aliases));
    out.insert("vision_tokens".into(), json!(vision_tokens));
    out.insert("vision_min_tokens".into(), json!(vision_min_tokens));
    out.insert("sampling".into(), sampling);
    out.insert("expert_cache".into(), json!(expert_cache));
    out.insert("vram_reserve_mib".into(), json!(vram_reserve_mib));
    out.insert("prefill".into(), json!(prefill));
    out.insert("spec".into(), json!(spec));
    out.insert("spec_min_p".into(), json!(spec_min_p));
    out.insert("vision".into(), json!(vision));
    out.insert("has_vision_mmproj".into(), json!(has_vision_mmproj));
    out.insert("has_mtp".into(), json!(has_mtp));
    out.insert("resource_profile".into(), json!(resource_profile));
    out.insert("thinking".into(), json!(thinking));
    out.insert("effort".into(), json!(effort));
    out.insert("ram_keep_gib".into(), json!(ram_keep_gib));
    out.insert("pack_path".into(), json!(pack_path));
    out.insert("native_path".into(), json!(native_path));
    let user_args: Vec<String> = v
        .get("user_args")
        .and_then(|x| x.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|i| i.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();
    out.insert("user_args".into(), json!(user_args));
    out.insert("files".into(), Value::Object(files_map));
    Some(Value::Object(out))
}

/// `%USERPROFILE%\.strata\data\native-instances\*.json` ve `%LOCALAPPDATA%\Strata\install\strata-*.json`
/// profillerini listeler (`native-instances` öncelikli, her grupta en yeniden en eskiye).
pub fn list_strata_native_configs() -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    let collect_dir = |dir: &Path, prefix_filter: Option<&str>| -> Vec<Value> {
        let Ok(rd) = fs::read_dir(dir) else {
            return Vec::new();
        };
        let mut files: Vec<(std::time::SystemTime, PathBuf)> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.extension().and_then(|e| e.to_str()) == Some("json")
                    && prefix_filter
                        .map(|pref| {
                            p.file_name()
                                .and_then(|n| n.to_str())
                                .map(|s| s.starts_with(pref))
                                .unwrap_or(false)
                        })
                        .unwrap_or(true)
            })
            .map(|p| {
                let mtime = fs::metadata(&p)
                    .and_then(|m| m.modified())
                    .unwrap_or(std::time::UNIX_EPOCH);
                (mtime, p)
            })
            .collect();
        files.sort_by_key(|a| std::cmp::Reverse(a.0));
        files
            .into_iter()
            .filter_map(|(_, p)| parse_strata_native_config_summary(&p))
            .collect()
    };
    if let Some(home) = user_home_dir() {
        let ni_dir = home.join(".strata").join("data").join("native-instances");
        out.extend(collect_dir(&ni_dir, None));
    }
    if let Some(local) = local_appdata_dir() {
        let inst_dir = local.join("Strata").join("install");
        out.extend(collect_dir(&inst_dir, Some("strata-")));
    }
    out
}

/// Verilen model adına (ör. `strata-qwen4-35b-a3b` veya `qwen4-35b-a3b`) en uygun Strata config dosyasını bulur.
/// Belirli bir model adı verildiyse yalnızca o modele ait profili döner (başka modelin profiline düşmez) ve `:18500` portlu profili önceliklendirir.
pub fn find_strata_config_for_model(model_hint: &str) -> Option<Value> {
    let configs = list_strata_native_configs();
    if configs.is_empty() {
        return None;
    }
    let hint = model_hint
        .trim()
        .strip_prefix("strata-")
        .unwrap_or(model_hint.trim())
        .to_ascii_lowercase();
    if !hint.is_empty() && hint != "strata" {
        let matches: Vec<&Value> = configs
            .iter()
            .filter(|c| {
                let mn = c.get("model_name").and_then(|v| v.as_str()).unwrap_or("").to_ascii_lowercase();
                let np = c.get("native_path").and_then(|v| v.as_str()).unwrap_or("").to_ascii_lowercase();
                let pp = c.get("pack_path").and_then(|v| v.as_str()).unwrap_or("").to_ascii_lowercase();
                mn.contains(&hint) || np.contains(&hint) || pp.contains(&hint)
            })
            .collect();
        if let Some(m18500) = matches.iter().find(|c| c.get("port").and_then(|v| v.as_u64()) == Some(18500)) {
            return Some((*m18500).clone());
        }
        return matches.first().map(|c| (*c).clone());
    }
    configs
        .iter()
        .find(|c| c.get("port").and_then(|v| v.as_u64()) == Some(18500))
        .cloned()
        .or_else(|| configs.into_iter().next())
}

/// Belirli bir yerel model klasörü için yalnızca o klasördeki dosya yolunu kullanan
/// (veya klasör adıyla birebir eşleşen) Strata profilini bulur.
/// Farklı klasördeki benzer isimli varyantların bu klasöre yanlış bağlanmasını engeller.
pub fn find_strata_config_for_folder(folder_dir: &Path, folder_name: &str) -> Option<Value> {
    let configs = list_strata_native_configs();
    if configs.is_empty() {
        return None;
    }
    let norm = |s: &str| -> String {
        s.trim()
            .replace('/', "\\")
            .trim_end_matches('\\')
            .to_ascii_lowercase()
    };
    let dir_norm = norm(&folder_dir.to_string_lossy());
    let dir_prefix = format!("{dir_norm}\\");

    // 1. Öncelik: native_path veya files.model bu klasörün içinde olan profiller
    let path_matches: Vec<&Value> = configs
        .iter()
        .filter(|c| {
            let np = norm(c.get("native_path").and_then(|v| v.as_str()).unwrap_or(""));
            let fm = norm(
                c.pointer("/files/model")
                    .and_then(|v| v.as_str())
                    .unwrap_or(""),
            );
            (!np.is_empty() && (np == dir_norm || np.starts_with(&dir_prefix)))
                || (!fm.is_empty() && (fm == dir_norm || fm.starts_with(&dir_prefix)))
        })
        .collect();
    if !path_matches.is_empty() {
        if let Some(m18500) = path_matches
            .iter()
            .find(|c| c.get("port").and_then(|v| v.as_u64()) == Some(18500))
        {
            return Some((*m18500).clone());
        }
        return path_matches.first().map(|c| (*c).clone());
    }

    // 2. Öncelik: model_name klasör adıyla birebir eşleşen profiller
    let folder_low = folder_name.trim().to_ascii_lowercase();
    let exact_matches: Vec<&Value> = configs
        .iter()
        .filter(|c| {
            let mn = c
                .get("model_name")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            mn == folder_low || mn == format!("strata-{folder_low}")
        })
        .collect();
    if let Some(m18500) = exact_matches
        .iter()
        .find(|c| c.get("port").and_then(|v| v.as_u64()) == Some(18500))
    {
        return Some((*m18500).clone());
    }
    exact_matches.first().map(|c| (*c).clone())
}

/// Strata `native-instances/*.json` içindeki motor ayarlarını `api_key` ve dosya yollarına dokunmadan günceller.
pub fn update_strata_native_config(config_path: &Path, patch: &Value) -> Result<Value, String> {
    let raw = fs::read_to_string(config_path)
        .map_err(|e| format!("Strata yapılandırması okunamadı ({}): {e}", config_path.display()))?;
    let mut cfg: Value = serde_json::from_str(strip_utf8_bom(&raw))
        .map_err(|e| format!("Strata yapılandırması JSON hatası: {e}"))?;
    let Some(obj) = cfg.as_object_mut() else {
        return Err("Geçersiz Strata yapılandırma nesnesi".to_string());
    };

    let get_str = |k: &str| -> Option<String> {
        patch.get(k).and_then(|v| {
            let s = v
                .as_str()
                .map(|x| x.trim().to_string())
                .unwrap_or_else(|| v.to_string());
            if s.is_empty() || s == "null" {
                None
            } else {
                Some(s)
            }
        })
    };

    let ctx_size = get_str("ctx-size").or_else(|| get_str("max_context"));
    let kv = get_str("strata_kv").or_else(|| get_str("kv"));
    let expert_cache = get_str("strata_expert_cache").or_else(|| get_str("expert_cache"));
    let vram_reserve = get_str("strata_vram_reserve").or_else(|| get_str("vram_reserve_mib"));
    let prefill = get_str("strata_prefill").or_else(|| get_str("prefill"));
    let spec = get_str("strata_spec").or_else(|| get_str("spec"));
    let spec_min_p = get_str("strata_spec_min_p").or_else(|| get_str("spec_min_p"));
    let kv_resident = get_str("strata_kv_resident").or_else(|| get_str("kv_resident"));
    let mtp_mode = get_str("strata_mtp_mode").or_else(|| get_str("mtp_mode"));
    let resource_profile = get_str("strata_resource_profile").or_else(|| get_str("resource_profile"));
    let effort = get_str("reasoning-effort").or_else(|| get_str("effort"));
    let ram_keep = get_str("strata_ram_keep_gib").or_else(|| get_str("ram_keep_gib"));
    let vision = patch
        .get("strata_vision")
        .or_else(|| patch.get("vision"))
        .and_then(|v| v.as_bool());
    let kv_grow = patch
        .get("strata_kv_grow")
        .or_else(|| patch.get("kv_grow"))
        .and_then(|v| v.as_bool());
    let prompt_cache_spread = patch
        .get("strata_prompt_cache_spread")
        .or_else(|| patch.get("prompt_cache_spread"))
        .and_then(|v| v.as_bool());
    let vram_elastic = patch
        .get("strata_vram_elastic")
        .or_else(|| patch.get("vram_elastic"))
        .and_then(|v| v.as_bool());
    let batch_mtp = patch
        .get("strata_batch_mtp")
        .or_else(|| patch.get("batchMtp"))
        .and_then(|v| v.as_bool());
    let fit_max_tokens = patch
        .get("strata_fit_max_tokens")
        .or_else(|| patch.get("fit_max_tokens"))
        .and_then(|v| v.as_bool());
    let lazy_load = patch
        .get("strata_lazy_load")
        .or_else(|| patch.get("lazy_load"))
        .and_then(|v| v.as_bool());
    let api_monitor = patch
        .get("strata_api_monitor")
        .or_else(|| patch.get("api_monitor"))
        .and_then(|v| v.as_bool());
    let drafting = get_str("strata_drafting").or_else(|| get_str("drafting"));
    let parallel = get_str("strata_parallel").or_else(|| get_str("parallel"));
    let reasoning_budget = get_str("strata_reasoning_budget_tokens").or_else(|| get_str("reasoning_budget_tokens"));
    let effort_position = get_str("strata_effort_position").or_else(|| get_str("effort_position"));
    let anthropic_thinking = get_str("strata_anthropic_thinking").or_else(|| get_str("anthropic_thinking"));
    let idle_unload_s = get_str("strata_idle_unload_s").or_else(|| get_str("idle_unload_s"));
    let engine_silence_s = get_str("strata_engine_silence_s").or_else(|| get_str("engine_silence_s"));
    let vision_tokens = get_str("strata_vision_tokens").or_else(|| get_str("vision_tokens"));
    let vision_min_tokens = get_str("strata_vision_min_tokens").or_else(|| get_str("vision_min_tokens"));
    let aliases_raw = patch.get("strata_aliases").or_else(|| patch.get("aliases")).and_then(|v| v.as_str()).map(|s| s.to_string());

    if let Some(p) = patch
        .get("port")
        .or_else(|| patch.get("strata_port"))
        .and_then(|v| v.as_u64())
        .filter(|&p| (1024..=65535).contains(&p))
    {
        obj.insert("port".to_string(), json!(p));
    } else if obj.get("port").and_then(|v| v.as_u64()).is_none() {
        obj.insert("port".to_string(), json!(18500));
    }
    if let Some(ref rp) = resource_profile {
        let norm_rp = if rp.eq_ignore_ascii_case("performance") {
            "performance"
        } else {
            "work"
        };
        obj.insert("ui_resource_profile".to_string(), json!(norm_rp));
    }

    let is_glimmer_cfg = obj
        .get("arch")
        .and_then(|v| v.as_str())
        .map(|s| s.to_ascii_lowercase().contains("glimmer"))
        .unwrap_or(false)
        || obj
            .get("family")
            .and_then(|v| v.as_str())
            .map(|s| s.eq_ignore_ascii_case("glimmer"))
            .unwrap_or(false);

    for arr_key in ["args", "args_written"] {
        if let Some(arr) = obj.get_mut(arr_key).and_then(|v| v.as_array_mut()) {
            if let Some(ref c) = ctx_size
                && c.parse::<u64>().is_ok() {
                    if is_glimmer_cfg || get_arg_val(arr, "--ctx").is_some() {
                        set_arg_val(arr, "--ctx", c);
                    } else {
                        set_arg_val(arr, "--max-context", c);
                    }
                }
            if let Some(ref k) = kv {
                set_arg_val(arr, "--kv", k);
            }
            let kr_positive: Option<u64> = kv_resident.as_ref().and_then(|kr| {
                let low = kr.to_ascii_lowercase();
                if low == "0" || low == "off" || low == "none" {
                    None
                } else {
                    kr.parse::<u64>().ok().filter(|&n| n > 0).map(|n| n.max(20480))
                }
            });
            if let Some(kg) = kv_grow {
                if kr_positive.is_some() {
                    // Strata motoru --kv-resident aktifken --kv-grow'u kapatır; çakışan bayrak bırakma
                    set_arg_bool_flag(arr, "--kv-grow", false);
                } else {
                    set_arg_bool_flag(arr, "--kv-grow", kg);
                    if kg {
                        remove_arg_with_val(arr, "--kv-resident");
                    }
                }
            }
            if let Some(pcs) = prompt_cache_spread {
                set_arg_bool_flag(arr, "--prompt-cache-spread", pcs);
            }
            if let Some(ve) = vram_elastic {
                set_arg_bool_flag(arr, "--vram-elastic", ve);
            }
            if let Some(bm) = batch_mtp {
                set_arg_bool_flag(arr, "--batch-mtp", bm);
            }
            if let Some(ref kr) = kv_resident {
                let kr_low = kr.to_ascii_lowercase();
                if kr_low == "0" || kr_low == "off" || kr_low == "none" {
                    remove_arg_with_val(arr, "--kv-resident");
                } else if let Some(clamped_kr) = kr_positive {
                    set_arg_val(arr, "--kv-resident", &clamped_kr.to_string());
                    set_arg_bool_flag(arr, "--kv-grow", false);
                }
            }
            if let Some(ref ec) = expert_cache {
                set_arg_val(arr, "--expert-cache", ec);
            }
            if let Some(ref vr) = vram_reserve
                && vr.parse::<u64>().is_ok() {
                    set_arg_val(arr, "--vram-reserve-mib", vr);
                }
            if let Some(ref pf) = prefill {
                let pf_low = pf.to_ascii_lowercase();
                if pf_low == "auto" || pf_low.starts_with("auto:") || pf.parse::<u64>().is_ok() {
                    set_arg_val(arr, "--prefill", pf);
                }
            }
            if let Some(ref sp) = spec
                && sp.parse::<u64>().is_ok() {
                    set_arg_val(arr, "--spec", sp);
                }
            if let Some(ref smp) = spec_min_p
                && smp.parse::<f64>().is_ok() {
                    set_arg_val(arr, "--spec-min-p", smp);
                }
            if let Some(vis) = vision {
                set_arg_bool_flag(arr, "--vision", vis);
            }
        }
    }

    if let Some(ref vr) = vram_reserve
        && vr.parse::<u64>().is_ok() {
            let ua = obj
                .entry("user_args")
                .or_insert_with(|| json!([]))
                .as_array_mut();
            if let Some(arr) = ua {
                set_arg_val(arr, "--vram-reserve-mib", vr);
            }
        }
    if let Some(ref sp) = spec
        && sp.parse::<u64>().is_ok() {
            let ua = obj
                .entry("user_args")
                .or_insert_with(|| json!([]))
                .as_array_mut();
            if let Some(arr) = ua {
                set_arg_val(arr, "--spec", sp);
            }
        }
    if let Some(pcs) = prompt_cache_spread {
        obj.insert("prompt_cache_spread".to_string(), json!(pcs));
    }
    if let Some(ve) = vram_elastic {
        obj.insert("vram_elastic".to_string(), json!(ve));
    }
    if let Some(bm) = batch_mtp {
        obj.insert("batchMtp".to_string(), json!(bm));
    }
    if let Some(ref dr) = drafting {
        let d = dr.to_ascii_lowercase();
        if d == "auto" {
            obj.remove("drafting");
        } else if matches!(d.as_str(), "mtp" | "dflash2" | "off") {
            obj.insert("drafting".to_string(), json!(d));
        }
    }
    if let Some(ref par) = parallel
        && let Ok(n) = par.parse::<u64>() {
            let clamped = n.clamp(1, 8);
            if clamped == 1 {
                obj.remove("parallel");
            } else {
                obj.insert("parallel".to_string(), json!(clamped));
            }
        }
    if let Some(ref rb) = reasoning_budget
        && let Ok(n) = rb.parse::<u64>() {
            if n == 0 {
                obj.remove("reasoning_budget_tokens");
            } else {
                obj.insert("reasoning_budget_tokens".to_string(), json!(n));
            }
        }
    if let Some(fmt) = fit_max_tokens {
        obj.insert("fit_max_tokens".to_string(), json!(fmt));
    }
    if let Some(ref ep) = effort_position {
        let e = ep.to_ascii_lowercase();
        if e == "start" || e == "end" {
            obj.insert("effort_position".to_string(), json!(e));
        }
    }
    if let Some(ref at) = anthropic_thinking {
        let a = at.to_ascii_lowercase();
        if a == "model" || a == "on_request" {
            obj.insert("anthropic_thinking".to_string(), json!(a));
        }
    }
    if let Some(ref iu) = idle_unload_s
        && let Ok(n) = iu.parse::<u64>() {
            if n == 0 {
                obj.remove("idle_unload_s");
            } else {
                obj.insert("idle_unload_s".to_string(), json!(n));
            }
        }
    if let Some(ll) = lazy_load {
        obj.insert("lazy_load".to_string(), json!(ll));
    }
    if let Some(ref es) = engine_silence_s
        && let Ok(n) = es.parse::<u64>() {
            obj.insert("engine_silence_s".to_string(), json!(n));
        }
    if let Some(am) = api_monitor {
        obj.insert("api_monitor".to_string(), json!(am));
    }
    if let Some(ref vt) = vision_tokens
        && let Ok(n) = vt.parse::<u64>()
            && (1..=16384).contains(&n) {
                obj.insert("vision_tokens".to_string(), json!(n));
            }
    if let Some(ref vmt) = vision_min_tokens
        && let Ok(n) = vmt.parse::<u64>() {
            if n == 0 {
                obj.remove("vision_min_tokens");
            } else if n <= 16384 {
                obj.insert("vision_min_tokens".to_string(), json!(n));
            }
        }
    if let Some(al) = aliases_raw {
        let list: Vec<String> = al
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        if list.is_empty() {
            obj.remove("aliases");
        } else {
            obj.insert("aliases".to_string(), json!(list));
        }
    }
    // Sampling block (native-settings.mjs: temperature, top_p, top_k 1..64, min_p, repetition_penalty, presence_penalty, frequency_penalty, penalty_last_n, seed)
    {
        let mut samp = obj
            .get("sampling")
            .and_then(|v| v.as_object())
            .cloned()
            .unwrap_or_default();
        let mut samp_touched = false;
        if let Some(t) = get_str("temp").and_then(|s| s.parse::<f64>().ok()) {
            samp.insert("temperature".to_string(), json!(t.clamp(0.0, 10.0)));
            samp_touched = true;
        }
        if let Some(p) = get_str("top-p").and_then(|s| s.parse::<f64>().ok()) {
            samp.insert("top_p".to_string(), json!(p.clamp(0.01, 1.0)));
            samp_touched = true;
        }
        if let Some(k) = get_str("top-k").and_then(|s| s.parse::<u64>().ok()) {
            samp.insert("top_k".to_string(), json!(k.clamp(1, 64)));
            samp_touched = true;
        }
        if let Some(mp) = get_str("strata_min_p").and_then(|s| s.parse::<f64>().ok()) {
            samp.insert("min_p".to_string(), json!(mp.clamp(0.0, 1.0)));
            samp_touched = true;
        }
        if let Some(rp) = get_str("strata_repetition_penalty").and_then(|s| s.parse::<f64>().ok()) {
            samp.insert("repetition_penalty".to_string(), json!(rp.clamp(0.1, 10.0)));
            samp_touched = true;
        }
        if let Some(pp) = get_str("strata_presence_penalty").and_then(|s| s.parse::<f64>().ok()) {
            samp.insert("presence_penalty".to_string(), json!(pp.clamp(0.0, 10.0)));
            samp_touched = true;
        }
        if let Some(fp) = get_str("strata_frequency_penalty").and_then(|s| s.parse::<f64>().ok()) {
            samp.insert("frequency_penalty".to_string(), json!(fp.clamp(0.0, 10.0)));
            samp_touched = true;
        }
        if let Some(pln) = get_str("strata_penalty_last_n").and_then(|s| s.parse::<u64>().ok()) {
            samp.insert("penalty_last_n".to_string(), json!(pln.min(1048576)));
            samp_touched = true;
        }
        if patch.get("strata_seed").is_some() {
            if let Some(sd) = get_str("strata_seed").and_then(|s| s.parse::<u64>().ok()).filter(|&n| n >= 1) {
                samp.insert("seed".to_string(), json!(sd.min(2147483647)));
            } else {
                samp.remove("seed");
            }
            samp_touched = true;
        }
        if samp_touched {
            obj.insert("sampling".to_string(), Value::Object(samp));
        }
    }
    if let Some(ref sp) = spec
        && let Ok(n) = sp.parse::<u64>() {
            obj.insert("qwen4_mtp_spec".to_string(), json!(n));
        }
    if let Some(ref mm) = mtp_mode {
        match mm.to_ascii_lowercase().as_str() {
            "off" => {
                obj.insert("mtp".to_string(), json!(false));
                obj.remove("qwen4_mtp_mode");
            }
            "on" => {
                obj.insert("mtp".to_string(), json!(true));
                obj.insert("qwen4_mtp_mode".to_string(), json!("on"));
            }
            _ => {
                obj.remove("mtp");
                obj.remove("qwen4_mtp_mode");
            }
        }
    }
    if let Some(vis) = vision {
        obj.insert("ui_vision_enabled".to_string(), json!(vis));
    }
    if let Some(ref ef) = effort {
        let low = ef.to_ascii_lowercase();
        if low == "off" || low == "none" {
            obj.insert("thinking".to_string(), json!("off"));
            obj.insert("ui_thinking_written".to_string(), json!("off"));
            obj.insert("effort".to_string(), json!("off"));
            if is_glimmer_cfg || obj.contains_key("reasoning_effort") {
                obj.insert("reasoning_effort".to_string(), json!("off"));
            }
        } else {
            obj.insert("thinking".to_string(), json!("on"));
            obj.insert("ui_thinking_written".to_string(), json!("on"));
            obj.insert("effort".to_string(), json!(low));
            if is_glimmer_cfg || obj.contains_key("reasoning_effort") {
                obj.insert("reasoning_effort".to_string(), json!(low));
            }
        }
    }
    if let Some(ref rk) = ram_keep
        && let Ok(rk_val) = rk.parse::<u64>() {
            let env_obj = obj
                .entry("env")
                .or_insert_with(|| json!({}))
                .as_object_mut();
            if let Some(eo) = env_obj {
                eo.insert("STRATA_RAM_KEEP_GIB".to_string(), json!(rk));
            }
            #[cfg(test)]
            let test_total_ram = patch
                .get("_test_total_ram_gib")
                .and_then(|v| v.as_f64())
                .filter(|f| f.is_finite() && *f > 0.0);
            #[cfg(test)]
            let test_avail_ram = patch
                .get("_test_avail_ram_gib")
                .and_then(|v| v.as_f64())
                .filter(|f| f.is_finite() && *f > 0.0);
            #[cfg(not(test))]
            let (test_total_ram, test_avail_ram): (Option<f64>, Option<f64>) = (None, None);
            let live_ram = if test_total_ram.is_some() {
                None
            } else {
                detect_ram_gib()
            };
            let total_ram = test_total_ram.or_else(|| live_ram.map(|(t, _)| t)).unwrap_or(0.0);
            let avail_ram = test_avail_ram.or_else(|| live_ram.map(|(_, a)| a));
            let budget = compute_resident_budget_gib_with_avail(total_ram, avail_ram, rk_val);
            let min_free_mib = rk_val.saturating_mul(1024);
            for arr_key in ["args", "args_written", "user_args"] {
                if let Some(arr) = obj.get_mut(arr_key).and_then(|v| v.as_array_mut()) {
                    if let Some(b) = budget {
                        set_arg_val(arr, "--resident-budget-gib", &b.to_string());
                        set_arg_val(arr, "--ple-io", "direct");
                    } else if rk_val == 0 {
                        remove_arg_with_val(arr, "--resident-budget-gib");
                    }
                    // --resident-budget-gib Strata'nın RAM_OWN_FLAGS listesinde olduğu için
                    // ram_floor_args() otomatik --conversation-cache-min-free-mib eklemez;
                    // park edilmiş sohbet önbelleği için aynı RAM tabanını doğrudan yaz.
                    if rk_val > 0 && min_free_mib > 2560 {
                        set_arg_val(arr, "--conversation-cache-min-free-mib", &min_free_mib.to_string());
                    } else {
                        remove_arg_with_val(arr, "--conversation-cache-min-free-mib");
                    }
                }
            }
        }

    // İsteğe bağlı dosya yolu düzenleme (`file_roles`: shard1/model, shard2/ple, mmproj, mtp, loop, pack)
    if let Some(roles) = patch.get("file_roles").and_then(|v| v.as_object()) {
        let get_role = |k1: &str, k2: Option<&str>| -> Result<Option<String>, String> {
            let raw = roles.get(k1).or_else(|| k2.and_then(|k| roles.get(k)));
            match raw.and_then(|v| v.as_str()) {
                Some(s) => Ok(Some(sanitize_profile_path_input(s)?)),
                None => Ok(None),
            }
        };

        let shard1 = get_role("shard1", Some("model"))?;
        let shard2 = get_role("shard2", Some("ple"))?;
        let mmproj = get_role("mmproj", Some("vision"))?;
        let mtp = get_role("mtp", None)?;
        let loop_path = get_role("loop", None)?;
        let pack = get_role("pack", None)?;

        for arr_key in ["args", "args_written"] {
            if let Some(arr) = obj.get_mut(arr_key).and_then(|v| v.as_array_mut()) {
                if let Some(ref s1) = shard1
                    && !s1.is_empty() {
                        if get_arg_val(arr, "--model").is_some()
                            || (is_glimmer_cfg && get_arg_val(arr, "--native").is_none())
                        {
                            set_arg_val(arr, "--model", s1);
                        } else {
                            set_arg_val(arr, "--native", s1);
                        }
                    }
                if let Some(ref s2) = shard2 {
                    if s2.is_empty() {
                        remove_arg_val(arr, "--ple-gguf");
                    } else {
                        set_arg_val(arr, "--ple-gguf", s2);
                    }
                }
                if let Some(ref mp) = mmproj {
                    if mp.is_empty() {
                        remove_arg_val(arr, "--mmproj");
                    } else if is_glimmer_cfg || get_arg_val(arr, "--mmproj").is_some() {
                        set_arg_val(arr, "--mmproj", mp);
                    }
                }
                if let Some(ref lp) = loop_path {
                    if lp.is_empty() {
                        remove_arg_val(arr, "--loop");
                    } else if get_arg_val(arr, "--loop").is_some() {
                        set_arg_val(arr, "--loop", lp);
                    }
                }
                if let Some(ref pk) = pack {
                    if pk.is_empty() {
                        remove_arg_val(arr, "--pack");
                    } else {
                        set_arg_val(arr, "--pack", pk);
                    }
                }
            }
        }

        if let Some(ref mp) = mmproj {
            if mp.is_empty() {
                obj.remove("glimmer_mmproj");
                if let Some(vis_obj) = obj.get_mut("vision").and_then(|v| v.as_object_mut()) {
                    vis_obj.remove("mmproj");
                }
            } else if is_glimmer_cfg || obj.contains_key("glimmer_mmproj") {
                obj.insert("glimmer_mmproj".to_string(), json!(mp));
                if let Some(vis_obj) = obj.get_mut("vision").and_then(|v| v.as_object_mut()) {
                    vis_obj.insert("mmproj".to_string(), json!(mp));
                }
            } else {
                let vis_obj = obj.entry("vision".to_string()).or_insert_with(|| json!({}));
                if let Some(vo) = vis_obj.as_object_mut() {
                    vo.insert("mmproj".to_string(), json!(mp));
                }
            }
        }
        if let Some(ref m) = mtp {
            if m.is_empty() {
                obj.remove("qwen4_mtp");
            } else {
                obj.insert("qwen4_mtp".to_string(), json!(m));
            }
        }
        if let Some(ref lp) = loop_path {
            if lp.is_empty() {
                obj.remove("qwen4_loop");
            } else {
                obj.insert("qwen4_loop".to_string(), json!(lp));
            }
        }
    }

    let formatted = serde_json::to_string_pretty(&cfg)
        .map_err(|e| format!("JSON serileştirme hatası: {e}"))?;
    static CFG_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = CFG_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = config_path.with_file_name(format!(
        ".{}.{}.{seq}.tmp",
        config_path.file_name().and_then(|n| n.to_str()).unwrap_or("strata"),
        std::process::id()
    ));
    fs::write(&tmp, &formatted)
        .map_err(|e| format!("Strata yapılandırması geçici dosyaya yazılamadı: {e}"))?;
    if fs::rename(&tmp, config_path).is_err() {
        let res = fs::write(config_path, &formatted);
        let _ = fs::remove_file(&tmp);
        res.map_err(|e| format!("Strata yapılandırması yazılamadı: {e}"))?;
    }

    parse_strata_native_config_summary(config_path)
        .ok_or_else(|| "Güncellenen yapılandırma tekrar okunamadı".to_string())
}

/// REST API üzerinden gelen Strata profil güncellemelerinde yalnızca izinli Strata profil dizinlerindeki
/// `.json` dosyalarının düzenlenmesine izin verir (keyfi dosya yazma / traversal koruması).
pub fn update_strata_native_config_sandboxed(
    config_path: &Path,
    patch: &Value,
) -> Result<Value, String> {
    let roots = allowed_strata_profile_roots();
    validate_strata_profile_path_in_dirs(config_path, &roots)?;
    update_strata_native_config(config_path, patch)
}

fn validate_strata_profile_path_in_dirs(
    config_path: &Path,
    allowed_roots: &[(PathBuf, Option<&str>)],
) -> Result<PathBuf, String> {
    let raw_str = config_path.to_string_lossy();
    if raw_str.trim().is_empty() {
        return Err("Profil yolu boş olamaz.".to_string());
    }
    if raw_str.chars().any(|c| c == '\0' || c == '\n' || c == '\r') {
        return Err("Profil yolu geçersiz kontrol karakteri içeriyor.".to_string());
    }
    if config_path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
        != Some("json")
    {
        return Err("Yalnızca .json uzantılı Strata profil dosyaları değiştirilebilir.".to_string());
    }
    if !config_path.is_file() {
        return Err(format!("Profil dosyası bulunamadı: {}", config_path.display()));
    }
    let canon_target = fs::canonicalize(config_path)
        .map_err(|e| format!("Profil yolu doğrulanamadı: {e}"))?;
    for (root, prefix_opt) in allowed_roots {
        let Ok(canon_root) = fs::canonicalize(root) else {
            continue;
        };
        if canon_target.parent() == Some(canon_root.as_path()) {
            let file_name = canon_target
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("");
            if prefix_opt.map(|pref| file_name.starts_with(pref)).unwrap_or(true) {
                return Ok(canon_target);
            }
        }
    }
    Err("Güvenlik engeli: yalnızca Strata profil dizinlerindeki JSON dosyaları değiştirilebilir.".to_string())
}

fn allowed_strata_profile_roots() -> Vec<(PathBuf, Option<&'static str>)> {
    let mut roots = Vec::new();
    if let Some(home) = user_home_dir() {
        roots.push((home.join(".strata").join("data").join("native-instances"), None));
    }
    if let Some(local) = local_appdata_dir() {
        roots.push((local.join("Strata").join("install"), Some("strata-")));
    }
    roots
}

/// Yalnızca izin verilen Strata profil dizinlerindeki tekil `.json` profil dosyasını siler;
/// model ağırlık dosyalarına (`.gguf`, `.strata`, `mmproj`, `mtp`) kesinlikle dokunmaz.
pub fn delete_strata_profile_in_dirs(
    config_path: &Path,
    allowed_roots: &[(PathBuf, Option<&str>)],
) -> Result<Value, String> {
    let raw_str = config_path.to_string_lossy();
    if raw_str.trim().is_empty() {
        return Err("Silinecek profil yolu boş olamaz.".to_string());
    }
    if raw_str.chars().any(|c| c == '\0' || c == '\n' || c == '\r') {
        return Err("Profil yolu geçersiz kontrol karakteri içeriyor.".to_string());
    }
    if config_path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
        != Some("json")
    {
        return Err("Yalnızca .json uzantılı Strata profil dosyaları silinebilir.".to_string());
    }
    if !config_path.exists() {
        return Err(format!("Profil dosyası bulunamadı: {}", config_path.display()));
    }
    if !config_path.is_file() {
        return Err("Hedef bir dosya değil; klasör silinemez.".to_string());
    }
    let canon_target = fs::canonicalize(config_path)
        .map_err(|e| format!("Profil yolu doğrulanamadı: {e}"))?;

    let mut allowed = false;
    for (root, prefix_opt) in allowed_roots {
        let Ok(canon_root) = fs::canonicalize(root) else {
            continue;
        };
        if canon_target.parent() == Some(canon_root.as_path()) {
            let file_name = canon_target
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("");
            let prefix_ok = prefix_opt
                .map(|pref| file_name.starts_with(pref))
                .unwrap_or(true);
            if prefix_ok {
                allowed = true;
                break;
            }
        }
    }
    if !allowed {
        return Err(
            "Güvenlik reddi: Yalnızca Strata profil dizinlerindeki profil dosyaları silinebilir."
                .to_string(),
        );
    }

    let config_id = canon_target
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_string();
    fs::remove_file(&canon_target)
        .map_err(|e| format!("Profil dosyası silinemedi: {e}"))?;

    Ok(json!({
        "ok": true,
        "config_id": config_id,
        "deleted_path": canon_target.to_string_lossy(),
    }))
}

/// Aktif Strata motoru bu profilde çalışmıyorsa profil JSON dosyasını güvenle siler.
pub fn delete_strata_profile(state: &AppState, config_path: &Path) -> Result<Value, String> {
    let _lifecycle_guard = STRATA_LIFECYCLE_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if STRATA_OP_IN_FLIGHT.load(std::sync::atomic::Ordering::Acquire) {
        return Err("Strata güncelleme veya geri alma işlemi sürerken profil silinemez.".to_string());
    }
    if port_open(state.paths.strata_port) {
        let active_is_target = ACTIVE_STRATA_CONFIG
            .get()
            .and_then(|m| m.lock().ok())
            .and_then(|g| g.clone())
            .map(|p| match (fs::canonicalize(&p), fs::canonicalize(config_path)) {
                (Ok(a), Ok(b)) => a == b,
                _ => p == config_path,
            })
            .unwrap_or(false);
        if active_is_target {
            return Err(
                "Bu profil şu anda Strata motorunda çalışıyor. Silmeden önce motoru durdurun."
                    .to_string(),
            );
        }
    }
    let target_canon = fs::canonicalize(config_path).ok();
    let res = delete_strata_profile_in_dirs(config_path, &allowed_strata_profile_roots())?;
    if let Some(lock) = ACTIVE_STRATA_CONFIG.get()
        && let Ok(mut g) = lock.lock()
        && let Some(ref active_p) = *g
    {
        let same = match (fs::canonicalize(active_p).ok(), target_canon.as_ref()) {
            (Some(a), Some(b)) => &a == b,
            _ => active_p == config_path,
        };
        if same {
            *g = None;
        }
    }
    crate::invalidate_strata_api_key_cache();
    Ok(res)
}

/// Windows süreç önceliğini `ui_resource_profile` değerine göre belirler.
/// `performance` -> NORMAL_PRIORITY_CLASS (0x20), `work` -> BELOW_NORMAL_PRIORITY_CLASS (0x4000).
pub fn strata_creation_flags_for_profile(profile: &str) -> u32 {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const NORMAL_PRIORITY_CLASS: u32 = 0x0000_0020;
    const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;
    if profile.eq_ignore_ascii_case("performance") {
        CREATE_NO_WINDOW | NORMAL_PRIORITY_CLASS
    } else {
        CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS
    }
}

pub fn is_strata_managed_by_minus(state: &AppState) -> bool {
    state
        .supervisor
        .snapshot()
        .into_iter()
        .any(|m| m.name == "strata-server" && m.alive)
}

static STRATA_LIFECYCLE_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

/// Çöken yerel motoru aynı profille temiz baştan başlatır. Strata çöken motoru kendisi de açar, ama ikinci
/// çöküşten sonra taslak ayarlarını kaldırır: yanıt yavaşlar, bu ayarı şart koşan modeller hiç açılmaz.
/// Kullanıcının durdurduğu motor kayıtlı olmadığı için yeniden açılmaz.
pub fn restart_lost_engine(state: &AppState) -> bool {
    let result = if state.supervisor.is_registered("strata-server") {
        let profile = ACTIVE_STRATA_CONFIG.get().and_then(|m| m.lock().ok()?.clone());
        stop_strata_server(state);
        start_strata_server(state, profile.as_deref().and_then(Path::to_str))
    } else if state.supervisor.is_registered("llama-server") {
        stop_llama_server(state);
        start_llama_server(state)
    } else {
        // Strata uygulamasının açtığı motoru Minus yönetmez; onu Strata toparlar.
        return port_open(state.paths.strata_port);
    };
    result["ok"] == true
}

/// Strata profil JSON `env` bloğundan yalnızca güvenli LLM/GPU ortam değişkenlerine izin verir.
pub fn is_allowed_strata_env_key(key: &str) -> bool {
    let trimmed = key.trim();
    if trimmed.is_empty()
        || trimmed.len() > 64
        || !trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        return false;
    }
    let up = trimmed.to_ascii_uppercase();
    const ALLOWED_PREFIXES: &[&str] = &[
        "STRATA_",
        "CUDA_",
        "GGML_",
        "LLAMA_",
        "OMP_",
        "MKL_",
        "OPENBLAS_",
        "KMP_",
        "HSA_",
        "ROCR_",
        "HIP_",
        "VULKAN_",
        "VK_",
        "TORCH_",
        "PYTORCH_",
        "NCCL_",
        "CUBLAS_",
        "HF_",
        "HUGGINGFACE_",
    ];
    up == "TOKENIZERS_PARALLELISM"
        || ALLOWED_PREFIXES.iter().any(|pref| up.starts_with(pref))
}

fn configure_isolated_python_cmd(cmd: &mut Command, control_dir: &Path) {
    // Not: CPython `-I` (isolated mode) hem `PYTHONPATH`'i hem de çalışma dizinini (`control_dir`)
    // `sys.path`'ten dışladığı için `-m serve.server` çağrısında `ModuleNotFoundError: serve` hatası verir.
    // Ayrıca `PYTHONPATH=control_dir` vermek Strata'nın `update` sırasındaki yeni `control/0.1.xx`
    // handover alt sürecini eski dizinle zehirler. Strata'nın kendi `strata.cmd` başlatıcısı gibi
    // `-s` + `PYTHONNOUSERSITE=1` + `PYTHONPATH` temizliği + `current_dir(control_dir)` kullanılır.
    cmd.arg("-s")
        .current_dir(control_dir)
        .env_remove("PYTHONSTARTUP")
        .env_remove("PYTHONHOME")
        .env_remove("PYTHONUSERBASE")
        .env_remove("PYTHONPATH")
        .env("PYTHONNOUSERSITE", "1")
        .env("PYTHONUTF8", "1")
        .env("PYTHONIOENCODING", "utf-8");
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);
}

fn canonicalize_script_in_dir(control_dir: &Path, script_name: &str) -> Result<PathBuf, String> {
    let canon_dir = fs::canonicalize(control_dir)
        .map_err(|e| format!("Strata control dizini doğrulanamadı: {e}"))?;
    let candidate = control_dir.join(script_name);
    let canon_script = fs::canonicalize(&candidate)
        .map_err(|_| format!("{script_name} bulunamadı: {}", candidate.display()))?;
    if !canon_script.starts_with(&canon_dir) || !canon_script.is_file() {
        return Err(format!(
            "Güvenlik reddi: {script_name} control dizini dışında."
        ));
    }
    Ok(canon_script)
}

fn sanitize_cli_arg(raw: &str, field: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(format!("{field} boş olamaz."));
    }
    if trimmed.starts_with('-') {
        return Err(format!("{field} '-' ile başlayamaz."));
    }
    if trimmed.chars().any(|c| c.is_control()) {
        return Err(format!("{field} geçersiz kontrol karakteri içeriyor."));
    }
    Ok(trimmed.to_string())
}

const MAX_STRATA_CMD_OUTPUT_BYTES: usize = 4 * 1024 * 1024;

fn read_stream_capped<R: std::io::Read>(mut reader: R) -> Vec<u8> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    let mut truncated = false;
    loop {
        match reader.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                let remaining = MAX_STRATA_CMD_OUTPUT_BYTES.saturating_sub(buf.len());
                if remaining > 0 {
                    let take = n.min(remaining);
                    buf.extend_from_slice(&chunk[..take]);
                    if take < n {
                        truncated = true;
                    }
                } else {
                    truncated = true;
                }
            }
            Err(_) => break,
        }
    }
    if truncated {
        buf.extend_from_slice(b"\n...[4 MiB sinirinda kisaltildi]");
    }
    buf
}

fn run_command_output_with_timeout(
    cmd: &mut Command,
    timeout: Duration,
) -> Result<std::process::Output, String> {
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    let _ = minus_core::assign_child_to_global_job(&child);
    let stdout_handle = child
        .stdout
        .take()
        .map(|s| std::thread::spawn(move || read_stream_capped(s)));
    let stderr_handle = child
        .stderr
        .take()
        .map(|s| std::thread::spawn(move || read_stream_capped(s)));
    let started = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let stdout = stdout_handle
                    .and_then(|h| h.join().ok())
                    .unwrap_or_default();
                let stderr = stderr_handle
                    .and_then(|h| h.join().ok())
                    .unwrap_or_default();
                return Ok(std::process::Output { status, stdout, stderr });
            }
            Ok(None) => {
                if started.elapsed() >= timeout {
                    minus_core::kill_process_tree(&mut child);
                    if let Some(h) = stdout_handle {
                        let _ = h.join();
                    }
                    if let Some(h) = stderr_handle {
                        let _ = h.join();
                    }
                    return Err(format!(
                        "Strata alt süreci zaman aşımına uğradı ({}s).",
                        timeout.as_secs()
                    ));
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(e) => {
                minus_core::kill_process_tree(&mut child);
                return Err(e.to_string());
            }
        }
    }
}

/// Strata headless sunucusunu (`python.exe -s -m serve.server --engine strata`) doğrudan Minus alt süreci olarak başlatır.
pub fn start_strata_server(state: &AppState, config_path_opt: Option<&str>) -> Value {
    let _lifecycle_guard = STRATA_LIFECYCLE_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if STRATA_OP_IN_FLIGHT.load(std::sync::atomic::Ordering::Acquire) {
        return json!({
            "ok": false,
            "running": false,
            "error": "Strata güncelleme veya geri alma işlemi devam ediyor; bitmeden başlatılamaz."
        });
    }

    let strata_port = state.paths.strata_port;
    if port_open(strata_port) {
        return json!({
            "ok": true,
            "already_running": true,
            "running": true,
            "managed_by_minus": is_strata_managed_by_minus(state),
            "port": strata_port
        });
    }

    let Some((python_exe, control_dir)) = find_strata_runtime() else {
        return json!({
            "ok": false,
            "running": false,
            "error": "Strata çalışma zamanı bulunamadı (%LOCALAPPDATA%\\Programs\\Strata\\control\\python\\python.exe)."
        });
    };

    let allowed_roots = allowed_strata_profile_roots();
    let target_cfg_path: Option<PathBuf> = if let Some(raw_cfg) = config_path_opt
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
    {
        match validate_strata_profile_path_in_dirs(Path::new(raw_cfg), &allowed_roots) {
            Ok(canon) => Some(canon),
            Err(e) => {
                return json!({
                    "ok": false,
                    "running": false,
                    "error": e
                });
            }
        }
    } else {
        find_strata_config_for_model("")
            .and_then(|v| v.get("config_path").and_then(|x| x.as_str()).map(PathBuf::from))
            .and_then(|p| validate_strata_profile_path_in_dirs(&p, &allowed_roots).ok())
    };

    let Some(cfg_path) = target_cfg_path else {
        return json!({
            "ok": false,
            "running": false,
            "error": "Strata model yapılandırması bulunamadı (~\\.strata\\data\\native-instances\\*.json)."
        });
    };

    // VRAM çakışmasını önlemek için önce llama-server'ı durdur
    let _ = stop_llama_server(state);
    let _ = fs::create_dir_all(&state.paths.logs_dir);

    let ready_file = state.paths.logs_dir.join("strata-ready.json");
    let _ = fs::remove_file(&ready_file);
    let (out_log, err_log) = match fs::File::create(state.paths.logs_dir.join("strata-server.log")) {
        Ok(f) => {
            let err = f.try_clone().map(Stdio::from).unwrap_or_else(|_| Stdio::null());
            (Stdio::from(f), err)
        }
        Err(_) => (Stdio::null(), Stdio::null()),
    };

    let mut cmd = Command::new(&python_exe);
    configure_isolated_python_cmd(&mut cmd, &control_dir);
    cmd.args([
        "-m",
        "serve.server",
        "--engine",
        "strata",
        "--config",
        &cfg_path.to_string_lossy(),
        "--host",
        "127.0.0.1",
        "--port",
        &strata_port.to_string(),
        "--ready-file",
        &ready_file.to_string_lossy(),
        "--shutdown-timeout",
        "30.0",
    ])
    .stdout(out_log)
    .stderr(err_log);

    // Config içinde özel env (ör. STRATA_RAM_KEEP_GIB) ve ui_resource_profile varsa aktar
    let mut resource_profile = String::from("work");
    if let Ok(raw) = fs::read_to_string(&cfg_path)
        && let Ok(v) = serde_json::from_str::<Value>(strip_utf8_bom(&raw)) {
            if let Some(rp) = v.get("ui_resource_profile").and_then(|x| x.as_str())
                && rp.eq_ignore_ascii_case("performance") {
                    resource_profile = "performance".to_string();
                }
            if let Some(env_map) = v.get("env").and_then(|e| e.as_object()) {
                for (ek, ev) in env_map {
                    let val = ev
                        .as_str()
                        .map(|s| s.to_string())
                        .unwrap_or_else(|| ev.to_string());
                    if is_allowed_strata_env_key(ek) && !val.is_empty() {
                        cmd.env(ek, val);
                    }
                }
            }
        }

    #[cfg(windows)]
    cmd.creation_flags(strata_creation_flags_for_profile(&resource_profile));

    set_active_strata_config(Some(cfg_path.clone()));
    match cmd.spawn() {
        Ok(child) => {
            state
                .supervisor
                .register_child("strata-server", child, true);
            crate::io_guard::ensure_io_guard_for_state(state);
            // İlk 4 saniyede hızlı çökme veya hızlı açılış kontrolü (35B ağırlık yüklemesi 25-60sn sürer)
            for _ in 0..8 {
                if port_open(strata_port) {
                    return json!({
                        "ok": true,
                        "started": true,
                        "running": true,
                        "managed_by_minus": true,
                        "port": strata_port,
                        "config_path": cfg_path.to_string_lossy(),
                        "output": "Strata headless motoru hazır."
                    });
                }
                if !is_strata_managed_by_minus(state) {
                    // Kaydı kalırsa sonraki mesaj, seçilen profil silindiği için başka bir modeli açardı.
                    let _ = state.supervisor.stop_child("strata-server");
                    set_active_strata_config(None);
                    return json!({
                        "ok": false,
                        "running": false,
                        "managed_by_minus": false,
                        "error": "Strata motoru başlarken kapandı; logs\\strata-server.log dosyasını kontrol edin."
                    });
                }
                std::thread::sleep(Duration::from_millis(500));
            }
            json!({
                "ok": true,
                "started": true,
                "starting": true,
                "running": port_open(strata_port),
                "managed_by_minus": true,
                "port": strata_port,
                "config_path": cfg_path.to_string_lossy(),
                "output": "Strata headless motoru başlatıldı (ağırlıklar VRAM/RAM'e yükleniyor, 20-60 sn sürebilir)."
            })
        }
        Err(e) => {
            set_active_strata_config(None);
            json!({
                "ok": false,
                "running": false,
                "error": format!("Strata başlatılamadı: {e}")
            })
        }
    }
}

/// Minus tarafından başlatılan Strata headless sürecini temizce durdurur.
pub fn stop_strata_server(state: &AppState) -> Value {
    let _lifecycle_guard = STRATA_LIFECYCLE_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let was_managed = is_strata_managed_by_minus(state);
    let _ = state.supervisor.stop_child("strata-server");
    for _ in 0..10 {
        if !port_open(state.paths.strata_port) {
            set_active_strata_config(None);
            let _ = fs::remove_file(state.paths.logs_dir.join("strata-ready.json"));
            return json!({
                "ok": true,
                "running": false,
                "managed_by_minus": false,
                "output": "Strata motoru durduruldu."
            });
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    let still_open = port_open(state.paths.strata_port);
    if still_open && !was_managed {
        return json!({
            "ok": false,
            "running": true,
            "managed_by_minus": false,
            "error": "Strata dışarıdan (Strata uygulaması ile) başlatılmış. Önce Strata uygulamasını kapatıp Minus içinden başlatın."
        });
    }
    json!({
        "ok": !still_open,
        "running": still_open,
        "managed_by_minus": is_strata_managed_by_minus(state)
    })
}

/// Strata'nın kendi içerik tabanlı başlık tarayıcısı (`strata_control.model_scan.scan`) ile
/// verilen klasör veya tekil model dosyasını salt-okunur tarar (GGUF/safetensors/.strata başlıkları).
/// Dosya rollerini (`model`, `shard1`, `shard2`, `ple`, `mmproj`, `vision`, `mtp`, `loop`) otomatik sınıflandırır.
pub fn scan_strata_model_path(target_path: &str) -> Value {
    let trimmed = target_path.trim();
    if trimmed.is_empty() {
        return json!({ "ok": false, "error": "Taranacak klasör veya dosya yolu boş olamaz." });
    }
    let p = Path::new(trimmed);
    if !p.exists() {
        return json!({ "ok": false, "error": format!("Yol bulunamadı: {trimmed}") });
    }
    let Some((python_exe, control_dir)) = find_strata_runtime() else {
        return json!({
            "ok": false,
            "error": "Strata çalışma zamanı bulunamadı (%LOCALAPPDATA%\\Programs\\Strata\\control\\python\\python.exe)."
        });
    };

    let py_snippet = "import json, sys; from strata_control import model_scan; print(json.dumps(model_scan.scan(sys.argv[1]), ensure_ascii=False))";
    let mut cmd = Command::new(&python_exe);
    configure_isolated_python_cmd(&mut cmd, &control_dir);
    cmd.args(["-c", py_snippet, trimmed]);

    match run_command_output_with_timeout(&mut cmd, Duration::from_secs(60)) {
        Ok(out) => {
            let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
            if !out.status.success() {
                return json!({
                    "ok": false,
                    "error": if !stderr.is_empty() { stderr } else { format!("model_scan hata kodu: {:?}", out.status.code()) }
                });
            }
            match serde_json::from_str::<Value>(&stdout) {
                Ok(scan) => json!({
                    "ok": true,
                    "path": trimmed,
                    "scan": scan
                }),
                Err(e) => json!({
                    "ok": false,
                    "error": format!("model_scan JSON ayrıştırma hatası: {e}"),
                    "raw": stdout
                }),
            }
        }
        Err(e) => json!({ "ok": false, "error": format!("Strata tarayıcı başlatılamadı: {e}") }),
    }
}

/// Strata'nın resmi `setup.py --gguf-dir ... --yes --no-start --output jsonl` akışı ile
/// yerel model klasöründen (otomatik veya manuel `--gguf-file ROLE=PATH` rol atamalarıyla)
/// kalıcı Strata profili (`%LOCALAPPDATA%\Strata\install\strata-*.json`) oluşturur.
pub fn adopt_strata_model_profile(req: &Value) -> Value {
    let raw_target_path = req
        .get("path")
        .or_else(|| req.get("gguf_dir"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let target_path = match sanitize_cli_arg(raw_target_path, "Model yolu") {
        Ok(s) => s,
        Err(e) => return json!({ "ok": false, "error": e }),
    };
    if !Path::new(&target_path).exists() {
        return json!({ "ok": false, "error": format!("Yol bulunamadı: {target_path}") });
    }
    let Some((python_exe, control_dir)) = find_strata_runtime() else {
        return json!({
            "ok": false,
            "error": "Strata çalışma zamanı bulunamadı (%LOCALAPPDATA%\\Programs\\Strata\\control\\python\\python.exe)."
        });
    };
    let setup_py = match canonicalize_script_in_dir(&control_dir, "setup.py") {
        Ok(p) => p,
        Err(e) => return json!({ "ok": false, "error": e }),
    };
    let Some(local_app) = local_appdata_dir() else {
        return json!({ "ok": false, "error": "LOCALAPPDATA dizini çözümlenemedi." });
    };
    let install_dir = local_app.join("Strata").join("install");
    let _ = fs::create_dir_all(&install_dir);

    let port = req.get("port").and_then(|v| v.as_u64()).unwrap_or(18500);
    if !(1024..=65535).contains(&port) {
        return json!({ "ok": false, "error": "Port 1024-65535 aralığında olmalıdır." });
    }

    let mut args: Vec<String> = vec![
        setup_py.to_string_lossy().to_string(),
        "--gguf-dir".to_string(),
        target_path.clone(),
        "--yes".to_string(),
        "--no-start".to_string(),
        "--no-browser".to_string(),
        "--output".to_string(),
        "jsonl".to_string(),
        "--port".to_string(),
        port.to_string(),
    ];

    if let Some(raw_fam) = req.get("family").and_then(|v| v.as_str()).filter(|s| !s.trim().is_empty()) {
        let fam = match sanitize_cli_arg(raw_fam, "family") {
            Ok(s) => s,
            Err(e) => return json!({ "ok": false, "error": e }),
        };
        args.push("--family".to_string());
        args.push(fam);
    }
    if let Some(raw_mdl) = req.get("model").and_then(|v| v.as_str()).filter(|s| !s.trim().is_empty()) {
        let mdl = match sanitize_cli_arg(raw_mdl, "model") {
            Ok(s) => s,
            Err(e) => return json!({ "ok": false, "error": e }),
        };
        args.push("--model".to_string());
        args.push(mdl);
    }
    if let Some(raw_lbl) = req.get("custom_label").and_then(|v| v.as_str()).filter(|s| !s.trim().is_empty()) {
        let lbl = match sanitize_cli_arg(raw_lbl, "custom_label") {
            Ok(s) => s,
            Err(e) => return json!({ "ok": false, "error": e }),
        };
        args.push("--custom-label".to_string());
        args.push(lbl);
    }
    if let Some(vis) = req.get("vision").and_then(|v| v.as_str()).map(|s| s.trim()).filter(|s| !s.is_empty())
        && matches!(vis, "yes" | "no" | "gpu" | "cpu") {
            args.push("--vision".to_string());
            args.push(vis.to_string());
        }
    // Manuel rol atamaları: shard1, shard2, mmproj, mtp
    if let Some(roles) = req.get("file_roles").and_then(|v| v.as_object()) {
        for role in ["shard1", "shard2", "mmproj", "mtp"] {
            if let Some(raw_fp) = roles.get(role).and_then(|v| v.as_str()).filter(|s| !s.trim().is_empty()) {
                let fp = match sanitize_cli_arg(raw_fp, role) {
                    Ok(s) => s,
                    Err(e) => return json!({ "ok": false, "error": e }),
                };
                args.push("--gguf-file".to_string());
                args.push(format!("{role}={fp}"));
            }
        }
    }

    let mut cmd = Command::new(&python_exe);
    configure_isolated_python_cmd(&mut cmd, &control_dir);
    cmd.args(&args)
        .env("STRATA_CONTROL_INSTALL", "1")
        .env("STRATA_INSTALL_DIR", &install_dir);

    match run_command_output_with_timeout(&mut cmd, Duration::from_secs(180)) {
        Ok(out) => {
            let stdout = String::from_utf8_lossy(&out.stdout).to_string();
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
            let mut events: Vec<Value> = Vec::new();
            let mut last_error: Option<String> = None;
            for line in stdout.lines() {
                let t = line.trim();
                if t.is_empty() {
                    continue;
                }
                if let Ok(ev) = serde_json::from_str::<Value>(t) {
                    if ev.get("event").and_then(|x| x.as_str()) == Some("error")
                        && let Some(msg) = ev.get("message").or_else(|| ev.get("error")).and_then(|x| x.as_str()) {
                            last_error = Some(msg.to_string());
                        }
                    if events.len() >= 200 {
                        events.remove(0);
                    }
                    events.push(ev);
                }
            }
            let profiles = list_strata_native_configs();
            let ok = out.status.success() && last_error.is_none();
            let err_msg = if ok {
                None
            } else {
                last_error.or_else(|| {
                    if !stderr.is_empty() {
                        Some(stderr.lines().rev().take(6).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join("\n"))
                    } else {
                        Some(format!("Strata setup.py hata kodu: {:?}", out.status.code()))
                    }
                })
            };
            let matched_profile = req
                .get("custom_label")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
                .and_then(find_strata_config_for_model)
                .or_else(|| {
                    Path::new(&target_path)
                        .file_name()
                        .and_then(|n| n.to_str())
                        .and_then(find_strata_config_for_model)
                })
                .or_else(|| profiles.first().cloned());
            json!({
                "ok": ok,
                "error": err_msg,
                "events": events,
                "profile": matched_profile,
                "profiles_count": profiles.len()
            })
        }
        Err(e) => json!({ "ok": false, "error": format!("Strata setup.py çalıştırılamadı: {e}") }),
    }
}

/// `strata update --check --output json` çıktısını UI'a uygun sade bir özete dönüştürür.
pub fn normalize_strata_update_report(raw: &Value) -> Value {
    let mut items: Vec<Value> = Vec::new();
    let mut push_item = |component: &str, title: &str, row: &Value| {
        let status = row.get("status").and_then(|v| v.as_str()).unwrap_or("unknown");
        let installed = match row.get("installed") {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Object(o)) => o
                .get("version")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            _ => String::new(),
        };
        let offered = match row.get("offered") {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Object(o)) => o
                .get("version")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            _ => String::new(),
        };
        let download_bytes = row
            .get("download_bytes")
            .and_then(|v| v.as_u64())
            .or_else(|| {
                row.get("offered")
                    .and_then(|o| o.get("size_bytes").or_else(|| o.get("download_bytes")))
                    .and_then(|v| v.as_u64())
            })
            .unwrap_or(0);
        let note = row.get("note").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let has_update = matches!(status, "available" | "install");
        items.push(json!({
            "component": component,
            "title": title,
            "installed": installed,
            "offered": offered,
            "status": status,
            "has_update": has_update,
            "download_bytes": download_bytes,
            "note": note,
        }));
    };

    if let Some(eng) = raw.get("engine") {
        push_item("engine", "Strata Ana Motor", eng);
    }
    if let Some(shapes) = raw.get("shape_engines").and_then(|v| v.as_array()) {
        for s in shapes {
            let shape = s.get("shape").and_then(|v| v.as_str()).unwrap_or("model");
            let title = s
                .get("title")
                .and_then(|v| v.as_str())
                .map(|t| format!("Motor ({t})"))
                .unwrap_or_else(|| format!("Motor ({shape})"));
            push_item(&format!("shape:{shape}"), &title, s);
        }
    }
    if let Some(ctl) = raw.get("control") {
        push_item("control", "Strata Control", ctl);
    }
    if let Some(app) = raw.get("app") {
        let st = app.get("status").and_then(|v| v.as_str()).unwrap_or("");
        if st != "not-in-feed" {
            push_item("app", "Strata Masaüstü", app);
        }
    }

    let update_items: Vec<&Value> = items
        .iter()
        .filter(|i| i.get("has_update").and_then(|v| v.as_bool()) == Some(true))
        .collect();
    let has_update = !update_items.is_empty();
    let feed_sequence = raw
        .get("feed")
        .and_then(|f| f.get("sequence"))
        .and_then(|v| v.as_u64());
    let summary = if has_update {
        let parts: Vec<String> = update_items
            .iter()
            .map(|i| {
                let title = i.get("title").and_then(|v| v.as_str()).unwrap_or("Strata");
                let inst = i.get("installed").and_then(|v| v.as_str()).unwrap_or("?");
                let off = i.get("offered").and_then(|v| v.as_str()).unwrap_or("yeni");
                if inst.is_empty() {
                    format!("{title}: {off}")
                } else {
                    format!("{title}: {inst} → {off}")
                }
            })
            .collect();
        parts.join(" · ")
    } else {
        "Strata bileşenleri güncel.".to_string()
    };

    json!({
        "ok": true,
        "has_update": has_update,
        "summary": summary,
        "feed_sequence": feed_sequence,
        "items": items,
        "updates": update_items,
        "checked_at_unix": std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0),
    })
}

/// İmzalı resmi Strata feed'ini salt-okunur sorgular (`strata.py update --check --output json`).
/// Hiçbir dosya indirmez veya değiştirmez.
pub fn check_strata_updates() -> Value {
    let Some((python_exe, control_dir)) = find_strata_runtime() else {
        return json!({
            "ok": false,
            "has_update": false,
            "error": "Strata çalışma zamanı bulunamadı (%LOCALAPPDATA%\\Programs\\Strata\\control\\python\\python.exe)."
        });
    };
    let strata_py = match canonicalize_script_in_dir(&control_dir, "strata.py") {
        Ok(p) => p,
        Err(e) => {
            return json!({
                "ok": false,
                "has_update": false,
                "error": e
            });
        }
    };

    let mut cmd = Command::new(&python_exe);
    configure_isolated_python_cmd(&mut cmd, &control_dir);
    cmd.args([
        strata_py.to_string_lossy().as_ref(),
        "update",
        "--check",
        "--output",
        "json",
    ]);

    match run_command_output_with_timeout(&mut cmd, Duration::from_secs(60)) {
        Ok(out) => {
            let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
            // Son geçerli JSON satırını bul (varsa ön uyarı satırlarını atla)
            let parsed = stdout
                .lines()
                .rev()
                .find_map(|l| serde_json::from_str::<Value>(l.trim()).ok())
                .or_else(|| serde_json::from_str::<Value>(&stdout).ok());
            match parsed {
                Some(raw) => {
                    if raw.get("ok").and_then(|v| v.as_bool()) == Some(false) {
                        let msg = raw
                            .pointer("/error/message")
                            .or_else(|| raw.get("error"))
                            .and_then(|v| v.as_str())
                            .unwrap_or("Strata güncelleme kontrolü başarısız.")
                            .to_string();
                        json!({ "ok": false, "has_update": false, "error": msg })
                    } else {
                        normalize_strata_update_report(&raw)
                    }
                }
                None => json!({
                    "ok": false,
                    "has_update": false,
                    "error": if !stderr.is_empty() { stderr } else { format!("Strata güncelleme çıktısı okunamadı (kod: {:?})", out.status.code()) }
                }),
            }
        }
        Err(e) => json!({
            "ok": false,
            "has_update": false,
            "error": format!("Strata güncelleme kontrolü başlatılamadı: {e}")
        }),
    }
}

static STRATA_UPDATE_PROGRESS: OnceLock<Mutex<Value>> = OnceLock::new();

fn set_strata_update_progress(v: Value) {
    let lock = STRATA_UPDATE_PROGRESS.get_or_init(|| Mutex::new(json!({ "active": false })));
    if let Ok(mut g) = lock.lock() {
        *g = v;
    }
}

fn localize_strata_phase(phase: &str, raw_msg: &str, label: &str) -> String {
    let low = raw_msg.to_ascii_lowercase();
    match phase {
        "feed" => "İmzalı güncelleme listesi okunuyor…".to_string(),
        "download" => {
            if !label.is_empty() && label != "Strata" {
                format!("İndiriliyor: {label}")
            } else {
                "Paket indiriliyor…".to_string()
            }
        }
        "verify" => {
            if low.contains("unpack") {
                "Paket çıkarılıyor…".to_string()
            } else {
                "İmza ve dosya bütünlüğü doğrulanıyor…".to_string()
            }
        }
        "test" => "Yeni motor test başlatması yapılıyor…".to_string(),
        "switch" => "Yeni sürüme geçiliyor…".to_string(),
        "repair" => "Hasarlı paket onarılıyor…".to_string(),
        "done" => "Bileşen kuruldu".to_string(),
        _ => {
            if !raw_msg.trim().is_empty() {
                raw_msg.trim().to_string()
            } else {
                "Güncelleme sürüyor…".to_string()
            }
        }
    }
}

pub fn get_strata_update_progress() -> Value {
    let lock = STRATA_UPDATE_PROGRESS.get_or_init(|| Mutex::new(json!({ "active": false })));
    lock.lock()
        .map(|g| g.clone())
        .unwrap_or_else(|_| json!({ "active": false }))
}

/// Minus yönetimindeki Strata motorunu gerekirse durdurup imzalı güncellemeyi uygular.
static STRATA_OP_IN_FLIGHT: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

struct StrataOpGuard;

impl StrataOpGuard {
    fn try_acquire() -> Option<Self> {
        STRATA_OP_IN_FLIGHT
            .compare_exchange(
                false,
                true,
                std::sync::atomic::Ordering::AcqRel,
                std::sync::atomic::Ordering::Acquire,
            )
            .ok()
            .map(|_| Self)
    }
}

impl Drop for StrataOpGuard {
    fn drop(&mut self) {
        STRATA_OP_IN_FLIGHT.store(false, std::sync::atomic::Ordering::Release);
    }
}

/// İlerleme olaylarını canlı olarak `get_strata_update_progress()` üzerinden yayınlar.
pub fn apply_strata_update(state: &AppState) -> Value {
    let Some(_op_guard) = StrataOpGuard::try_acquire() else {
        return json!({
            "ok": false,
            "in_progress": true,
            "progress": get_strata_update_progress(),
            "error": "Strata güncelleme veya geri alma işlemi zaten devam ediyor; lütfen bitmesini bekleyin."
        });
    };
    let Some((python_exe, control_dir)) = find_strata_runtime() else {
        let res = json!({
            "ok": false,
            "error": "Strata çalışma zamanı bulunamadı."
        });
        set_strata_update_progress(json!({ "active": false, "ok": false, "error": res["error"] }));
        return res;
    };
    let strata_py = match canonicalize_script_in_dir(&control_dir, "strata.py") {
        Ok(p) => p,
        Err(e) => {
            let res = json!({ "ok": false, "error": e });
            set_strata_update_progress(json!({ "active": false, "ok": false, "error": res["error"] }));
            return res;
        }
    };
    set_strata_update_progress(json!({
        "active": true,
        "phase": "preparing",
        "label": "Strata",
        "message": "Güncelleme hazırlanıyor…",
        "done_bytes": 0,
        "total_bytes": 0,
        "percent": 0,
        "bytes_per_second": 0,
    }));
    if is_strata_managed_by_minus(state) || port_open(state.paths.strata_port) {
        set_strata_update_progress(json!({
            "active": true,
            "phase": "stopping",
            "label": "Strata",
            "message": "Çalışan model durduruluyor…",
            "done_bytes": 0,
            "total_bytes": 0,
            "percent": 0,
            "bytes_per_second": 0,
        }));
        let stop_res = stop_strata_server(state);
        std::thread::sleep(Duration::from_millis(600));
        if port_open(state.paths.strata_port) {
            let err = stop_res
                .get("error")
                .and_then(|v| v.as_str())
                .unwrap_or("Strata motoru durdurulamadığı için güncelleme iptal edildi.")
                .to_string();
            set_strata_update_progress(json!({ "active": false, "ok": false, "error": err }));
            return json!({ "ok": false, "error": err });
        }
    }

    let mut cmd = Command::new(&python_exe);
    configure_isolated_python_cmd(&mut cmd, &control_dir);
    cmd.args([
        strata_py.to_string_lossy().as_ref(),
        "update",
        "--yes",
        "--stop-model",
        "--output",
        "jsonl",
    ])
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());

    let mut child = match cmd.spawn() {
        Ok(c) => {
            let _ = minus_core::assign_child_to_global_job(&c);
            c
        }
        Err(e) => {
            let err = format!("Strata güncellemesi çalıştırılamadı: {e}");
            set_strata_update_progress(json!({ "active": false, "ok": false, "error": err }));
            return json!({ "ok": false, "error": err });
        }
    };

    let stderr_rx = child.stderr.take().map(|mut s| {
        let (tx, rx) = std::sync::mpsc::channel::<String>();
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = std::io::Read::read_to_end(&mut s, &mut buf);
            let _ = tx.send(String::from_utf8_lossy(&buf).into_owned());
        });
        rx
    });

    let mut events: Vec<Value> = Vec::new();
    let mut last_error: Option<String> = None;
    let mut results = Value::Null;
    let mut completed_components: Vec<String> = Vec::new();
    let mut completed_bytes: u64 = 0;
    let mut active_dl_key = String::new();
    let mut active_dl_total: u64 = 0;

    let update_deadline = std::time::Instant::now() + Duration::from_secs(600);
    let stall_limit = Duration::from_secs(180);
    let mut last_activity = std::time::Instant::now();
    let mut timed_out = false;
    let mut stalled = false;
    if let Some(stdout) = child.stdout.take() {
        let (tx, rx) = std::sync::mpsc::channel::<String>();
        std::thread::spawn(move || {
            let reader = std::io::BufReader::new(stdout);
            for line in std::io::BufRead::lines(reader).map_while(Result::ok) {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        loop {
            let now = std::time::Instant::now();
            if now >= update_deadline {
                timed_out = true;
                minus_core::kill_process_tree(&mut child);
                break;
            }
            if now.duration_since(last_activity) >= stall_limit {
                stalled = true;
                minus_core::kill_process_tree(&mut child);
                break;
            }
            let wait_for = (update_deadline - now).min(Duration::from_secs(1));
            let line = match rx.recv_timeout(wait_for) {
                Ok(l) => {
                    last_activity = std::time::Instant::now();
                    l
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                    if let Ok(Some(_)) = child.try_wait() {
                        break;
                    }
                    continue;
                }
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            };
            let t = line.trim();
            if t.is_empty() {
                continue;
            }
            if let Ok(ev) = serde_json::from_str::<Value>(t) {
                let kind = ev.get("event").and_then(|v| v.as_str()).unwrap_or("");
                if kind == "progress" {
                    let done = ev.get("done").or_else(|| ev.get("done_bytes")).and_then(|v| v.as_u64()).unwrap_or(0);
                    let total = ev.get("total").or_else(|| ev.get("total_bytes")).and_then(|v| v.as_u64()).unwrap_or(0);
                    let pct = ev
                        .get("percent")
                        .and_then(|v| v.as_u64())
                        .unwrap_or_else(|| done.saturating_mul(100).checked_div(total).unwrap_or(0))
                        .min(100);
                    let bps = ev.get("bytes_per_second").and_then(|v| v.as_u64()).unwrap_or(0);
                    let label = ev.get("label").and_then(|v| v.as_str()).unwrap_or("Strata");
                    let phase = ev.get("phase").and_then(|v| v.as_str()).unwrap_or("download");
                    let component = ev.get("component").and_then(|v| v.as_str()).unwrap_or("");
                    let dl_key = if !component.is_empty() {
                        component.to_string()
                    } else {
                        label.to_string()
                    };
                    if !active_dl_key.is_empty() && active_dl_key != dl_key {
                        completed_bytes = completed_bytes.saturating_add(active_dl_total);
                        if !completed_components.contains(&active_dl_key) {
                            completed_components.push(active_dl_key.clone());
                        }
                    }
                    active_dl_key = dl_key;
                    active_dl_total = total;
                    let overall_done = completed_bytes.saturating_add(done.min(total));
                    let eta_seconds = if bps > 0 && total > done {
                        Some(((total - done) as f64 / bps as f64).ceil() as u64)
                    } else {
                        None
                    };
                    set_strata_update_progress(json!({
                        "active": true,
                        "phase": phase,
                        "component": component,
                        "label": label,
                        "message": format!("İndiriliyor: {label}"),
                        "done_bytes": done,
                        "total_bytes": total,
                        "overall_done_bytes": overall_done,
                        "percent": pct,
                        "bytes_per_second": bps,
                        "eta_seconds": eta_seconds,
                        "completed_components": completed_components,
                    }));
                } else if kind == "phase" || kind == "waiting" {
                    let phase = ev.get("phase").and_then(|v| v.as_str()).unwrap_or(kind);
                    let raw_msg = ev.get("message").and_then(|v| v.as_str()).unwrap_or("");
                    let component = ev.get("component").and_then(|v| v.as_str()).unwrap_or("");
                    if phase == "done" && !component.is_empty() && !completed_components.iter().any(|c| c == component) {
                        completed_components.push(component.to_string());
                    }
                    let prev = get_strata_update_progress();
                    let label = prev.get("label").and_then(|v| v.as_str()).unwrap_or("Strata").to_string();
                    let msg = localize_strata_phase(phase, raw_msg, &label);
                    let done = if phase == "download" { 0 } else { prev.get("done_bytes").and_then(|v| v.as_u64()).unwrap_or(0) };
                    let total = if phase == "download" { 0 } else { prev.get("total_bytes").and_then(|v| v.as_u64()).unwrap_or(0) };
                    let pct = if phase == "download" { 0 } else { prev.get("percent").and_then(|v| v.as_u64()).unwrap_or(0) };
                    let overall_done = prev.get("overall_done_bytes").and_then(|v| v.as_u64()).unwrap_or(completed_bytes);
                    set_strata_update_progress(json!({
                        "active": true,
                        "phase": phase,
                        "component": component,
                        "label": label,
                        "message": msg,
                        "done_bytes": done,
                        "total_bytes": total,
                        "overall_done_bytes": overall_done,
                        "percent": pct,
                        "bytes_per_second": if phase == "download" { 0 } else { prev.get("bytes_per_second").and_then(|v| v.as_u64()).unwrap_or(0) },
                        "eta_seconds": Value::Null,
                        "completed_components": completed_components,
                    }));
                }
                if ev.get("ok").and_then(|v| v.as_bool()) == Some(false) {
                    let m = ev
                        .pointer("/error/message")
                        .or_else(|| ev.get("error"))
                        .or_else(|| ev.get("message"))
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or("Strata güncelleme işlemi başarısız oldu.");
                    last_error = Some(m.to_string());
                }
                if let Some(r) = ev.get("results") {
                    results = r.clone();
                }
                if events.len() >= 200 {
                    events.remove(0);
                }
                events.push(ev);
            }
        }
    }

    if stalled && last_error.is_none() {
        last_error = Some("Strata güncelleme işlemi 180 saniye boyunca yanıt vermediği için durduruldu.".to_string());
    } else if timed_out && last_error.is_none() {
        last_error = Some("Strata güncelleme işlemi zaman aşımına uğradı (600s).".to_string());
    }
    let status = child.wait();
    let stderr = stderr_rx
        .and_then(|rx| rx.recv_timeout(Duration::from_secs(2)).ok())
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    let exit_ok = !timed_out && !stalled && status.as_ref().map(|s| s.success()).unwrap_or(false);
    let ok = exit_ok && last_error.is_none();
    let (pruned_old_versions, synced_vision_profiles) = if ok {
        local_appdata_dir()
            .map(|l| {
                let comp_dir = l.join("Strata").join("components");
                let pruned = prune_old_strata_components(&comp_dir);
                let synced = sync_strata_profile_vision_exe_in_dirs(
                    &comp_dir,
                    &allowed_strata_profile_roots(),
                );
                (pruned, synced)
            })
            .unwrap_or_default()
    } else {
        (Vec::new(), Vec::new())
    };
    let err_msg = if ok {
        Value::Null
    } else {
        json!(last_error.unwrap_or_else(|| {
            if !stderr.is_empty() {
                stderr
            } else {
                "Strata güncelleme işlemi tamamlanamadı.".to_string()
            }
        }))
    };
    set_strata_update_progress(json!({
        "active": false,
        "ok": ok,
        "phase": if ok { "done" } else { "error" },
        "error": err_msg,
    }));
    json!({
        "ok": ok,
        "exit_code": status.ok().and_then(|s| s.code()),
        "results": results,
        "events": events,
        "pruned_old_versions": pruned_old_versions,
        "synced_vision_profiles": synced_vision_profiles,
        "error": err_msg,
    })
}

/// Bir sürüm dizininde yalnızca aktif/en yeni sürüm ile 1 önceki (rollback) sürümü tutup daha eskilerini siler.
fn prune_version_dir(dir: &Path, keep_names: &[String], max_keep: usize) -> Vec<String> {
    let Ok(rd) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut dirs: Vec<(String, PathBuf)> = rd
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            if !p.is_dir() {
                return None;
            }
            let name = p.file_name()?.to_str()?.to_string();
            if !name.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false) {
                return None;
            }
            Some((name, p))
        })
        .collect();
    if dirs.len() <= max_keep {
        return Vec::new();
    }
    dirs.sort_by(|(a, _), (b, _)| parse_semver_key(b).cmp(&parse_semver_key(a)).then_with(|| b.cmp(a)));

    let mut keep: std::collections::HashSet<String> = std::collections::HashSet::new();
    for k in keep_names {
        let t = k.trim();
        if !t.is_empty() && dirs.iter().any(|(n, _)| n == t) {
            keep.insert(t.to_string());
        }
    }
    for (name, _) in &dirs {
        if keep.len() >= max_keep {
            break;
        }
        keep.insert(name.clone());
    }

    let mut removed = Vec::new();
    for (name, path) in dirs {
        if !keep.contains(&name) && fs::remove_dir_all(&path).is_ok() {
            removed.push(path.to_string_lossy().into_owned());
        }
    }
    removed
}

/// Strata `control`, ana `engine` ve `shapes/*/engine` klasörlerinde yalnızca aktif + 1 önceki sürümü bırakır.
pub fn prune_old_strata_components(components_dir: &Path) -> Vec<String> {
    let mut removed = Vec::new();
    let state_json: Value = fs::read_to_string(components_dir.join(".updates").join("state.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or(Value::Null);

    // 1) control
    let mut ctrl_keep = Vec::new();
    if let Ok(raw) = fs::read_to_string(components_dir.join("control").join("active.json"))
        && let Ok(v) = serde_json::from_str::<Value>(&raw)
            && let Some(f) = v.get("folder").or_else(|| v.get("version")).and_then(|x| x.as_str()) {
                ctrl_keep.push(f.to_string());
            }
    if let Some(prev) = state_json.pointer("/control/previous/folder").and_then(|v| v.as_str()) {
        ctrl_keep.push(prev.to_string());
    }
    removed.extend(prune_version_dir(&components_dir.join("control"), &ctrl_keep, 2));

    // 2) ana engine
    let mut eng_keep = Vec::new();
    if let Some(act) = state_json.pointer("/engine/active").and_then(|v| v.as_str()) {
        eng_keep.push(act.to_string());
    }
    if let Some(prev) = state_json.pointer("/engine/previous").and_then(|v| v.as_str()) {
        eng_keep.push(prev.to_string());
    }
    removed.extend(prune_version_dir(&components_dir.join("engine"), &eng_keep, 2));

    // 3) shapes/*/engine
    let shapes_dir = components_dir.join("shapes");
    if let Ok(rd) = fs::read_dir(&shapes_dir) {
        for entry in rd.flatten() {
            let sp = entry.path();
            if !sp.is_dir() {
                continue;
            }
            let mut sh_keep = Vec::new();
            if let Ok(raw) = fs::read_to_string(sp.join(".updates").join("state.json"))
                && let Ok(v) = serde_json::from_str::<Value>(strip_utf8_bom(&raw)) {
                    for ptr in [
                        "/engine/active",
                        "/engine/unproven/folder",
                        "/engine/proven_folder",
                        "/engine/previous",
                    ] {
                        if let Some(folder) = v.pointer(ptr).and_then(|x| x.as_str()) {
                            let s = folder.trim().to_string();
                            if !s.is_empty() && !sh_keep.contains(&s) {
                                sh_keep.push(s);
                            }
                        }
                    }
                }
            removed.extend(prune_version_dir(&sp.join("engine"), &sh_keep, 2));
        }
    }
    removed
}

fn find_active_vision_exe_in_engine_dir(engine_dir: &Path, active_hint: Option<&str>) -> Option<PathBuf> {
    if let Some(hint) = active_hint.map(str::trim).filter(|s| !s.is_empty()) {
        let cand = engine_dir.join(hint).join("strata-vision.exe");
        if cand.is_file() {
            return Some(cand);
        }
    }
    let Ok(rd) = fs::read_dir(engine_dir) else {
        return None;
    };
    let mut dirs: Vec<(String, PathBuf)> = rd
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            if !p.is_dir() {
                return None;
            }
            let name = p.file_name()?.to_str()?.to_string();
            if !name.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false) {
                return None;
            }
            let vis = p.join("strata-vision.exe");
            if vis.is_file() {
                Some((name, vis))
            } else {
                None
            }
        })
        .collect();
    dirs.sort_by(|(a, _), (b, _)| parse_semver_key(b).cmp(&parse_semver_key(a)).then_with(|| b.cmp(a)));
    dirs.into_iter().next().map(|(_, p)| p)
}

/// Güncelleme/budama sonrası Strata profillerindeki eski veya silinmiş `vision.exe` yollarını
/// ilgili şeklin/ana motorun aktif `strata-vision.exe` yoluna senkronize eder.
pub fn sync_strata_profile_vision_exe_in_dirs(
    components_dir: &Path,
    profile_roots: &[(PathBuf, Option<&str>)],
) -> Vec<String> {
    let mut updated_profiles = Vec::new();
    let state_json: Value = fs::read_to_string(components_dir.join(".updates").join("state.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or(Value::Null);
    let main_active = state_json.pointer("/engine/active").and_then(|v| v.as_str());
    let main_vision = find_active_vision_exe_in_engine_dir(&components_dir.join("engine"), main_active);

    let mut shape_visions: std::collections::HashMap<String, PathBuf> = std::collections::HashMap::new();
    if let Ok(rd) = fs::read_dir(components_dir.join("shapes")) {
        for entry in rd.flatten() {
            let sp = entry.path();
            if !sp.is_dir() {
                continue;
            }
            let Some(shape_name) = sp.file_name().and_then(|n| n.to_str()).map(|s| s.to_ascii_lowercase()) else {
                continue;
            };
            let st_val: Value = fs::read_to_string(sp.join(".updates").join("state.json"))
                .ok()
                .and_then(|s| serde_json::from_str(strip_utf8_bom(&s)).ok())
                .unwrap_or(Value::Null);
            let sh_active = st_val
                .pointer("/engine/active")
                .or_else(|| st_val.pointer("/engine/unproven/folder"))
                .or_else(|| st_val.pointer("/engine/proven_folder"))
                .and_then(|v| v.as_str());
            if let Some(vis) = find_active_vision_exe_in_engine_dir(&sp.join("engine"), sh_active) {
                shape_visions.insert(shape_name, vis);
            }
        }
    }

    for (root, prefix_opt) in profile_roots {
        let Ok(rd) = fs::read_dir(root) else {
            continue;
        };
        for entry in rd.flatten() {
            let path = entry.path();
            if !path.is_file() || path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            if let Some(pref) = prefix_opt {
                let fname = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
                if !fname.starts_with(pref) {
                    continue;
                }
            }
            let Ok(raw) = fs::read_to_string(&path) else {
                continue;
            };
            let Ok(mut cfg) = serde_json::from_str::<Value>(strip_utf8_bom(&raw)) else {
                continue;
            };
            let Some(cur_exe) = cfg.pointer("/vision/exe").and_then(|v| v.as_str()).map(|s| s.trim().to_string()) else {
                continue;
            };
            if cur_exe.is_empty() {
                continue;
            }
            let cur_norm = cur_exe.replace('/', "\\").to_ascii_lowercase();
            let target_vis: Option<&PathBuf> = if let Some(idx) = cur_norm.find("\\shapes\\") {
                let rest = &cur_norm[idx + "\\shapes\\".len()..];
                let shape = rest.split('\\').next().unwrap_or("");
                shape_visions.get(shape).or(main_vision.as_ref())
            } else if cur_norm.contains("\\components\\engine\\") {
                main_vision.as_ref()
            } else {
                None
            };
            let Some(new_vis) = target_vis else {
                continue;
            };
            let new_exe_str = new_vis.to_string_lossy().into_owned();
            if cur_exe.eq_ignore_ascii_case(&new_exe_str) {
                continue;
            }
            if let Some(vis_obj) = cfg.get_mut("vision").and_then(|v| v.as_object_mut()) {
                vis_obj.insert("exe".to_string(), json!(new_exe_str));
            } else {
                continue;
            }
            if let Ok(formatted) = serde_json::to_string_pretty(&cfg) {
                let tmp = path.with_file_name(format!(".{}.vis.tmp", path.file_name().and_then(|n| n.to_str()).unwrap_or("strata")));
                if fs::write(&tmp, &formatted).is_ok() {
                    if fs::rename(&tmp, &path).is_err() {
                        let _ = fs::write(&path, &formatted);
                        let _ = fs::remove_file(&tmp);
                    }
                    updated_profiles.push(path.to_string_lossy().into_owned());
                }
            }
        }
    }
    updated_profiles
}

/// Önceki Strata motor sürümüne geri döner (`strata.py components rollback --output json`).
pub fn rollback_strata_engine(state: &AppState) -> Value {
    let Some(_op_guard) = StrataOpGuard::try_acquire() else {
        return json!({
            "ok": false,
            "in_progress": true,
            "progress": get_strata_update_progress(),
            "error": "Strata güncelleme veya geri alma işlemi zaten devam ediyor; lütfen bitmesini bekleyin."
        });
    };
    let Some((python_exe, control_dir)) = find_strata_runtime() else {
        return json!({ "ok": false, "error": "Strata çalışma zamanı bulunamadı." });
    };
    let strata_py = match canonicalize_script_in_dir(&control_dir, "strata.py") {
        Ok(p) => p,
        Err(e) => return json!({ "ok": false, "error": e }),
    };
    if is_strata_managed_by_minus(state) || port_open(state.paths.strata_port) {
        let stop_res = stop_strata_server(state);
        std::thread::sleep(Duration::from_millis(600));
        if port_open(state.paths.strata_port) {
            let err = stop_res
                .get("error")
                .and_then(|v| v.as_str())
                .unwrap_or("Strata motoru durdurulamadığı için geri alma iptal edildi.")
                .to_string();
            return json!({ "ok": false, "error": err });
        }
    }

    let mut cmd = Command::new(&python_exe);
    configure_isolated_python_cmd(&mut cmd, &control_dir);
    cmd.args([
        strata_py.to_string_lossy().as_ref(),
        "components",
        "rollback",
        "--output",
        "json",
    ]);

    match run_command_output_with_timeout(&mut cmd, Duration::from_secs(180)) {
        Ok(out) => {
            let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
            let parsed = stdout
                .lines()
                .rev()
                .find_map(|l| serde_json::from_str::<Value>(l.trim()).ok())
                .or_else(|| serde_json::from_str::<Value>(&stdout).ok());
            match parsed {
                Some(v) => {
                    let ok = out.status.success() && v.get("ok").and_then(|x| x.as_bool()) != Some(false);
                    json!({
                        "ok": ok,
                        "result": v,
                        "error": if ok {
                            Value::Null
                        } else {
                            json!(v
                                .pointer("/error/message")
                                .or_else(|| v.get("error"))
                                .or_else(|| v.get("message"))
                                .and_then(|x| x.as_str())
                                .filter(|s| !s.trim().is_empty())
                                .unwrap_or("Geri alma başarısız."))
                        }
                    })
                }
                None => json!({
                    "ok": false,
                    "error": if !stderr.is_empty() {
                        stderr
                    } else if out.status.success() {
                        "Rollback geçerli JSON yanıtı döndürmedi.".to_string()
                    } else {
                        "Rollback başarısız.".to_string()
                    }
                }),
            }
        }
        Err(e) => json!({ "ok": false, "error": format!("Rollback çalıştırılamadı: {e}") }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strata_env_allowlist_blocks_python_injection_keys() {
        assert!(is_allowed_strata_env_key("STRATA_RAM_KEEP_GIB"));
        assert!(is_allowed_strata_env_key("CUDA_VISIBLE_DEVICES"));
        assert!(is_allowed_strata_env_key("GGML_CUDA_ENABLE_UNIFIED_MEMORY"));
        assert!(is_allowed_strata_env_key("TOKENIZERS_PARALLELISM"));
        assert!(!is_allowed_strata_env_key("PYTHONPATH"));
        assert!(!is_allowed_strata_env_key("PYTHONSTARTUP"));
        assert!(!is_allowed_strata_env_key("PATH"));
        assert!(!is_allowed_strata_env_key("LD_PRELOAD"));
        assert!(!is_allowed_strata_env_key(""));
    }

    #[test]
    fn normalizes_strata_update_report_with_available_and_current() {
        let raw = json!({
            "ok": true,
            "feed": { "sequence": 42 },
            "engine": {
                "status": "available",
                "installed": { "version": "0.1.94", "backend": "cuda" },
                "offered": { "version": "0.1.97" }
            },
            "shape_engines": [
                {
                    "shape": "q4_lite",
                    "title": "Qwen4-35B-A3B",
                    "status": "available",
                    "installed": "0.1.94",
                    "offered": "0.1.95",
                    "download_bytes": 157286400
                }
            ],
            "control": {
                "status": "available",
                "installed": "0.2.17",
                "offered": "0.2.18"
            },
            "app": { "status": "not-in-feed" }
        });
        let norm = normalize_strata_update_report(&raw);
        assert_eq!(norm["ok"], true);
        assert_eq!(norm["has_update"], true);
        assert_eq!(norm["feed_sequence"], 42);
        assert_eq!(norm["updates"].as_array().unwrap().len(), 3);
        assert_eq!(norm["items"][0]["installed"], "0.1.94");
        assert!(norm["summary"].as_str().unwrap().contains("0.1.94 → 0.1.97"));
        assert!(norm["summary"].as_str().unwrap().contains("0.1.94 → 0.1.95"));
        assert!(norm["summary"].as_str().unwrap().contains("0.2.17 → 0.2.18"));
    }

    #[test]
    fn parses_and_updates_glimmer_install_profile() {
        let tmp = std::env::temp_dir().join("minus_test_glimmer_profile.json");
        let sample = json!({
            "exe": "component:strata-glimmer",
            "args": [
                "--model", "C:\\models\\glimmer\\Muse-Glimmer-1.5-30B-GSQ-RCO-IQ3_XXS.gguf",
                "--ctx", "262144",
                "--parallel", "1",
                "--kv", "auto",
                "--mmproj", "C:\\models\\glimmer\\mmproj-Muse-Glimmer-1.5-30B-Q8_0.gguf",
                "--vision-mode", "cpu"
            ],
            "args_written": [
                "--model", "C:\\models\\glimmer\\Muse-Glimmer-1.5-30B-GSQ-RCO-IQ3_XXS.gguf",
                "--ctx", "262144",
                "--kv", "auto"
            ],
            "model_name": "glimmer-gsq-rco-iq3_xxs",
            "arch": "muse-glimmer",
            "family": "glimmer",
            "port": 8080,
            "glimmer_mmproj": "C:\\models\\glimmer\\mmproj-Muse-Glimmer-1.5-30B-Q8_0.gguf",
            "mtp": true,
            "reasoning_effort": "high",
            "ui_vision_enabled": true
        });
        fs::write(&tmp, serde_json::to_string_pretty(&sample).unwrap()).unwrap();
        let parsed = parse_strata_native_config_summary(&tmp).expect("parsed glimmer");
        assert_eq!(parsed["max_context"], "262144");
        assert_eq!(parsed["effort"], "high");
        assert_eq!(parsed["has_vision_mmproj"], true);
        assert_eq!(parsed["has_mtp"], true);
        assert_eq!(parsed["files"]["mmproj"], "C:\\models\\glimmer\\mmproj-Muse-Glimmer-1.5-30B-Q8_0.gguf");

        let updated = update_strata_native_config(&tmp, &json!({
            "ctx-size": "131072",
            "strata_kv": "q4_0",
            "reasoning-effort": "medium"
        })).expect("updated glimmer");
        assert_eq!(updated["max_context"], "131072");
        assert_eq!(updated["kv"], "q4_0");
        assert_eq!(updated["effort"], "medium");
        let raw_after: Value = serde_json::from_str(&fs::read_to_string(&tmp).unwrap()).unwrap();
        assert_eq!(raw_after["reasoning_effort"], "medium");
        let _ = fs::remove_file(&tmp);
    }

    #[test]
    fn updates_and_clears_file_roles_without_leaking_api_key() {
        let tmp = std::env::temp_dir().join("minus_test_file_roles_qwen.json");
        let sample = json!({
            "api_key": "sk-super-secret-do-not-leak",
            "model_name": "qwen4-35b-a3b",
            "arch": "qwen4-35b-a3b",
            "port": 18500,
            "args": [
                "--native", "C:\\models\\qwen\\old-shard1.gguf",
                "--ple-gguf", "C:\\models\\qwen\\old-shard2.gguf",
                "--max-context", "262144",
                "--kv", "int8"
            ],
            "args_written": [
                "--native", "C:\\models\\qwen\\old-shard1.gguf",
                "--ple-gguf", "C:\\models\\qwen\\old-shard2.gguf"
            ],
            "vision": { "mmproj": "C:\\models\\qwen\\old-mmproj.gguf" },
            "qwen4_mtp": "C:\\models\\qwen\\old-mtp.gguf",
            "qwen4_loop": "C:\\models\\qwen\\old-loop.gguf"
        });
        fs::write(&tmp, serde_json::to_string_pretty(&sample).unwrap()).unwrap();

        // 1. Güncelleme
        let updated = update_strata_native_config(&tmp, &json!({
            "file_roles": {
                "shard1": "C:\\models\\qwen\\new-shard1.gguf",
                "shard2": "C:\\models\\qwen\\new-shard2.gguf",
                "mmproj": "C:\\models\\qwen\\new-mmproj.gguf",
                "mtp": "C:\\models\\qwen\\new-mtp.gguf",
                "loop": "C:\\models\\qwen\\new-loop.gguf"
            }
        })).expect("file_roles update ok");
        assert!(updated.get("api_key").is_none());
        assert_eq!(updated["files"]["model"], "C:\\models\\qwen\\new-shard1.gguf");
        assert_eq!(updated["files"]["ple"], "C:\\models\\qwen\\new-shard2.gguf");
        assert_eq!(updated["files"]["mmproj"], "C:\\models\\qwen\\new-mmproj.gguf");
        assert_eq!(updated["files"]["mtp"], "C:\\models\\qwen\\new-mtp.gguf");
        assert_eq!(updated["files"]["loop"], "C:\\models\\qwen\\new-loop.gguf");

        // 2. Yıkıcı enjeksiyon testi: kontrol karakteri reddedilmeli ve dosya bozulmamalı
        let err = update_strata_native_config(&tmp, &json!({
            "file_roles": { "mmproj": "C:\\bad\0path.gguf" }
        }));
        assert!(err.is_err());

        // 3. Boş string ile opsiyonel yollar temizlenmeli, ama ana model (shard1) korunmalı
        let cleared = update_strata_native_config(&tmp, &json!({
            "file_roles": {
                "shard1": "",
                "shard2": "",
                "mmproj": "",
                "mtp": "",
                "loop": ""
            }
        })).expect("clear optional roles ok");
        assert_eq!(cleared["files"]["model"], "C:\\models\\qwen\\new-shard1.gguf");
        assert!(cleared["files"].get("ple").is_none());
        assert!(cleared["files"].get("mmproj").is_none());
        assert!(cleared["files"].get("mtp").is_none());
        assert!(cleared["files"].get("loop").is_none());

        let raw_after: Value = serde_json::from_str(&fs::read_to_string(&tmp).unwrap()).unwrap();
        assert_eq!(raw_after["api_key"], "sk-super-secret-do-not-leak");
        let _ = fs::remove_file(&tmp);
    }

    #[test]
    fn delete_strata_profile_enforces_sandbox_and_preserves_weights() {
        let base = std::env::temp_dir().join("minus_test_delete_profile_suite");
        let _ = fs::remove_dir_all(&base);
        let ni_dir = base.join("native-instances");
        let inst_dir = base.join("install");
        let outside_dir = base.join("outside");
        fs::create_dir_all(&ni_dir).unwrap();
        fs::create_dir_all(&inst_dir).unwrap();
        fs::create_dir_all(&outside_dir).unwrap();

        let valid_ni = ni_dir.join("qwen-test.json");
        let valid_inst = inst_dir.join("strata-glimmer-test.json");
        let bad_prefix_inst = inst_dir.join("other-settings.json");
        let weight_file = ni_dir.join("model.gguf");
        let outside_json = outside_dir.join("strata-secret.json");

        fs::write(&valid_ni, r#"{"model_name":"qwen"}"#).unwrap();
        fs::write(&valid_inst, r#"{"model_name":"glimmer"}"#).unwrap();
        fs::write(&bad_prefix_inst, r#"{"keep":true}"#).unwrap();
        fs::write(&weight_file, "FAKE_WEIGHT_BYTES").unwrap();
        fs::write(&outside_json, r#"{"outside":true}"#).unwrap();

        let roots = vec![
            (ni_dir.clone(), None),
            (inst_dir.clone(), Some("strata-")),
        ];

        // Yıkıcı negatif testler
        assert!(delete_strata_profile_in_dirs(Path::new(""), &roots).is_err());
        assert!(delete_strata_profile_in_dirs(&ni_dir, &roots).is_err());
        assert!(delete_strata_profile_in_dirs(&weight_file, &roots).is_err());
        assert!(delete_strata_profile_in_dirs(&outside_json, &roots).is_err());
        assert!(delete_strata_profile_in_dirs(&bad_prefix_inst, &roots).is_err());
        assert!(delete_strata_profile_in_dirs(&ni_dir.join("..\\outside\\strata-secret.json"), &roots).is_err());
        assert!(delete_strata_profile_in_dirs(&ni_dir.join("missing.json"), &roots).is_err());

        // Pozitif silme testleri
        let del1 = delete_strata_profile_in_dirs(&valid_ni, &roots).expect("delete native-instance");
        assert_eq!(del1["ok"], true);
        assert!(!valid_ni.exists());
        assert!(weight_file.exists(), "ağırlık dosyasına asla dokunulmamalı");

        let del2 = delete_strata_profile_in_dirs(&valid_inst, &roots).expect("delete strata-* install");
        assert_eq!(del2["ok"], true);
        assert!(!valid_inst.exists());
        assert!(bad_prefix_inst.exists());
        assert!(outside_json.exists());

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn ram_keep_sets_real_resident_budget_and_spec_pins_user_args_and_handles_bom() {
        assert_eq!(compute_resident_budget_gib(15.71, 0), None);
        assert_eq!(compute_resident_budget_gib(15.71, 2), Some(7));
        assert_eq!(compute_resident_budget_gib(15.71, 4), Some(5));
        assert_eq!(compute_resident_budget_gib(15.71, 5), Some(4));
        assert_eq!(compute_resident_budget_gib(15.71, 8), Some(2));
        assert_eq!(compute_resident_budget_gib(32.0, 4), None);

        let tmp = std::env::temp_dir().join("minus_test_ram_budget_bom.json");
        let sample = json!({
            "model_name": "qwen4-35b-a3b-gsq-rco-iq3_xxs-abliterated",
            "port": 18500,
            "drafting": "dflash2",
            "args": ["--max-context", "131072", "--kv", "int8", "--vision", "--spec", "3"],
            "args_written": ["--max-context", "131072", "--kv", "int8", "--vision", "--spec", "3"],
            "user_args": ["--vram-reserve-mib", "512"],
            "env": { "STRATA_RAM_KEEP_GIB": "2" }
        });
        // UTF-8 BOM ile yaz
        let with_bom = format!("\u{FEFF}{}", serde_json::to_string_pretty(&sample).unwrap());
        fs::write(&tmp, with_bom).unwrap();
        assert!(parse_strata_native_config_summary(&tmp).is_some(), "BOM'lu JSON okunabilmeli");

        // RAM Koruma=4, spec=8, vision=false, kv=k8v4 uygula
        update_strata_native_config(&tmp, &json!({
            "strata_ram_keep_gib": "4",
            "_test_total_ram_gib": 15.71,
            "strata_spec": "8",
            "strata_vision": false,
            "strata_kv": "k8v4",
            "strata_vram_reserve": "0"
        })).expect("update ok");

        let raw_after: Value = serde_json::from_str(&fs::read_to_string(&tmp).unwrap()).unwrap();
        assert_eq!(raw_after["env"]["STRATA_RAM_KEEP_GIB"], "4");
        assert_eq!(raw_after["ui_vision_enabled"], false);
        for k in ["args", "args_written", "user_args"] {
            let arr = raw_after[k].as_array().unwrap();
            assert_eq!(get_arg_val(arr, "--resident-budget-gib").as_deref(), Some("5"), "{k} must set --resident-budget-gib");
            assert_eq!(get_arg_val(arr, "--conversation-cache-min-free-mib").as_deref(), Some("4096"), "{k} must set --conversation-cache-min-free-mib");
            assert_eq!(get_arg_val(arr, "--ple-io").as_deref(), Some("direct"), "{k} must set --ple-io direct");
            assert_eq!(get_arg_val(arr, "--spec").as_deref(), Some("8"), "{k} must pin --spec 8");
        }
        assert!(!has_arg_flag(raw_after["args"].as_array().unwrap(), "--vision"));

        // RAM Koruma=0 yapılınca hem --resident-budget-gib hem --conversation-cache-min-free-mib temizlenmeli
        update_strata_native_config(&tmp, &json!({
            "strata_ram_keep_gib": "0",
            "_test_total_ram_gib": 15.71
        })).expect("clear ram keep ok");
        let raw_cleared: Value = serde_json::from_str(&fs::read_to_string(&tmp).unwrap()).unwrap();
        assert_eq!(get_arg_val(raw_cleared["args"].as_array().unwrap(), "--resident-budget-gib"), None);
        assert_eq!(get_arg_val(raw_cleared["user_args"].as_array().unwrap(), "--resident-budget-gib"), None);
        assert_eq!(get_arg_val(raw_cleared["args"].as_array().unwrap(), "--conversation-cache-min-free-mib"), None);
        assert_eq!(get_arg_val(raw_cleared["user_args"].as_array().unwrap(), "--conversation-cache-min-free-mib"), None);

        // --kv-resident 16384 -> motor alt sınırı 20480'e çekilmeli ve --kv-grow kapatılmalı
        update_strata_native_config(&tmp, &json!({
            "strata_kv_grow": true,
            "strata_kv_resident": "16384"
        })).expect("kv_resident clamp ok");
        let raw_kr: Value = serde_json::from_str(&fs::read_to_string(&tmp).unwrap()).unwrap();
        assert_eq!(get_arg_val(raw_kr["args"].as_array().unwrap(), "--kv-resident").as_deref(), Some("20480"));
        assert!(!has_arg_flag(raw_kr["args"].as_array().unwrap(), "--kv-grow"));

        // --kv-grow açılınca (kv_resident=0) --kv-resident kaldırılmalı
        update_strata_native_config(&tmp, &json!({
            "strata_kv_grow": true,
            "strata_kv_resident": "0"
        })).expect("kv_grow clears kv_resident ok");
        let raw_kg: Value = serde_json::from_str(&fs::read_to_string(&tmp).unwrap()).unwrap();
        assert!(has_arg_flag(raw_kg["args"].as_array().unwrap(), "--kv-grow"));
        assert_eq!(get_arg_val(raw_kg["args"].as_array().unwrap(), "--kv-resident"), None);

        let _ = fs::remove_file(&tmp);
    }

    #[test]
    fn resource_profile_normalizes_eco_to_work() {
        let tmp = std::env::temp_dir().join("minus_test_resource_profile_norm.json");
        let sample = json!({
            "model_name": "qwen4-35b-a3b",
            "port": 18500,
            "ui_resource_profile": "eco",
            "args": ["--max-context", "131072"],
            "args_written": ["--max-context", "131072"]
        });
        fs::write(&tmp, serde_json::to_string_pretty(&sample).unwrap()).unwrap();

        let parsed = parse_strata_native_config_summary(&tmp).expect("parsed");
        assert_eq!(parsed["resource_profile"], "work");

        let updated_eco = update_strata_native_config(&tmp, &json!({
            "strata_resource_profile": "eco"
        })).expect("update eco");
        assert_eq!(updated_eco["resource_profile"], "work");
        let raw_eco: Value = serde_json::from_str(&fs::read_to_string(&tmp).unwrap()).unwrap();
        assert_eq!(raw_eco["ui_resource_profile"], "work");

        let updated_perf = update_strata_native_config(&tmp, &json!({
            "strata_resource_profile": "performance"
        })).expect("update performance");
        assert_eq!(updated_perf["resource_profile"], "performance");
        let raw_perf: Value = serde_json::from_str(&fs::read_to_string(&tmp).unwrap()).unwrap();
        assert_eq!(raw_perf["ui_resource_profile"], "performance");

        assert_eq!(strata_creation_flags_for_profile("work"), 0x0800_4000);
        assert_eq!(strata_creation_flags_for_profile("eco"), 0x0800_4000);
        assert_eq!(strata_creation_flags_for_profile("performance"), 0x0800_0020);

        let _ = fs::remove_file(&tmp);
    }

    #[test]
    fn all_eight_general_settings_roundtrip_accurately() {
        let tmp = std::env::temp_dir().join("minus_test_all_eight_settings.json");
        let sample = json!({
            "model_name": "qwen4-35b-a3b-test",
            "port": 18500,
            "args": ["--max-context", "32768"],
            "args_written": ["--max-context", "32768"],
            "fit_max_tokens": true,
            "ui_resource_profile": "work",
            "thinking": "on",
            "effort": "high",
            "effort_position": "start",
            "anthropic_thinking": "model"
        });
        fs::write(&tmp, serde_json::to_string_pretty(&sample).unwrap()).unwrap();

        let updated = update_strata_native_config(&tmp, &json!({
            "ctx-size": "65536",
            "strata_fit_max_tokens": false,
            "strata_resource_profile": "performance",
            "reasoning-effort": "xhigh",
            "strata_reasoning_budget_tokens": "8192",
            "strata_effort_position": "end",
            "strata_anthropic_thinking": "on_request"
        })).expect("update all settings");

        assert_eq!(updated["max_context"], "65536");
        assert_eq!(updated["fit_max_tokens"], false);
        assert_eq!(updated["resource_profile"], "performance");
        assert_eq!(updated["effort"], "xhigh");
        assert_eq!(updated["thinking"], "on");
        assert_eq!(updated["reasoning_budget_tokens"], "8192");
        assert_eq!(updated["effort_position"], "end");
        assert_eq!(updated["anthropic_thinking"], "on_request");

        let raw: Value = serde_json::from_str(&fs::read_to_string(&tmp).unwrap()).unwrap();
        assert_eq!(get_arg_val(raw["args"].as_array().unwrap(), "--max-context").as_deref(), Some("65536"));
        assert_eq!(get_arg_val(raw["args_written"].as_array().unwrap(), "--max-context").as_deref(), Some("65536"));
        assert_eq!(raw["fit_max_tokens"], false);
        assert_eq!(raw["ui_resource_profile"], "performance");
        assert_eq!(raw["effort"], "xhigh");
        assert_eq!(raw["reasoning_budget_tokens"], 8192);
        assert_eq!(raw["effort_position"], "end");
        assert_eq!(raw["anthropic_thinking"], "on_request");

        let off_upd = update_strata_native_config(&tmp, &json!({
            "reasoning-effort": "off",
            "strata_reasoning_budget_tokens": "0"
        })).expect("update off");
        assert_eq!(off_upd["effort"], "off");
        assert_eq!(off_upd["thinking"], "off");
        assert_eq!(off_upd["reasoning_budget_tokens"], "0");
        let raw_off: Value = serde_json::from_str(&fs::read_to_string(&tmp).unwrap()).unwrap();
        assert!(raw_off.get("reasoning_budget_tokens").is_none());

        let _ = fs::remove_file(&tmp);
    }

    #[test]
    fn strata_op_guard_prevents_concurrent_update_and_sandbox_rejects_outside_json() {
        let g1 = StrataOpGuard::try_acquire().expect("ilk kilit alınmalı");
        assert!(
            StrataOpGuard::try_acquire().is_none(),
            "eşzamanlı 2. update/rollback reddedilmeli"
        );
        drop(g1);
        assert!(StrataOpGuard::try_acquire().is_some());

        let tmp = std::env::temp_dir().join(format!(
            "minus_strata_sb_{}_{}.json",
            std::process::id(),
            minus_core::now_ms()
        ));
        fs::write(&tmp, r#"{"model_name":"outside"}"#).unwrap();
        let res = update_strata_native_config_sandboxed(&tmp, &json!({"max_context": 8192}));
        assert!(res.is_err(), "izinli Strata profil dizini dışındaki JSON reddedilmeli");
        let _ = fs::remove_file(&tmp);
    }

    #[test]
    fn prunes_strata_versions_keeping_only_active_and_single_previous() {
        let root = std::env::temp_dir().join(format!("minus_strata_prune_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join(".updates")).unwrap();
        fs::create_dir_all(root.join("control").join("0.1.96")).unwrap();
        fs::create_dir_all(root.join("control").join("0.1.98")).unwrap();
        fs::create_dir_all(root.join("control").join("0.1.99")).unwrap();
        fs::write(root.join("control").join("active.json"), r#"{"folder":"0.1.99"}"#).unwrap();

        for v in ["0.1.91-windows-x86_64-cuda-cuda13", "0.1.94-windows-x86_64-cuda-cuda13", "0.1.97-windows-x86_64-cuda-cuda13"] {
            fs::create_dir_all(root.join("engine").join(v)).unwrap();
        }
        fs::write(
            root.join(".updates").join("state.json"),
            r#"{"control":{"previous":{"folder":"0.1.98"}},"engine":{"active":"0.1.97-windows-x86_64-cuda-cuda13","previous":"0.1.94-windows-x86_64-cuda-cuda13"}}"#,
        ).unwrap();

        for v in ["0.1.94-windows-x86_64-cuda-cuda13", "0.1.97-windows-x86_64-cuda-cuda13", "0.1.99-windows-x86_64-cuda-cuda13"] {
            fs::create_dir_all(root.join("shapes").join("dsv41").join("engine").join(v)).unwrap();
        }

        let removed = prune_old_strata_components(&root);
        assert_eq!(removed.len(), 3, "removed: {removed:?}");
        assert!(!root.join("control").join("0.1.96").exists());
        assert!(root.join("control").join("0.1.98").exists());
        assert!(root.join("control").join("0.1.99").exists());
        assert!(root.join("control").join("active.json").is_file());
        assert!(!root.join("engine").join("0.1.91-windows-x86_64-cuda-cuda13").exists());
        assert!(root.join("engine").join("0.1.94-windows-x86_64-cuda-cuda13").exists());
        assert!(root.join("engine").join("0.1.97-windows-x86_64-cuda-cuda13").exists());
        assert!(!root.join("shapes").join("dsv41").join("engine").join("0.1.94-windows-x86_64-cuda-cuda13").exists());
        assert!(root.join("shapes").join("dsv41").join("engine").join("0.1.97-windows-x86_64-cuda-cuda13").exists());
        assert!(root.join("shapes").join("dsv41").join("engine").join("0.1.99-windows-x86_64-cuda-cuda13").exists());

        // İkinci çağrıda hiçbir şey silinmemeli (yalnızca 2 sürüm kaldı)
        assert!(prune_old_strata_components(&root).is_empty());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn adopt_strata_model_profile_validates_port_and_sanitizes_args() {
        let tmp_dir = std::env::temp_dir().join(format!("minus_adopt_test_{}", std::process::id()));
        let _ = fs::create_dir_all(&tmp_dir);

        // Geçersiz portlar reddedilmeli
        let bad_port = adopt_strata_model_profile(&json!({
            "path": tmp_dir.to_string_lossy(),
            "port": 80
        }));
        assert_eq!(bad_port["ok"], json!(false));

        // Leading '-' ile argüman enjeksiyonu reddedilmeli
        let bad_flag = adopt_strata_model_profile(&json!({
            "path": "-evil-flag"
        }));
        assert_eq!(bad_flag["ok"], json!(false));

        // Kontrol karakteri içeren argüman reddedilmeli
        let bad_ctrl = sanitize_cli_arg("model\n--inject", "model");
        assert!(bad_ctrl.is_err());

        let _ = fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn canonicalize_script_in_dir_rejects_traversal_and_missing_files() {
        let dir = std::env::temp_dir().join(format!("minus_canon_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let ok_file = dir.join("strata.py");
        fs::write(&ok_file, "print('ok')").unwrap();
        assert!(canonicalize_script_in_dir(&dir, "strata.py").is_ok());
        assert!(canonicalize_script_in_dir(&dir, "../strata.py").is_err());
        assert!(canonicalize_script_in_dir(&dir, "missing.py").is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn read_api_key_handles_utf8_bom_and_resident_budget_caps_by_live_avail_ram() {
        let tmp = std::env::temp_dir().join(format!("minus_bom_apikey_{}.json", std::process::id()));
        let with_bom = format!("\u{FEFF}{}", json!({ "api_key": "sk-strata-bom-test" }));
        fs::write(&tmp, with_bom).unwrap();
        assert_eq!(read_api_key_from_file(&tmp).as_deref(), Some("sk-strata-bom-test"));
        let _ = fs::remove_file(&tmp);

        assert_eq!(compute_resident_budget_gib_with_avail(15.71, Some(4.0), 4), Some(3));
        assert_eq!(compute_resident_budget_gib_with_avail(15.71, Some(7.4), 4), Some(5));
        assert_eq!(compute_resident_budget_gib_with_avail(15.71, Some(2.2), 4), Some(2));
    }

    #[test]
    fn sync_strata_profile_vision_exe_rewrites_stale_and_missing_versions() {
        let root = std::env::temp_dir().join(format!("minus_sync_vis_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let comp = root.join("components");
        let q4_eng = comp.join("shapes").join("q4_lite").join("engine");
        let new_ver = q4_eng.join("0.1.99-windows-x86_64-cuda-cuda13");
        let old_ver = q4_eng.join("0.1.97-windows-x86_64-cuda-cuda13");
        fs::create_dir_all(&new_ver).unwrap();
        fs::create_dir_all(&old_ver).unwrap();
        fs::create_dir_all(comp.join("shapes").join("q4_lite").join(".updates")).unwrap();
        let new_vis = new_ver.join("strata-vision.exe");
        fs::write(&new_vis, b"exe").unwrap();
        fs::write(old_ver.join("strata-vision.exe"), b"old").unwrap();
        let state_txt = json!({"engine":{"unproven":{"folder":"0.1.99-windows-x86_64-cuda-cuda13","version":"0.1.99"},"proven_folder":"0.1.97-windows-x86_64-cuda-cuda13","previous":"0.1.97-windows-x86_64-cuda-cuda13"}}).to_string();
        fs::write(comp.join("shapes").join("q4_lite").join(".updates").join("state.json"), state_txt).unwrap();

        let prof_dir = root.join("profiles");
        fs::create_dir_all(&prof_dir).unwrap();
        let p1 = prof_dir.join("strata-test.json");
        let dead_exe = q4_eng.join("0.1.93-windows-x86_64-cuda-cuda13").join("strata-vision.exe");
        let with_bom = format!("\u{FEFF}{}", json!({ "model_name": "qwen4", "vision": { "exe": dead_exe.to_string_lossy() } }));
        fs::write(&p1, with_bom).unwrap();

        let synced = sync_strata_profile_vision_exe_in_dirs(&comp, &[(prof_dir.clone(), Some("strata-"))]);
        assert_eq!(synced.len(), 1);
        let after: Value = serde_json::from_str(&fs::read_to_string(&p1).unwrap()).unwrap();
        assert_eq!(after["vision"]["exe"].as_str(), Some(new_vis.to_string_lossy().as_ref()));
        assert!(sync_strata_profile_vision_exe_in_dirs(&comp, &[(prof_dir.clone(), Some("strata-"))]).is_empty());
        let _ = fs::remove_dir_all(&root);
    }
}

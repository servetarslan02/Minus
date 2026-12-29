pub mod process_guard;
pub mod supervisor;
pub use process_guard::{
    find_available_port, find_blocking_pid_windows, is_browser_restricted_port, PidLock,
    ProgressPhase, SelfKillGuard,
};
pub use supervisor::{assign_child_to_global_job, ManagedProcessInfo, ProcessSupervisor};

use std::{
    collections::{BTreeMap, HashMap},
    env,
    fs,
    net::TcpStream,
    path::{Component, Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        Mutex, OnceLock,
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

/// Tek merkezli yol yapısı.
/// Yeni `data\` ve `runtime\` klasörleri mevcutsa onları tercih eder;
/// henüz taşınmamışsa mevcut eski yollara otomatik düşer.
#[derive(Clone)]
pub struct AppPaths {
    pub root: PathBuf,
    pub data_dir: PathBuf,
    pub runtime_dir: PathBuf,
    pub docker_agent_exe: PathBuf,
    pub llama_server_exe: PathBuf,
    pub whisper_server_exe: PathBuf,
    pub audio_server_exe: PathBuf,
    pub cuda_lib_dir: PathBuf,
    pub slot_kv_dir: PathBuf,
    pub qwen_yaml: PathBuf,
    pub modeller_ini: PathBuf,
    pub kurallar_md: PathBuf,
    pub tarayici_json: PathBuf,
    pub baslat_ps1: PathBuf,
    pub session_db: PathBuf,
    pub web_metrics_json: PathBuf,
    pub arac_index_db: PathBuf,
    pub todos_json: PathBuf,
    pub web_todos_json: PathBuf,
    pub memory_db: PathBuf,
    pub skills_dir: PathBuf,
    pub notes_dir: PathBuf,
    pub hooks_dir: PathBuf,
    pub logs_dir: PathBuf,
    pub web_port: u16,
    pub agent_api_port: u16,
    pub llama_port: u16,
    pub strata_port: u16,
    pub strata_engine_port: u16,
    pub gemini_port: u16,
}

fn prefer_existing(primary: PathBuf, fallback: PathBuf) -> PathBuf {
    if primary.exists() {
        primary
    } else {
        fallback
    }
}

impl AppPaths {
    pub fn from_env() -> Self {
        let user_home = env::var("USERPROFILE")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\Users\serve"));

        let exe_dir = env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|x| x.to_path_buf()))
            .unwrap_or_else(|| env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));

        let env_root = env::var("MINUS_ROOT")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from);
        let default_minus_root = user_home.join("Minus");
        let root = if let Some(r) = env_root {
            r
        } else if exe_dir.join("modeller.ini").exists()
            || exe_dir.join("data").join("modeller.ini").exists()
        {
            exe_dir
        } else if exe_dir
            .parent()
            .map(|p| p.join("modeller.ini").exists() || p.join("data").join("modeller.ini").exists())
            .unwrap_or(false)
        {
            exe_dir.parent().unwrap_or(&exe_dir).to_path_buf()
        } else if default_minus_root.join("modeller.ini").exists()
            || default_minus_root.join("data").join("modeller.ini").exists()
        {
            default_minus_root
        } else {
            env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
        };

        let data_dir = root.join("data");
        let runtime_dir = root.join("runtime");
        let unsloth_dir = user_home.join(".unsloth");

        let unsloth_llama = unsloth_dir
            .join("llama.cpp")
            .join("build")
            .join("bin")
            .join("Release")
            .join("llama-server.exe");
        let llama_server_exe = env::var("MINUS_LLAMA_SERVER_EXE")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                prefer_existing(
                    unsloth_llama,
                    prefer_existing(
                        runtime_dir.join("llama-server.exe"),
                        root.join("llama-server.exe"),
                    ),
                )
            });
        let whisper_server_exe = prefer_existing(
            unsloth_dir
                .join("whisper.cpp")
                .join("build")
                .join("bin")
                .join("Release")
                .join("whisper-server.exe"),
            runtime_dir.join("whisper-server.exe"),
        );
        let audio_server_exe = prefer_existing(
            unsloth_dir.join("audio.cpp").join("audiocpp_server.exe"),
            runtime_dir.join("audiocpp_server.exe"),
        );
        let unsloth_cuda = unsloth_dir
            .join("studio")
            .join("unsloth_studio")
            .join("Lib")
            .join("site-packages")
            .join("torch")
            .join("lib");
        let cuda_lib_dir = prefer_existing(unsloth_cuda, runtime_dir.join("cuda"));
        let docker_agent_exe = env::var("MINUS_DOCKER_AGENT_EXE")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| user_home.join("Jarvis").join("program").join("docker-agent.exe"));
        let slot_kv_dir = prefer_existing(
            data_dir.join("veri").join("slot-kv"),
            root.join("veri").join("slot-kv"),
        );

        let session_db = env::var("JARVIS_WEB_SESSION_DB")
            .map(PathBuf::from)
            .unwrap_or_else(|_| {
                prefer_existing(
                    data_dir.join("sohbet").join("web-session.db"),
                    root.join("sohbet").join("web-session.db"),
                )
            });

        let web_port = env::var("JARVIS_WEB_PORT")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(8765);
        let agent_api_port = env::var("JARVIS_AGENT_API_PORT")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(18090);
        let llama_port = env::var("JARVIS_LLAMA_PORT")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(18081);
        let strata_port = env::var("JARVIS_STRATA_PORT")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(18500);
        let strata_engine_port = env::var("JARVIS_STRATA_ENGINE_PORT")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(18500);
        let gemini_port = env::var("JARVIS_GEMINI_PORT")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(18085);

        Self {
            docker_agent_exe,
            llama_server_exe,
            whisper_server_exe,
            audio_server_exe,
            cuda_lib_dir,
            slot_kv_dir,
            qwen_yaml: prefer_existing(data_dir.join("qwen4.yaml"), root.join("qwen4.yaml")),
            modeller_ini: prefer_existing(
                data_dir.join("modeller.ini"),
                root.join("modeller.ini"),
            ),
            kurallar_md: prefer_existing(data_dir.join("kurallar.md"), root.join("kurallar.md")),
            tarayici_json: prefer_existing(
                data_dir.join("tarayici-ayar.json"),
                root.join("tarayici-ayar.json"),
            ),
            baslat_ps1: root.join("baslat.ps1"),
            session_db,
            web_metrics_json: prefer_existing(
                data_dir.join("sohbet").join("web-metrics.json"),
                root.join("sohbet").join("web-metrics.json"),
            ),
            arac_index_db: prefer_existing(
                data_dir.join("veri").join("arac-index.db"),
                root.join("veri").join("arac-index.db"),
            ),
            todos_json: prefer_existing(
                data_dir.join("veri").join("todos.json"),
                root.join("veri").join("todos.json"),
            ),
            web_todos_json: prefer_existing(
                data_dir.join("veri").join("web-todos.json"),
                root.join("veri").join("web-todos.json"),
            ),
            memory_db: env::var("JARVIS_MEMORY_DB")
                .map(PathBuf::from)
                .unwrap_or_else(|_| {
                    prefer_existing(
                        data_dir.join("memory").join("minus-memory.db"),
                        root.join("memory").join("minus-memory.db"),
                    )
                }),
            skills_dir: prefer_existing(data_dir.join("beceriler"), root.join("beceriler")),
            notes_dir: prefer_existing(data_dir.join("notlar"), root.join("notlar")),
            hooks_dir: prefer_existing(
                root.join("hooks"),
                root.join("_arsiv").join("eski-sistem").join("hooks"),
            ),
            logs_dir: root.join("logs"),
            data_dir,
            runtime_dir,
            root,
            web_port,
            agent_api_port,
            llama_port,
            strata_port,
            strata_engine_port,
            gemini_port,
        }
    }

    pub fn agent_base(&self) -> String {
        format!("http://127.0.0.1:{}", self.agent_api_port)
    }

    pub fn llama_base(&self) -> String {
        format!("http://127.0.0.1:{}", self.llama_port)
    }

    pub fn strata_base(&self) -> String {
        format!("http://127.0.0.1:{}", self.strata_port)
    }
}

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn port_cache() -> &'static Mutex<HashMap<u16, (bool, Instant)>> {
    static CACHE: OnceLock<Mutex<HashMap<u16, (bool, Instant)>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::with_capacity(12)))
}

pub fn invalidate_port_cache(port: u16) {
    let mut guard = port_cache().lock().unwrap_or_else(|e| e.into_inner());
    guard.remove(&port);
}

pub fn port_open_uncached(port: u16) -> bool {
    let sa = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    let open = TcpStream::connect_timeout(&sa, Duration::from_millis(15)).is_ok();
    let mut guard = port_cache().lock().unwrap_or_else(|e| e.into_inner());
    guard.insert(port, (open, Instant::now()));
    open
}

pub fn port_open(port: u16) -> bool {
    let now = Instant::now();
    {
        let guard = port_cache().lock().unwrap_or_else(|e| e.into_inner());
        if let Some(&(open, ts)) = guard.get(&port)
            && now.duration_since(ts) < Duration::from_millis(400)
        {
            return open;
        }
    }
    port_open_uncached(port)
}

fn is_windows_reserved_device_name(component: &str) -> bool {
    let trimmed = component.trim_end_matches(['.', ' ']);
    let stem = trimmed.split('.').next().unwrap_or(trimmed);
    let upper = stem.to_ascii_uppercase();
    matches!(
        upper.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

pub fn safe_resolve_under(base: &Path, rel: &str) -> Option<PathBuf> {
    if rel.trim().is_empty() || rel.contains('\0') {
        return None;
    }
    let p = Path::new(rel);
    if p.is_absolute() {
        return None;
    }
    let mut out = base.to_path_buf();
    let mut pushed_normal = false;
    for c in p.components() {
        match c {
            Component::Normal(s) => {
                let seg = s.to_string_lossy();
                if seg.contains(':') || is_windows_reserved_device_name(&seg) {
                    return None;
                }
                out.push(s);
                pushed_normal = true;
            }
            Component::CurDir => {}
            _ => return None,
        }
    }
    if !pushed_normal {
        return None;
    }

    // Symlink / NTFS junction kaçış kontrolü (base diskte mevcutsa)
    if base.exists() {
        let canon_base = fs::canonicalize(base).ok()?;
        if out.exists() {
            let canon_out = fs::canonicalize(&out).ok()?;
            if !canon_out.starts_with(&canon_base) {
                return None;
            }
        } else {
            // Hedef henüz yok ama kırık bir symlink ise reddet
            if let Ok(meta) = fs::symlink_metadata(&out)
                && meta.file_type().is_symlink()
            {
                return None;
            }
            // Mevcut en derin atayı canonicalize edip base içinde kaldığını doğrula
            let mut ancestor = out.parent();
            while let Some(anc) = ancestor {
                if anc.exists() {
                    let canon_anc = fs::canonicalize(anc).ok()?;
                    if !canon_anc.starts_with(&canon_base) {
                        return None;
                    }
                    break;
                }
                if anc == base {
                    break;
                }
                ancestor = anc.parent();
            }
        }
    }
    Some(out)
}

pub fn parse_ini_sections(raw: &str) -> BTreeMap<String, BTreeMap<String, String>> {
    let mut sections: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    let mut cur = String::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
            continue;
        }
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            cur = trimmed[1..trimmed.len() - 1].trim().to_string();
            sections.entry(cur.clone()).or_default();
            continue;
        }
        if let Some((k, v)) = trimmed.split_once('=') {
            sections
                .entry(cur.clone())
                .or_default()
                .insert(k.trim().to_string(), v.trim().to_string());
        }
    }
    sections
}

fn sanitize_ini_token(s: &str) -> String {
    s.replace(['\r', '\n'], " ")
}

pub fn write_ini_sections(
    path: &Path,
    sections: &BTreeMap<String, BTreeMap<String, String>>,
) -> std::io::Result<()> {
    static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

    let mut out =
        String::from("; Minus model ayarlari (Rust Web Kontrol Merkezi).\nversion = 1\n\n");
    if let Some(star) = sections.get("*") {
        out.push_str("[*]\n");
        for (k, v) in star {
            out.push_str(&format!(
                "{} = {}\n",
                sanitize_ini_token(k),
                sanitize_ini_token(v)
            ));
        }
        out.push('\n');
    }
    for (sec, kv) in sections {
        if sec == "*" || sec.is_empty() {
            continue;
        }
        out.push_str(&format!("[{}]\n", sanitize_ini_token(sec)));
        for (k, v) in kv {
            out.push_str(&format!(
                "{} = {}\n",
                sanitize_ini_token(k),
                sanitize_ini_token(v)
            ));
        }
        out.push('\n');
    }
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = path.with_extension(format!(
        "ini.tmp.{}.{}.{}",
        std::process::id(),
        now_ms(),
        seq
    ));
    fs::write(&tmp, &out)?;
    match fs::rename(&tmp, path) {
        Ok(()) => Ok(()),
        Err(_) => {
            let _ = fs::remove_file(&tmp);
            fs::write(path, out)
        }
    }
}

/// `qwen4.yaml` içindeki `models:` bölümünde `active_model` için belirtilen alanı okur.
/// Tırnaklı model adlarını, farklı girintileri ve `strata-` ön ekini destekler.
/// Öncelik: tam ad eşleşmesi > `strata-` soyulmuş tam eşleşme > ön-ek eşleşmesi.
fn find_yaml_model_field(raw: &str, active_model: &str, field_prefix: &str) -> Option<String> {
    let stripped_active = active_model
        .strip_prefix("strata-")
        .unwrap_or(active_model)
        .to_ascii_lowercase();

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum MatchKind {
        None,
        Exact,
        StrippedExact,
        Prefix,
    }

    let mut exact_val: Option<String> = None;
    let mut stripped_exact_val: Option<String> = None;
    let mut prefix_val: Option<String> = None;

    let mut in_models = false;
    let mut model_indent: Option<usize> = None;
    let mut current_match = MatchKind::None;

    for line in raw.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        if indent == 0 {
            in_models = t == "models:";
            model_indent = None;
            current_match = MatchKind::None;
            continue;
        }
        if !in_models {
            continue;
        }
        let m_indent = *model_indent.get_or_insert(indent);
        if indent == m_indent && t.ends_with(':') {
            let name = t
                .trim_end_matches(':')
                .trim()
                .trim_matches('"')
                .trim_matches('\'');
            let name_low = name.to_ascii_lowercase();
            current_match = if name == active_model || name.eq_ignore_ascii_case(active_model) {
                MatchKind::Exact
            } else if !stripped_active.is_empty() && name_low == stripped_active {
                MatchKind::StrippedExact
            } else if !stripped_active.is_empty() && name_low.starts_with(&stripped_active) {
                MatchKind::Prefix
            } else {
                MatchKind::None
            };
            continue;
        }
        if indent > m_indent
            && current_match != MatchKind::None
            && let Some(rest) = t.strip_prefix(field_prefix)
        {
            let val = rest
                .split('#')
                .next()
                .unwrap_or(rest)
                .trim()
                .trim_matches('"')
                .trim_matches('\'')
                .to_string();
            if val.is_empty() {
                continue;
            }
            match current_match {
                MatchKind::Exact => {
                    exact_val = Some(val);
                    break;
                }
                MatchKind::StrippedExact if stripped_exact_val.is_none() => {
                    stripped_exact_val = Some(val);
                }
                MatchKind::Prefix if prefix_val.is_none() => {
                    prefix_val = Some(val);
                }
                _ => {}
            }
        }
    }
    exact_val.or(stripped_exact_val).or(prefix_val)
}

pub fn read_active_model_from_yaml(path: &Path) -> (String, String, u64) {
    let Ok(raw) = fs::read_to_string(path) else {
        return (
            "qwen4-35b-a3b-gsq-rco-iq3_xxs-abliterated".into(),
            "jarvis".into(),
            262144,
        );
    };
    let mut active_model = String::new();
    let mut in_agents = false;
    let mut in_first_agent = false;
    let mut agent_indent: Option<usize> = None;
    let mut agent_name = "jarvis".to_string();
    for line in raw.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        if indent == 0 {
            in_agents = t == "agents:";
            in_first_agent = false;
            agent_indent = None;
            continue;
        }
        if !in_agents {
            continue;
        }
        let a_indent = *agent_indent.get_or_insert(indent);
        if indent == a_indent && t.ends_with(':') {
            agent_name = t
                .trim_end_matches(':')
                .trim()
                .trim_matches('"')
                .trim_matches('\'')
                .to_string();
            in_first_agent = true;
            continue;
        }
        if in_first_agent
            && indent > a_indent
            && let Some(rest) = t.strip_prefix("model:")
        {
            let val = rest.split('#').next().unwrap_or(rest);
            active_model = val.trim().trim_matches('"').trim_matches('\'').to_string();
            break;
        }
    }
    if active_model.is_empty() {
        active_model = "qwen4-35b-a3b-gsq-rco-iq3_xxs-abliterated".to_string();
    }

    let yaml_ctx = find_yaml_model_field(&raw, &active_model, "context_size:")
        .and_then(|v| v.parse::<u64>().ok());

    let ctx_size = if let Some(v) = yaml_ctx {
        v
    } else if let Ok(ini_raw) = fs::read_to_string(
        path.parent()
            .unwrap_or(Path::new("."))
            .join("modeller.ini"),
    ) {
        let secs = parse_ini_sections(&ini_raw);
        secs.get(&active_model)
            .and_then(|s| s.get("ctx-size"))
            .or_else(|| secs.get("*").and_then(|s| s.get("ctx-size")))
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(262144)
    } else {
        262144
    };
    (active_model, agent_name, ctx_size)
}

/// Aktif modelin `qwen4.yaml` içindeki `compaction_threshold` değerini yüzde (50..=98) olarak okur.
/// `0.95` gibi ondalık değerleri `95`'e çevirir; `strata-` ön ekli model adlarını da eşleştirir; bulunamazsa `95` döner.
pub fn read_compaction_threshold_from_yaml(path: &Path, active_model: &str) -> u64 {
    let Ok(raw) = fs::read_to_string(path) else {
        return 95;
    };
    find_yaml_model_field(&raw, active_model, "compaction_threshold:")
        .and_then(|val| val.parse::<f64>().ok())
        .filter(|f| f.is_finite() && *f > 0.0)
        .map(|f| {
            if f <= 1.0 {
                (f * 100.0).round() as u64
            } else {
                f.round() as u64
            }
            .clamp(50, 98)
        })
        .unwrap_or(95)
}

/// Aktif modelin `qwen4.yaml` içindeki `max_tokens` üst sınırını okur (`strata-` ön eki destekli).
pub fn read_max_tokens_from_yaml(path: &Path, active_model: &str) -> Option<u64> {
    let raw = fs::read_to_string(path).ok()?;
    find_yaml_model_field(&raw, active_model, "max_tokens:")
        .and_then(|val| val.parse::<u64>().ok())
        .filter(|&v| v > 0)
}

/// Aktif modelin `qwen4.yaml` içindeki `reasoning_effort` değerini okur (`strata-` ön eki destekli).
pub fn read_reasoning_effort_from_yaml(path: &Path, active_model: &str) -> Option<String> {
    let raw = fs::read_to_string(path).ok()?;
    let val = find_yaml_model_field(&raw, active_model, "reasoning_effort:")?.to_ascii_lowercase();
    match val.as_str() {
        "off" | "none" => Some("off".to_string()),
        "low" | "medium" | "high" | "xhigh" => Some(val),
        _ => None,
    }
}

/// Geçici test scriptleri, ekler ve ara dosyalar için `%TEMP%\minus` dizini.
pub fn jarvis_temp_dir() -> PathBuf {
    let dir = env::temp_dir().join("minus");
    let _ = fs::create_dir_all(&dir);
    dir
}

/// Geçici ekran görüntüleri için `%TEMP%\minus\screenshots` dizini.
pub fn jarvis_screenshots_temp_dir() -> PathBuf {
    let dir = jarvis_temp_dir().join("screenshots");
    let _ = fs::create_dir_all(&dir);
    dir
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_resolve_under_blocks_traversal_and_absolute_paths() {
        let base = Path::new(r"C:\tmp\jarvis_base");
        assert!(safe_resolve_under(base, "../secret.txt").is_none());
        assert!(safe_resolve_under(base, "sub/../../secret.txt").is_none());
        assert!(safe_resolve_under(base, "/etc/passwd").is_none());
        assert!(safe_resolve_under(base, r"C:\Windows\System32").is_none());
        assert!(safe_resolve_under(base, "C:relative_drive.txt").is_none());
        let ok = safe_resolve_under(base, "notlar/plan.md").expect("geçerli yol kabul edilmeli");
        assert_eq!(ok, base.join("notlar").join("plan.md"));
        // P0-1 regresyon: boş, '.', NUL, NTFS ADS ':' ve ayrılmış Windows cihaz adları engellenmeli
        assert!(safe_resolve_under(base, "").is_none());
        assert!(safe_resolve_under(base, "   ").is_none());
        assert!(safe_resolve_under(base, ".").is_none());
        assert!(safe_resolve_under(base, "not.md:gizli").is_none());
        assert!(safe_resolve_under(base, "CON").is_none());
        assert!(safe_resolve_under(base, "sub/nul.txt").is_none());
        assert!(safe_resolve_under(base, "a\0b.txt").is_none());
    }

    #[test]
    fn write_ini_sections_sanitizes_newlines() {
        let tmp = env::temp_dir().join(format!("jarvis_ini_san_{}.ini", std::process::id()));
        let _ = fs::remove_file(&tmp);
        let mut secs: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
        let mut m = BTreeMap::new();
        m.insert("model".into(), "good.gguf\n[injected]\nevil = 1".into());
        secs.insert("demo".into(), m);
        write_ini_sections(&tmp, &secs).expect("INI yazılamadı");
        let parsed = parse_ini_sections(&fs::read_to_string(&tmp).unwrap());
        assert!(!parsed.contains_key("injected"), "INI satır sonu enjeksiyonu engellenmeli");
        let _ = fs::remove_file(&tmp);
    }

    #[test]
    fn yaml_parser_handles_quoted_keys_and_strata_prefix_precedence() {
        let dir = env::temp_dir().join(format!("jarvis_yaml_prec_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let yaml_path = dir.join("qwen4.yaml");
        fs::write(
            &yaml_path,
            "models:\n    \"qwen4-foo-bar\":\n        max_tokens: 1111\n    \"qwen4-foo\":\n        max_tokens: 8192\nagents:\n    jarvis:\n        model: strata-qwen4-foo\n",
        )
        .unwrap();
        assert_eq!(
            read_max_tokens_from_yaml(&yaml_path, "strata-qwen4-foo"),
            Some(8192)
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn write_and_parse_ini_sections_round_trip() {
        let tmp = env::temp_dir().join(format!("jarvis_ini_rt_{}.ini", std::process::id()));
        let _ = fs::remove_file(&tmp);
        let mut secs: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
        let mut star = BTreeMap::new();
        star.insert("ctx-size".into(), "160144".into());
        star.insert("temp".into(), "0.8".into());
        secs.insert("*".into(), star);
        let mut model = BTreeMap::new();
        model.insert("model".into(), "test.gguf".into());
        secs.insert("qwen4-test".into(), model);

        write_ini_sections(&tmp, &secs).expect("INI yazılamadı");
        let parsed = parse_ini_sections(&fs::read_to_string(&tmp).unwrap());
        assert_eq!(parsed["*"]["ctx-size"], "160144");
        assert_eq!(parsed["qwen4-test"]["model"], "test.gguf");
        let _ = fs::remove_file(&tmp);
    }

    #[test]
    fn read_active_model_from_yaml_handles_inline_comments() {
        let dir = env::temp_dir().join(format!("jarvis_yaml_cfg_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let yaml_path = dir.join("qwen4.yaml");
        fs::write(
            &yaml_path,
            "models:\n  demo-model:\n    compaction_threshold: 0.85 # %85\n    provider_opts:\n      context_size: 131072 # 128K\nagents:\n  jarvis:\n    model: demo-model # aktif\n",
        )
        .unwrap();
        let (model, agent, ctx) = read_active_model_from_yaml(&yaml_path);
        assert_eq!(model, "demo-model");
        assert_eq!(agent, "jarvis");
        assert_eq!(ctx, 131072);
        assert_eq!(read_compaction_threshold_from_yaml(&yaml_path, "demo-model"), 85);
        assert_eq!(read_compaction_threshold_from_yaml(&yaml_path, "other-model"), 95);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn read_compaction_and_max_tokens_support_strata_prefix() {
        let dir = env::temp_dir().join(format!("jarvis_yaml_strata_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let yaml_path = dir.join("qwen4.yaml");
        fs::write(
            &yaml_path,
            "models:\n  qwen4-35b-a3b-gsq:\n    max_tokens: 12288\n    compaction_threshold: 0.92\nagents:\n  jarvis:\n    model: strata-qwen4-35b-a3b-gsq\n",
        )
        .unwrap();
        assert_eq!(
            read_compaction_threshold_from_yaml(&yaml_path, "strata-qwen4-35b-a3b-gsq"),
            92
        );
        assert_eq!(
            read_max_tokens_from_yaml(&yaml_path, "strata-qwen4-35b-a3b-gsq"),
            Some(12288)
        );
        assert_eq!(
            read_max_tokens_from_yaml(&yaml_path, "qwen4-35b-a3b-gsq"),
            Some(12288)
        );
        assert_eq!(read_max_tokens_from_yaml(&yaml_path, "unknown-model"), None);

        fs::write(
            &yaml_path,
            "models:\n  qwen4-35b-a3b-gsq:\n    max_tokens: 16384\n    provider_opts:\n      extra_body:\n        chat_template_kwargs:\n          enable_thinking: false\n          reasoning_effort: off\nagents:\n  jarvis:\n    model: strata-qwen4-35b-a3b-gsq\n",
        )
        .unwrap();
        assert_eq!(
            read_reasoning_effort_from_yaml(&yaml_path, "strata-qwen4-35b-a3b-gsq").as_deref(),
            Some("off")
        );
        assert_eq!(
            read_reasoning_effort_from_yaml(&yaml_path, "unknown-model"),
            None
        );
        let _ = fs::remove_dir_all(&dir);
    }
}

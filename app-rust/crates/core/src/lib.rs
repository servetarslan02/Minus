pub mod process_guard;
pub mod supervisor;
pub use process_guard::{
    find_available_port, find_blocking_pid_windows, is_browser_restricted_port, PidLock,
    ProgressPhase, SelfKillGuard,
};
pub use supervisor::{ManagedProcessInfo, ProcessSupervisor};

use std::{
    collections::BTreeMap,
    env,
    fs,
    net::TcpStream,
    path::{Component, Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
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
        let exe_dir = env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|x| x.to_path_buf()))
            .unwrap_or_else(|| env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
        let root = if exe_dir.join("modeller.ini").exists()
            || exe_dir.join("data").join("modeller.ini").exists()
        {
            exe_dir
        } else if exe_dir
            .parent()
            .map(|p| p.join("modeller.ini").exists() || p.join("data").join("modeller.ini").exists())
            .unwrap_or(false)
        {
            exe_dir.parent().unwrap_or(&exe_dir).to_path_buf()
        } else if Path::new(r"C:\Users\serve\Minus\modeller.ini").exists()
            || Path::new(r"C:\Users\serve\Minus\data\modeller.ini").exists()
        {
            PathBuf::from(r"C:\Users\serve\Minus")
        } else {
            env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
        };

        let data_dir = root.join("data");
        let runtime_dir = root.join("runtime");

        let unsloth_llama =
            PathBuf::from(r"C:\Users\serve\.unsloth\llama.cpp\build\bin\Release\llama-server.exe");
        let llama_server_exe = prefer_existing(
            unsloth_llama,
            prefer_existing(
                runtime_dir.join("llama-server.exe"),
                root.join("llama-server.exe"),
            ),
        );
        let whisper_server_exe = prefer_existing(
            PathBuf::from(r"C:\Users\serve\.unsloth\whisper.cpp\build\bin\Release\whisper-server.exe"),
            runtime_dir.join("whisper-server.exe"),
        );
        let audio_server_exe = prefer_existing(
            PathBuf::from(r"C:\Users\serve\.unsloth\audio.cpp\audiocpp_server.exe"),
            runtime_dir.join("audiocpp_server.exe"),
        );
        let unsloth_cuda = PathBuf::from(
            r"C:\Users\serve\.unsloth\studio\unsloth_studio\Lib\site-packages\torch\lib",
        );
        let cuda_lib_dir = prefer_existing(unsloth_cuda, runtime_dir.join("cuda"));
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
            docker_agent_exe: PathBuf::from(r"C:\Users\serve\Jarvis\program\docker-agent.exe"),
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

pub fn port_open(port: u16) -> bool {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    use std::time::Instant;

    static CACHE: OnceLock<Mutex<HashMap<u16, (bool, Instant)>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::with_capacity(12)));
    let now = Instant::now();
    if let Ok(guard) = cache.lock() {
        if let Some(&(open, ts)) = guard.get(&port) {
            if now.duration_since(ts) < Duration::from_millis(400) {
                return open;
            }
        }
    }
    let sa = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    let open = TcpStream::connect_timeout(&sa, Duration::from_millis(15)).is_ok();
    if let Ok(mut guard) = cache.lock() {
        guard.insert(port, (open, Instant::now()));
    }
    open
}

pub fn safe_resolve_under(base: &Path, rel: &str) -> Option<PathBuf> {
    let p = Path::new(rel);
    if p.is_absolute() {
        return None;
    }
    let mut out = base.to_path_buf();
    for c in p.components() {
        match c {
            Component::Normal(s) => out.push(s),
            Component::CurDir => {}
            _ => return None,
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

pub fn write_ini_sections(
    path: &Path,
    sections: &BTreeMap<String, BTreeMap<String, String>>,
) -> std::io::Result<()> {
    let mut out =
        String::from("; Minus model ayarlari (Rust Web Kontrol Merkezi).\nversion = 1\n\n");
    if let Some(star) = sections.get("*") {
        out.push_str("[*]\n");
        for (k, v) in star {
            out.push_str(&format!("{k} = {v}\n"));
        }
        out.push('\n');
    }
    for (sec, kv) in sections {
        if sec == "*" || sec.is_empty() {
            continue;
        }
        out.push_str(&format!("[{sec}]\n"));
        for (k, v) in kv {
            out.push_str(&format!("{k} = {v}\n"));
        }
        out.push('\n');
    }
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let tmp = path.with_extension(format!("ini.tmp.{}.{}", std::process::id(), now_ms()));
    fs::write(&tmp, &out)?;
    match fs::rename(&tmp, path) {
        Ok(()) => Ok(()),
        Err(_) => {
            let _ = fs::remove_file(&tmp);
            fs::write(path, out)
        }
    }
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
            continue;
        }
        if in_agents && indent == 2 && t.ends_with(':') {
            agent_name = t.trim_end_matches(':').to_string();
            in_first_agent = true;
            continue;
        }
        if in_agents && in_first_agent && indent >= 4 {
            if let Some(rest) = t.strip_prefix("model:") {
                let val = rest.split('#').next().unwrap_or(rest);
                active_model = val.trim().trim_matches('"').trim_matches('\'').to_string();
                break;
            }
        }
    }
    if active_model.is_empty() {
        active_model = "qwen4-35b-a3b-gsq-rco-iq3_xxs-abliterated".to_string();
    }

    // Önce aktif modelin qwen4.yaml içindeki context_size değerini oku (Strata için 262144)
    let stripped_active = active_model
        .strip_prefix("strata-")
        .unwrap_or(&active_model)
        .to_ascii_lowercase();
    let mut yaml_ctx: Option<u64> = None;
    let mut yaml_ctx_fuzzy: Option<u64> = None;
    let mut in_models = false;
    let mut in_exact_model = false;
    let mut in_fuzzy_model = false;
    for line in raw.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        if indent == 0 {
            in_models = t == "models:";
            in_exact_model = false;
            in_fuzzy_model = false;
            continue;
        }
        if in_models && indent == 2 && t.ends_with(':') {
            let name = t.trim_end_matches(':').trim();
            in_exact_model = name == active_model;
            let name_low = name.to_ascii_lowercase();
            in_fuzzy_model = !in_exact_model
                && !stripped_active.is_empty()
                && (name_low == stripped_active || name_low.starts_with(&stripped_active));
            continue;
        }
        if in_models && (in_exact_model || in_fuzzy_model) && indent >= 4 {
            if let Some(rest) = t.strip_prefix("context_size:") {
                let val = rest.split('#').next().unwrap_or(rest);
                if let Ok(v) = val.trim().parse::<u64>() {
                    if in_exact_model {
                        yaml_ctx = Some(v);
                        break;
                    } else if yaml_ctx_fuzzy.is_none() {
                        yaml_ctx_fuzzy = Some(v);
                    }
                }
            }
        }
    }
    let yaml_ctx = yaml_ctx.or(yaml_ctx_fuzzy);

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
/// `0.95` gibi ondalık değerleri `95`'e çevirir; bulunamazsa `95` döner.
pub fn read_compaction_threshold_from_yaml(path: &Path, active_model: &str) -> u64 {
    let Ok(raw) = fs::read_to_string(path) else {
        return 95;
    };
    let mut in_models = false;
    let mut in_target_model = false;
    for line in raw.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        if indent == 0 {
            in_models = t == "models:";
            in_target_model = false;
            continue;
        }
        if in_models && indent == 2 && t.ends_with(':') {
            let name = t.trim_end_matches(':').trim();
            in_target_model = name == active_model;
            continue;
        }
        if in_models && in_target_model && indent >= 4 {
            if let Some(rest) = t.strip_prefix("compaction_threshold:") {
                let val = rest.split('#').next().unwrap_or(rest).trim().trim_matches('"').trim_matches('\'');
                if let Ok(f) = val.parse::<f64>() {
                    if f.is_finite() && f > 0.0 {
                        let pct = if f <= 1.0 {
                            (f * 100.0).round() as u64
                        } else {
                            f.round() as u64
                        };
                        return pct.clamp(50, 98);
                    }
                }
            }
        }
    }
    95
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
}

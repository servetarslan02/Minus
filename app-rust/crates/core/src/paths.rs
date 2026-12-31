//! Minus'un klasörleri, dosyaları ve portları. Her şey tek kökten türer.

use std::{
    env,
    path::{Path, PathBuf},
};

#[derive(Clone)]
pub struct AppPaths {
    pub root: PathBuf,
    pub data_dir: PathBuf,
    pub runtime_dir: PathBuf,
    pub logs_dir: PathBuf,
    pub llama_server_exe: PathBuf,
    pub whisper_server_exe: PathBuf,
    pub audio_server_exe: PathBuf,
    pub cuda_lib_dir: PathBuf,
    pub slot_kv_dir: PathBuf,
    pub qwen_yaml: PathBuf,
    pub modeller_ini: PathBuf,
    pub kurallar_md: PathBuf,
    pub tarayici_json: PathBuf,
    pub session_db: PathBuf,
    pub web_metrics_json: PathBuf,
    pub arac_index_db: PathBuf,
    pub todos_json: PathBuf,
    pub web_todos_json: PathBuf,
    pub memory_db: PathBuf,
    pub skills_dir: PathBuf,
    pub notes_dir: PathBuf,
    /// Strata'nın yerel model tanımları (`~/.strata/data/native-instances`).
    pub strata_instances_dir: PathBuf,
    pub web_port: u16,
    pub llama_port: u16,
    pub strata_port: u16,
}

fn parse_non_empty_path(raw: &str) -> Option<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(PathBuf::from(trimmed))
    }
}

fn env_path(key: &str) -> Option<PathBuf> {
    env::var(key).ok().and_then(|s| parse_non_empty_path(&s))
}

fn resolve_user_home_from(
    userprofile: Option<&str>,
    home: Option<&str>,
    homedrive: Option<&str>,
    homepath: Option<&str>,
    cwd: Option<PathBuf>,
) -> PathBuf {
    if let Some(p) = userprofile.and_then(parse_non_empty_path) {
        return p;
    }
    if let Some(p) = home.and_then(parse_non_empty_path) {
        return p;
    }
    if let (Some(drive), Some(path)) = (homedrive, homepath) {
        let combined = format!("{}{}", drive.trim(), path.trim());
        if let Some(p) = parse_non_empty_path(&combined) {
            return p;
        }
    }
    cwd.unwrap_or_else(|| PathBuf::from("."))
}

fn resolve_user_home() -> PathBuf {
    resolve_user_home_from(
        env::var("USERPROFILE").ok().as_deref(),
        env::var("HOME").ok().as_deref(),
        env::var("HOMEDRIVE").ok().as_deref(),
        env::var("HOMEPATH").ok().as_deref(),
        env::current_dir().ok(),
    )
}

/// Kök: `MINUS_ROOT`, yoksa ayarları yanında taşıyan exe klasörü veya onun üstü, yoksa `~/Minus`.
fn resolve_root(from_env: Option<PathBuf>, exe_dir: Option<&Path>, user_home: &Path, cwd: PathBuf) -> PathBuf {
    if let Some(root) = from_env {
        return root;
    }
    let has_config = |dir: &&Path| dir.join("data").join("modeller.ini").is_file();
    let home = user_home.join("Minus");
    exe_dir
        .into_iter()
        .chain(exe_dir.and_then(Path::parent))
        .chain([home.as_path()])
        .find(has_config)
        .map(Path::to_path_buf)
        // Hiç ayar yoksa ilk kurulumdur: her şey exe'nin yanında oluşur.
        .or_else(|| exe_dir.map(Path::to_path_buf))
        .unwrap_or(cwd)
}

impl AppPaths {
    pub fn from_env() -> Self {
        let user_home = resolve_user_home();
        let exe = env::current_exe().ok();
        let root = resolve_root(
            env_path("MINUS_ROOT"),
            exe.as_deref().and_then(Path::parent),
            &user_home,
            env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
        );
        Self::at(root, &user_home)
    }

    fn at(root: PathBuf, user_home: &Path) -> Self {
        let data = root.join("data");
        let runtime = root.join("runtime");
        let chat = data.join("sohbet");
        let store = data.join("veri");
        let unsloth = user_home.join(".unsloth");
        // Motorlar çoğunlukla Unsloth ile kurulur; Minus'un kendi `runtime` klasörü yedektir.
        let engine = |installed: &str, bundled: &str| {
            let installed = unsloth.join(installed);
            if installed.exists() { installed } else { runtime.join(bundled) }
        };
        Self {
            llama_server_exe: env_path("MINUS_LLAMA_SERVER_EXE")
                .unwrap_or_else(|| engine(r"llama.cpp\build\bin\Release\llama-server.exe", "llama-server.exe")),
            whisper_server_exe: engine(
                r"whisper.cpp\build\bin\Release\whisper-server.exe",
                "whisper-server.exe",
            ),
            audio_server_exe: engine(r"audio.cpp\audiocpp_server.exe", "audiocpp_server.exe"),
            cuda_lib_dir: engine(r"studio\unsloth_studio\Lib\site-packages\torch\lib", "cuda"),
            slot_kv_dir: store.join("slot-kv"),
            qwen_yaml: data.join("qwen4.yaml"),
            modeller_ini: data.join("modeller.ini"),
            kurallar_md: data.join("kurallar.md"),
            tarayici_json: data.join("tarayici-ayar.json"),
            session_db: env_path("MINUS_WEB_SESSION_DB").unwrap_or_else(|| chat.join("web-session.db")),
            web_metrics_json: chat.join("web-metrics.json"),
            arac_index_db: store.join("arac-index.db"),
            todos_json: store.join("todos.json"),
            web_todos_json: store.join("web-todos.json"),
            memory_db: env_path("MINUS_MEMORY_DB")
                .unwrap_or_else(|| data.join("memory").join("minus-memory.db")),
            skills_dir: data.join("beceriler"),
            notes_dir: data.join("notlar"),
            strata_instances_dir: user_home.join(r".strata\data\native-instances"),
            logs_dir: root.join("logs"),
            web_port: crate::web_port(),
            llama_port: crate::llama_port(),
            strata_port: crate::strata_port(),
            data_dir: data,
            runtime_dir: runtime,
            root,
        }
    }

    pub fn llama_base(&self) -> String {
        format!("http://127.0.0.1:{}", self.llama_port)
    }

    pub fn strata_base(&self) -> String {
        format!("http://127.0.0.1:{}", self.strata_port)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn home_never_falls_back_to_a_fixed_path() {
        assert_eq!(parse_non_empty_path("   \t\n  "), None);
        let home = |profile, home, drive, path, cwd: Option<&str>| {
            resolve_user_home_from(profile, home, drive, path, cwd.map(PathBuf::from))
        };
        assert_eq!(home(Some(""), Some("/home/alice"), None, None, None), Path::new("/home/alice"));
        assert_eq!(home(None, Some("  "), Some("D:"), Some(r"\Users\bob"), None), Path::new(r"D:\Users\bob"));
        assert_eq!(home(None, None, None, None, Some(r"E:\work")), Path::new(r"E:\work"));
        assert_eq!(home(None, None, None, None, None), Path::new("."));
    }

    #[test]
    fn root_is_where_the_config_lives_and_new_files_stay_under_data() {
        let base = env::temp_dir().join(format!("minus-root-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let (app, home) = (base.join("app"), base.join("home"));
        let exe_dir = app.join("bin");
        fs::create_dir_all(&exe_dir).unwrap();
        let find = |env| resolve_root(env, Some(&exe_dir), &home, base.clone());
        assert_eq!(find(None), exe_dir, "ilk kurulum exe'nin yanına yapılır");
        let configure = |dir: &Path| {
            fs::create_dir_all(dir.join("data")).unwrap();
            fs::write(dir.join("data").join("modeller.ini"), "").unwrap();
        };
        configure(&home.join("Minus"));
        assert_eq!(find(None), home.join("Minus"));
        configure(&app);
        assert_eq!(find(None), app);
        assert_eq!(find(Some(base.join("secili"))), base.join("secili"));

        let paths = AppPaths::at(app.clone(), &home);
        for file in [&paths.qwen_yaml, &paths.todos_json, &paths.skills_dir, &paths.arac_index_db] {
            assert!(file.starts_with(app.join("data")), "{}", file.display());
        }
        let _ = fs::remove_dir_all(&base);
    }
}

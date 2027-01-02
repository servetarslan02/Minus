//! MCP sunucu sürecini güvenli ortamla başlatır ve kapatır.

use minus_core::Locked as _;
use super::*;

/// MCP süreçlerine geçen değişkenler: resmî MCP SDK'larının Windows listesi ve `%ProgramData%` gibi
/// sistem yolları. Bunlar eksikken Windows bileşenleri çalışma klasöründe `%SystemDrive%` klasörü açar.
pub(super) const MCP_ENV_ALLOWLIST: &[&str] = &[
    "ALLUSERSPROFILE",
    "APPDATA",
    "CommonProgramFiles",
    "CommonProgramFiles(x86)",
    "ComSpec",
    "HOME",
    "HOMEDRIVE",
    "HOMEPATH",
    "LANG",
    "LC_ALL",
    "LOCALAPPDATA",
    "NODE_ENV",
    "NUMBER_OF_PROCESSORS",
    "OS",
    "PATH",
    "PATHEXT",
    "PROCESSOR_ARCHITECTURE",
    "ProgramData",
    "ProgramFiles",
    "ProgramFiles(x86)",
    "PUBLIC",
    "SystemDrive",
    "SystemRoot",
    "TEMP",
    "TMP",
    "USERNAME",
    "USERPROFILE",
    "windir",
];

pub(super) fn is_sensitive_env_key(key: &str) -> bool {
    let key = key.to_ascii_uppercase();
    ["API_KEY", "APIKEY", "SECRET", "TOKEN", "PASSWORD", "PASSWD", "PRIVATE_KEY", "AUTH_KEY", "BEARER", "CREDENTIAL"].iter().any(|word| key.contains(word))
}

pub(super) fn is_allowlisted_env_key(key: &str) -> bool {
    !is_sensitive_env_key(key) && MCP_ENV_ALLOWLIST.iter().any(|allowed| key.eq_ignore_ascii_case(allowed))
}

/// `npx`, `uvx` gibi uzantısız adları PATH içinde bulur. `CreateProcess` yalnızca `.exe` dener; oysa `npx` Windows'ta
/// `npx.cmd`'dir ve MCP belgelerindeki örneklerin çoğu böyledir.
pub(super) fn resolve_program(program: &str, path: &str, extensions: &str) -> PathBuf {
    let given = Path::new(program);
    let candidates = |base: PathBuf| {
        let has_extension = given.extension().is_some_and(|e| extensions.split(';').any(|x| x.trim_start_matches('.').eq_ignore_ascii_case(&e.to_string_lossy())));
        let mut all: Vec<PathBuf> = if has_extension { vec![base.clone()] } else { Vec::new() };
        all.extend(extensions.split(';').filter(|e| !e.is_empty()).map(|e| PathBuf::from(format!("{}{}", base.display(), e.to_ascii_lowercase()))));
        all
    };
    let bases: Vec<PathBuf> = if given.components().count() > 1 { vec![given.to_path_buf()] } else { std::env::split_paths(path).map(|dir| dir.join(program)).collect() };
    bases.into_iter().flat_map(candidates).find(|p| p.is_file()).unwrap_or_else(|| given.to_path_buf())
}

/// Üst süreçteki anahtarlar harici sunuculara geçmez: ortam temizlenir, yalnızca izin listesi ve kullanıcının bu sunucu
/// için yazdığı değişkenler verilir.
pub(super) fn build_command(program: &str, args: &[String], env: &[(String, String)]) -> Command {
    let own = |name: &str| env.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.clone()).or_else(|| std::env::var(name).ok());
    let extensions = if cfg!(windows) { own("PATHEXT").unwrap_or_else(|| ".COM;.EXE;.BAT;.CMD".into()) } else { String::new() };
    let mut command = Command::new(if cfg!(windows) { resolve_program(program, &own("PATH").unwrap_or_default(), &extensions) } else { program.into() });
    command.env_clear();
    command.envs(std::env::vars_os().filter(|(k, _)| k.to_str().is_some_and(is_allowlisted_env_key)));
    command.envs(env.iter().map(|(k, v)| (k, v)));
    command.args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(minus_core::CREATE_NO_WINDOW);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    command
}

/// Sunucu süreci; bırakılınca bütün ağacıyla kapanır.
pub(super) struct ServerProcess {
    pub(super) child: Child,
    pub(super) stderr: Arc<Mutex<VecDeque<u8>>>,
}

impl ServerProcess {
    pub(super) fn spawn(ns: &str, program: &str, args: &[String], env: &[(String, String)]) -> Result<Self, McpError> {
        let mut child = build_command(program, args, env).spawn().map_err(|e| McpError::Broken(format!("{ns} başlatılamadı ({program}): {e}")))?;
        // Sunucunun kullanıcı için açtığı uygulamalar Minus kapanınca açık kalır.
        let _ = minus_core::assign_shell_to_job(&child);
        let stderr = Arc::new(Mutex::new(VecDeque::new()));
        if let Some(mut pipe) = child.stderr.take() {
            let tail = stderr.clone();
            std::thread::spawn(move || {
                let mut chunk = [0u8; 1024];
                while let Ok(n @ 1..) = pipe.read(&mut chunk) {
                    let mut tail = tail.locked();
                    tail.extend(&chunk[..n]);
                    let excess = tail.len().saturating_sub(STDERR_TAIL);
                    tail.drain(..excess);
                }
            });
        }
        Ok(Self { child, stderr })
    }

    /// Hata iletisine sunucunun son satırlarını ekler.
    pub(super) fn explain(&self, error: McpError) -> McpError {
        let bytes: Vec<u8> = self.stderr.locked().iter().copied().collect();
        let text = String::from_utf8_lossy(&bytes);
        let text = text.trim();
        if text.is_empty() {
            return error;
        }
        let tail: String = text.chars().skip(text.chars().count().saturating_sub(400)).collect();
        let add = |base: String| format!("{base} | stderr: {tail}");
        match error {
            McpError::Server(base) => McpError::Server(base),
            McpError::Timeout(base) => McpError::Timeout(add(base)),
            McpError::Broken(base) => McpError::Broken(add(base)),
        }
    }

    pub(super) fn exited(&mut self) -> bool {
        !matches!(self.child.try_wait(), Ok(None))
    }
}

impl Drop for ServerProcess {
    fn drop(&mut self) {
        // Girdisi kapanan sunucu kendi çıkar; yaptığı işi düzgün bitirir.
        let mut end = || {
            let deadline = Instant::now() + EXIT_GRACE;
            while !self.exited() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(5));
            }
            if !self.exited() {
                minus_core::kill_process_tree(&mut self.child);
            }
        };
        // Bu bekleyiş öteki sunucuların çağrılarını yürüten iş parçacığını tutmamalı.
        let shared = tokio::runtime::Handle::try_current().is_ok_and(|h| h.runtime_flavor() == tokio::runtime::RuntimeFlavor::MultiThread);
        if shared { tokio::task::block_in_place(end) } else { end() }
    }
}

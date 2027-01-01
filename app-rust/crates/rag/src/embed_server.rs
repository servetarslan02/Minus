//! Yerel GGUF Embedding Sunucusu (`llama-server.exe --embedding --port 18084 -ngl 0`).
//! CPU'da çalışarak GPU VRAM'inden 0 MB harcar; `ProcessSupervisor` (Job Object) altında yönetilir.

use minus_core::{port_open, user_env, AppPaths, ProcessSupervisor};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::Arc,
    time::Duration,
};

pub const GEMINI_EMBED_URL: &str =
    "https://generativelanguage.googleapis.com/v1beta/openai/embeddings";
pub const DEFAULT_GEMINI_EMBED_MODEL: &str = "gemini-embedding-2";
pub const DEFAULT_CLOUDFLARE_EMBED_MODEL: &str = "@cf/qwen/qwen3-embedding-0.6b";

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct EmbedConfig {
    /// "auto" (Gemini 4-key -> Cloudflare failover) | "gemini" | "cloudflare" | "cloud" | "local" | "disabled"
    pub provider: String,
    pub api_url: String,
    pub api_key: String,
    /// Anahtarın verildiği yer (`google` ya da alan adı); başka adrese gönderilmez.
    pub api_key_for: String,
    pub model: String,
    pub cf_account_id: String,
    pub cf_api_token: String,
    pub cf_model: String,
}

impl Default for EmbedConfig {
    fn default() -> Self {
        Self {
            provider: "auto".to_string(),
            api_url: GEMINI_EMBED_URL.to_string(),
            api_key: String::new(),
            api_key_for: String::new(),
            model: DEFAULT_GEMINI_EMBED_MODEL.to_string(),
            cf_account_id: String::new(),
            cf_api_token: String::new(),
            cf_model: DEFAULT_CLOUDFLARE_EMBED_MODEL.to_string(),
        }
    }
}

impl EmbedConfig {
    /// Seçili sağlayıcının `api_key`'i göndereceği yer.
    fn destination(&self) -> Option<String> {
        match self.provider.trim().to_ascii_lowercase().as_str() {
            "auto" | "gemini" | "" => Some("google".into()),
            "cloud" => reqwest::Url::parse(self.api_url.trim()).ok()?.host_str().map(str::to_ascii_lowercase),
            _ => None,
        }
    }

    /// Anahtar, seçili sağlayıcı için kaydedildiyse kendisi; değilse boş.
    pub fn usable_key(&self) -> &str {
        let destination = self.destination();
        let allowed = self.api_key_for.is_empty() || destination.is_none() || destination.as_deref() == Some(self.api_key_for.as_str());
        if allowed { self.api_key.trim() } else { "" }
    }

    /// Ayar değişmeden önce ve sonra çağrılır: sahibi yazılmamış anahtarı, o an kullanıldığı yere bağlar.
    pub fn bind_key(&mut self) {
        if self.api_key.trim().is_empty() {
            self.api_key_for.clear();
        } else if self.api_key_for.is_empty() {
            self.api_key_for = self.destination().unwrap_or_default();
        }
    }

    pub fn set_key(&mut self, key: &str) {
        self.api_key = key.trim().to_string();
        self.api_key_for.clear();
    }
}

/// Cloudflare hesap kimliğinin yalnızca güvenli karakterler (`[A-Za-z0-9_-]{1,64}`) içerdiğini doğrular.
pub fn is_valid_cf_account_id(acc: &str) -> bool {
    let t = acc.trim();
    !t.is_empty()
        && t.len() <= 64
        && t.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

pub fn cloudflare_embed_url(account_id: &str) -> String {
    format!(
        "https://api.cloudflare.com/client/v4/accounts/{}/ai/v1/embeddings",
        account_id.trim()
    )
}

/// Yapılandırma + ortam değişkenlerinden (`MINUS_GEMINI_KEY*`, `GEMINI_API_KEY`, `GOOGLE_API_KEY`)
/// benzersiz Gemini anahtarlarını sırayla döndürür.
/// `cloud` (özel OpenAI/OpenRouter vb.) modunda `cfg.api_key` Google Gemini ucuna sızdırılmaz.
pub fn discover_gemini_keys(cfg: &EmbedConfig) -> Vec<String> {
    let mut keys: Vec<String> = Vec::new();
    let mut push_unique = |k: String| {
        let t = k.trim();
        if !t.is_empty() && !keys.iter().any(|x| x == t) {
            keys.push(t.to_string());
        }
    };
    if matches!(cfg.provider.trim().to_ascii_lowercase().as_str(), "auto" | "gemini" | "") {
        push_unique(cfg.usable_key().to_string());
    }
    if let Some(k) = user_env("MINUS_GEMINI_KEY") {
        push_unique(k);
    }
    for i in 2..=9 {
        if let Some(k) = user_env(&format!("MINUS_GEMINI_KEY{i}")) {
            push_unique(k);
        }
    }
    for name in ["GEMINI_API_KEY", "GOOGLE_API_KEY"] {
        if let Some(k) = user_env(name) {
            push_unique(k);
        }
    }
    keys
}

/// Bir Cloudflare Workers AI hesabı ve ona erişen anahtar.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct CloudflareAccount {
    pub account: String,
    pub token: String,
}

/// Ayardaki ve ortam değişkenlerindeki bütün Cloudflare anahtarları: `MINUS_CF_TOKEN`, `MINUS_CF_TOKEN2`…`9` ve
/// `CLOUDFLARE_API_TOKEN`. Hesap `MINUS_CF_ACCOUNT2`…`9` ile ayrıca verilmediyse `CLOUDFLARE_ACCOUNT_ID` geçerlidir.
pub fn discover_cloudflare_accounts(cfg: &EmbedConfig) -> Vec<CloudflareAccount> {
    let main_account = Some(cfg.cf_account_id.trim().to_string()).filter(|a| !a.is_empty()).or_else(|| user_env("CLOUDFLARE_ACCOUNT_ID"));
    let mut found: Vec<CloudflareAccount> = Vec::new();
    let mut add = |account: Option<String>, token: Option<String>| {
        if let (Some(account), Some(token)) = (account, token)
            && is_valid_cf_account_id(&account)
        {
            let entry = CloudflareAccount { account, token };
            if !found.contains(&entry) {
                found.push(entry);
            }
        }
    };
    add(main_account.clone(), Some(cfg.cf_api_token.trim().to_string()).filter(|t| !t.is_empty()));
    for n in std::iter::once(String::new()).chain((2..=9).map(|n| n.to_string())) {
        let account = user_env(&format!("MINUS_CF_ACCOUNT{n}")).or_else(|| main_account.clone());
        add(account, user_env(&format!("MINUS_CF_TOKEN{n}")));
    }
    add(main_account, user_env("CLOUDFLARE_API_TOKEN"));
    found
}

pub fn load_embed_config(data_dir: &Path) -> EmbedConfig {
    let p = data_dir.join("embed-config.json");
    match fs::read_to_string(&p) {
        Ok(s) => match serde_json::from_str::<EmbedConfig>(&s) {
            Ok(cfg) => cfg,
            Err(_) => {
                // Bozuk ayar üstüne yazılmadan saklanır; içindeki anahtarlar elle kurtarılabilir.
                let copy = data_dir.join("embed-config.json.bozuk");
                if !copy.exists() {
                    let _ = fs::copy(&p, copy);
                }
                EmbedConfig {
                    provider: "disabled".to_string(),
                    ..Default::default()
                }
            }
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => EmbedConfig::default(),
        Err(_) => EmbedConfig {
            provider: "disabled".to_string(),
            ..Default::default()
        },
    }
}

pub fn save_embed_config(data_dir: &Path, cfg: &EmbedConfig) -> Result<(), String> {
    fs::create_dir_all(data_dir).map_err(|e| e.to_string())?;
    let p = data_dir.join("embed-config.json");
    let raw = serde_json::to_string_pretty(cfg).map_err(|e| e.to_string())?;
    let tmp = data_dir.join(format!(
        "embed-config.json.tmp.{}.{}",
        std::process::id(),
        minus_core::now_ms()
    ));
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&tmp)
            .map_err(|e| e.to_string())?;
        f.write_all(raw.as_bytes()).map_err(|e| e.to_string())?;
        f.sync_all().map_err(|e| e.to_string())?;
    }
    #[cfg(not(unix))]
    {
        fs::write(&tmp, raw.as_bytes()).map_err(|e| e.to_string())?;
    }
    fs::rename(&tmp, &p).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        e.to_string()
    })
}

#[cfg(windows)]
use std::os::windows::process::CommandExt;

pub const DEFAULT_EMBED_PORT: u16 = 18084;

pub fn embed_base_url() -> String {
    format!("http://127.0.0.1:{DEFAULT_EMBED_PORT}")
}

/// Hugging Face önbelleğinde yerel embedding GGUF modelini otomatik bulur
/// (`bge-m3` öncelikli, yoksa `bge-small` / `*embed*.gguf`).
pub fn find_local_embedding_gguf() -> Option<PathBuf> {
    use std::sync::{Mutex, OnceLock};
    use std::time::{Duration, Instant};

    type EmbedPathCache = OnceLock<Mutex<Option<(Instant, Option<PathBuf>)>>>;
    static CACHE: EmbedPathCache = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(None));
    if let Ok(guard) = cache.lock()
        && let Some((ts, ref cached)) = *guard
            && ts.elapsed() < Duration::from_secs(15) {
                return cached.clone();
            }

    let hub_opt = env::var("HF_HUB_CACHE")
        .map(PathBuf::from)
        .ok()
        .filter(|p| p.is_dir())
        .or_else(|| {
            env::var("HF_HOME")
                .ok()
                .map(|h| PathBuf::from(h).join("hub"))
                .filter(|p| p.is_dir())
        })
        .or_else(|| {
            env::var("USERPROFILE")
                .or_else(|_| env::var("HOME"))
                .ok()
                .map(|u| PathBuf::from(u).join(".cache").join("huggingface").join("hub"))
                .filter(|p| p.is_dir())
        });

    let found = match hub_opt {
        None => None,
        Some(hub) => {
            let mut candidates: Vec<(u8, PathBuf)> = Vec::new();
            if let Ok(entries) = fs::read_dir(&hub) {
                for entry in entries.flatten() {
                    let dir = entry.path();
                    if !dir.is_dir() {
                        continue;
                    }
                    let name = dir
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("")
                        .to_ascii_lowercase();
                    if !(name.contains("bge-") || name.contains("embed") || name.contains("nomic")) {
                        continue;
                    }
                    let prio: u8 = if name.contains("bge-m3") {
                        0
                    } else if name.contains("gguf") {
                        1
                    } else {
                        2
                    };
                    collect_ggufs(&dir, prio, &mut candidates);
                }
            }
            candidates.sort_by_key(|(prio, p)| (*prio, p.to_string_lossy().to_string()));
            candidates.into_iter().next().map(|(_, p)| p)
        }
    };

    if let Ok(mut guard) = cache.lock() {
        *guard = Some((Instant::now(), found.clone()));
    }
    found
}

const MAX_GGUF_SCAN_DEPTH: usize = 8;

fn collect_ggufs(dir: &Path, prio: u8, out: &mut Vec<(u8, PathBuf)>) {
    collect_ggufs_inner(dir, prio, 0, out);
}

fn collect_ggufs_inner(dir: &Path, prio: u8, depth: usize, out: &mut Vec<(u8, PathBuf)>) {
    if depth > MAX_GGUF_SCAN_DEPTH {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let p = entry.path();
        // Hugging Face önbelleğinde model dosyaları bağlantıdır: dosya bağlantısı izlenir, klasör bağlantısı izlenmez.
        let Ok(meta) = fs::metadata(&p) else {
            continue;
        };
        if meta.is_dir() && entry.file_type().is_ok_and(|t| t.is_symlink()) {
            continue;
        }
        if meta.is_dir() {
            collect_ggufs_inner(&p, prio, depth + 1, out);
        } else if meta.is_file() {
            let low = p
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if low.ends_with(".gguf") && !low.contains("mmproj") {
                out.push((prio, p));
            }
        }
    }
}

/// Yerel embedding GGUF modelini CPU'da (`-ngl 0`, 0 MB VRAM) `llama-server --embedding` olarak başlatır.
pub fn start_embedding_server(paths: &AppPaths, supervisor: &Arc<ProcessSupervisor>) -> Value {
    use std::sync::{Mutex, OnceLock};
    static EMBED_START_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    let _guard = EMBED_START_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|e| e.into_inner());

    if port_open(DEFAULT_EMBED_PORT) {
        return json!({ "ok": true, "already_running": true, "port": DEFAULT_EMBED_PORT });
    }
    if !paths.llama_server_exe.is_file() {
        return json!({ "ok": false, "error": "llama-server.exe bulunamadı" });
    }
    let Some(gguf) = find_local_embedding_gguf() else {
        return json!({ "ok": false, "error": "Yerel embedding GGUF modeli bulunamadı" });
    };

    let _ = fs::create_dir_all(&paths.logs_dir);
    let err_log = fs::File::create(paths.logs_dir.join("embed-server.log"))
        .map(Stdio::from)
        .unwrap_or_else(|_| Stdio::null());

    let mut cmd = Command::new(&paths.llama_server_exe);
    cmd.args([
        "-m",
        &gguf.to_string_lossy(),
        "--embedding",
        "--host",
        "127.0.0.1",
        "--port",
        &DEFAULT_EMBED_PORT.to_string(),
        "-ngl",
        "0",
        // Parça tek seferde işlenir; varsayılan 512 belirteçlik yığın uzun parçayı reddediyordu.
        "-c",
        "8192",
        "-b",
        "2048",
        "-ub",
        "2048",
        "--no-webui",
    ])
    .current_dir(&paths.root)
    .stdout(Stdio::null())
    .stderr(err_log);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);

    let mut path_parts: Vec<String> = Vec::new();
    if let Some(d) = paths.llama_server_exe.parent() {
        path_parts.push(d.to_string_lossy().to_string());
    }
    if paths.cuda_lib_dir.is_dir() {
        path_parts.push(paths.cuda_lib_dir.to_string_lossy().to_string());
    }
    if !path_parts.is_empty() {
        path_parts.push(env::var("PATH").unwrap_or_default());
        cmd.env("PATH", path_parts.join(";"));
    }

    match cmd.spawn() {
        Ok(child) => {
            let pid = supervisor.register_child("embed-server", child, true);
            for _ in 0..25 {
                if let Some(status) = supervisor.exit_status("embed-server") {
                    return json!({
                        "ok": false,
                        "port": DEFAULT_EMBED_PORT,
                        "error": format!("embed-server erken kapandı ({status}); logs\\embed-server.log kontrol et.")
                    });
                }
                if port_open(DEFAULT_EMBED_PORT) {
                    return json!({
                        "ok": true,
                        "started": true,
                        "pid": pid,
                        "port": DEFAULT_EMBED_PORT,
                        "model": gguf.to_string_lossy()
                    });
                }
                std::thread::sleep(Duration::from_millis(200));
            }
            supervisor.stop_child("embed-server");
            json!({
                "ok": false,
                "port": DEFAULT_EMBED_PORT,
                "error": "embed-server portu zaman aşımına uğradı; süreç sonlandırıldı."
            })
        }
        Err(e) => json!({ "ok": false, "error": e.to_string() }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corrupt_embed_config_fails_closed_and_save_is_atomic() {
        let tmp = env::temp_dir().join(format!("minus_embed_cfg_{}", minus_core::now_ms()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();

        // Eksik dosya -> varsayılan (auto)
        assert_eq!(load_embed_config(&tmp).provider, "auto");

        // Bozuk JSON -> fail-closed ("disabled")
        fs::write(tmp.join("embed-config.json"), b"{not valid json").unwrap();
        assert_eq!(load_embed_config(&tmp).provider, "disabled");

        // Atomik yazım -> geçerli JSON geri okunmalı ve .tmp artığı kalmamalı
        let cfg = EmbedConfig {
            provider: "cloud".to_string(),
            ..Default::default()
        };
        save_embed_config(&tmp, &cfg).unwrap();
        assert_eq!(load_embed_config(&tmp).provider, "cloud");
        let leftovers = fs::read_dir(&tmp)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().contains(".tmp."))
            .count();
        assert_eq!(leftovers, 0);

        let _ = fs::remove_dir_all(&tmp);
    }
}

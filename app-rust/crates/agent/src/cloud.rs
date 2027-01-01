use axum::http::header;
use bytes::Bytes;
use futures_util::{stream, Stream, StreamExt};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
    pin::Pin,
    sync::{Mutex, OnceLock},
    time::Duration,
};

static CLOUD_PROVIDERS_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

fn cloud_providers_lock() -> &'static Mutex<()> {
    CLOUD_PROVIDERS_LOCK.get_or_init(|| Mutex::new(()))
}

pub type ChatByteStream = Pin<Box<dyn Stream<Item = Result<Bytes, reqwest::Error>> + Send>>;

#[derive(Clone, Serialize, Deserialize)]
pub struct CloudProviderConfig {
    pub id: String,
    pub provider: String, // "gemini" | "openai" | "anthropic" | "cloudflare" | "custom"
    pub name: String,
    #[serde(default)]
    pub base_url: String,
    #[serde(default)]
    pub api_key: String,
    #[serde(default)]
    pub account_id: String,
    #[serde(default)]
    pub model: String,
    #[serde(default = "default_ctx")]
    pub context_size: u64,
    /// Bu sağlayıcının en uzun yanıtı; 0 ise sınırı sağlayıcı koyar. Yerel modelin sınırı buluta gitmez.
    #[serde(default)]
    pub max_tokens: u64,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub active: bool,
}

impl std::fmt::Debug for CloudProviderConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CloudProviderConfig")
            .field("id", &self.id)
            .field("provider", &self.provider)
            .field("name", &self.name)
            .field("base_url", &self.base_url)
            .field("api_key", &mask_secret(&self.api_key))
            .field("account_id", &self.account_id)
            .field("model", &self.model)
            .field("context_size", &self.context_size)
            .field("max_tokens", &self.max_tokens)
            .field("enabled", &self.enabled)
            .field("active", &self.active)
            .finish()
    }
}

fn default_ctx() -> u64 {
    128_000
}

pub fn mask_secret(raw: &str) -> String {
    let t = raw.trim();
    if t.is_empty() {
        return String::new();
    }
    let chars: Vec<char> = t.chars().collect();
    if chars.len() <= 12 {
        return "••••".to_string();
    }
    let head: String = chars.iter().take(4).collect();
    let tail: String = chars.iter().skip(chars.len() - 4).collect();
    format!("{head}••••{tail}")
}

pub fn is_valid_cloudflare_account_id(account_id: &str) -> bool {
    let acc = account_id.trim();
    !acc.is_empty()
        && acc.len() <= 64
        && acc
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

pub fn default_base_url(provider: &str, account_id: &str) -> String {
    match provider.trim().to_ascii_lowercase().as_str() {
        "gemini" => "https://generativelanguage.googleapis.com/v1beta/openai".to_string(),
        "openai" => "https://api.openai.com/v1".to_string(),
        "anthropic" => "https://api.anthropic.com/v1".to_string(),
        "cloudflare" => {
            let acc = account_id.trim();
            if !is_valid_cloudflare_account_id(acc) {
                "https://api.cloudflare.com/client/v4/accounts/{account_id}/ai/v1".to_string()
            } else {
                format!("https://api.cloudflare.com/client/v4/accounts/{acc}/ai/v1")
            }
        }
        _ => String::new(),
    }
}

pub fn default_model_for(provider: &str) -> &'static str {
    match provider.trim().to_ascii_lowercase().as_str() {
        "gemini" => "gemini-3.5-flash-lite",
        "openai" => "gpt-4o",
        "anthropic" => "claude-sonnet-5-6",
        "cloudflare" => "@cf/meta/llama-3.3-70b-instruct-fp8-fast",
        _ => "gpt-4o-mini",
    }
}

impl CloudProviderConfig {
    pub fn resolved_base_url(&self) -> String {
        let b = self.base_url.trim().trim_end_matches('/');
        if !b.is_empty() && !b.contains("{account_id}") {
            return b.to_string();
        }
        default_base_url(&self.provider, &self.account_id)
    }

    pub fn resolved_model(&self) -> String {
        let m = self.model.trim();
        // Eski sürümlerin hazır ayarı olan bu model kapatıldı; ayar dosyasında kaldıysa her istek 404 alır.
        if m.is_empty() || m == "claude-sonnet-4-20250514" {
            default_model_for(&self.provider).to_string()
        } else {
            m.to_string()
        }
    }

    pub fn to_public_json(&self, env_detected: bool) -> Value {
        json!({
            "id": self.id,
            "provider": self.provider,
            "name": self.name,
            "base_url": self.resolved_base_url(),
            "has_key": !self.api_key.trim().is_empty(),
            "api_key_masked": mask_secret(&self.api_key),
            "account_id_masked": mask_secret(&self.account_id),
            "has_account_id": !self.account_id.trim().is_empty(),
            "model": self.resolved_model(),
            "context_size": self.context_size,
            "max_tokens": self.max_tokens,
            "enabled": self.enabled,
            "active": self.active,
            "env_detected": env_detected,
        })
    }
}

fn cloud_providers_path(data_dir: &Path) -> PathBuf {
    data_dir.join("cloud-providers.json")
}

fn seed_defaults() -> Vec<CloudProviderConfig> {
    vec![
        CloudProviderConfig {
            id: "gemini".into(),
            provider: "gemini".into(),
            name: "Google Gemini".into(),
            base_url: default_base_url("gemini", ""),
            api_key: String::new(),
            account_id: String::new(),
            model: default_model_for("gemini").into(),
            context_size: 1_000_000,
            max_tokens: 0,
            enabled: false,
            active: false,
        },
        CloudProviderConfig {
            id: "openai".into(),
            provider: "openai".into(),
            name: "OpenAI".into(),
            base_url: default_base_url("openai", ""),
            api_key: String::new(),
            account_id: String::new(),
            model: default_model_for("openai").into(),
            context_size: 128_000,
            max_tokens: 0,
            enabled: false,
            active: false,
        },
        CloudProviderConfig {
            id: "anthropic".into(),
            provider: "anthropic".into(),
            name: "Anthropic Claude".into(),
            base_url: default_base_url("anthropic", ""),
            api_key: String::new(),
            account_id: String::new(),
            model: default_model_for("anthropic").into(),
            context_size: 200_000,
            max_tokens: 0,
            enabled: false,
            active: false,
        },
        CloudProviderConfig {
            id: "cloudflare".into(),
            provider: "cloudflare".into(),
            name: "Cloudflare Workers AI".into(),
            base_url: String::new(),
            api_key: String::new(),
            account_id: String::new(),
            model: default_model_for("cloudflare").into(),
            context_size: 128_000,
            max_tokens: 0,
            enabled: false,
            active: false,
        },
    ]
}

fn env_key_for(provider: &str) -> (String, String) {
    match provider.trim().to_ascii_lowercase().as_str() {
        "gemini" => (
            std::env::var("GEMINI_API_KEY")
                .or_else(|_| std::env::var("GOOGLE_API_KEY"))
                .unwrap_or_default()
                .trim()
                .to_string(),
            String::new(),
        ),
        "openai" => (
            std::env::var("OPENAI_API_KEY").unwrap_or_default().trim().to_string(),
            String::new(),
        ),
        "anthropic" => (
            std::env::var("ANTHROPIC_API_KEY").unwrap_or_default().trim().to_string(),
            String::new(),
        ),
        "cloudflare" => (
            std::env::var("CLOUDFLARE_API_TOKEN")
                .or_else(|_| std::env::var("CF_API_TOKEN"))
                .unwrap_or_default()
                .trim()
                .to_string(),
            std::env::var("CLOUDFLARE_ACCOUNT_ID")
                .or_else(|_| std::env::var("CF_ACCOUNT_ID"))
                .unwrap_or_default()
                .trim()
                .to_string(),
        ),
        _ => (String::new(), String::new()),
    }
}

/// Bulut sağlayıcı base_url değerini SSRF, düz metin HTTP ve URL enjeksiyonuna karşı doğrular.
/// Builtin sağlayıcılarda (`openai`, `anthropic`, `gemini`, `cloudflare`) yalnızca `https://` ve
/// genel (public) hedeflere izin verilir. `custom` sağlayıcılarda yerel loopback (`http://127.0.0.1` vb.
/// Ollama/vLLM uyumu) serbesttir ancak metadata ve düz metin uzak `http://` reddedilir.
pub fn validate_cloud_base_url(base: &str, provider: &str) -> Result<reqwest::Url, String> {
    let trimmed = base.trim();
    if trimmed.is_empty() || trimmed.contains("{account_id}") {
        return Err("Geçerli Base URL / Account ID gerekli.".to_string());
    }
    if trimmed.contains('\\') || trimmed.chars().any(|c| c.is_control()) {
        return Err("Base URL geçersiz karakter (ters eğik çizgi / kontrol karakteri) içeriyor.".to_string());
    }
    let parsed = reqwest::Url::parse(trimmed)
        .map_err(|e| format!("Base URL ayrıştırılamadı: {e}"))?;
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("Base URL userinfo (@) içeremez.".to_string());
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return Err("Base URL query veya fragment içeremez.".to_string());
    }
    let scheme = parsed.scheme().to_ascii_lowercase();
    let host_raw = parsed
        .host_str()
        .ok_or_else(|| "Base URL geçerli bir host içermiyor.".to_string())?;
    let host_norm = host_raw.trim_end_matches('.').to_ascii_lowercase();
    if host_norm == "metadata.google.internal" || host_norm.ends_with(".metadata.google.internal") {
        return Err("Base URL bulut metadata adresine işaret edemez.".to_string());
    }
    let is_builtin = matches!(
        provider.trim().to_ascii_lowercase().as_str(),
        "openai" | "anthropic" | "gemini" | "cloudflare"
    );
    let ip_opt = host_norm
        .trim_start_matches('[')
        .trim_end_matches(']')
        .parse::<std::net::IpAddr>()
        .ok();
    let is_v4_blocked_meta = |v4: std::net::Ipv4Addr| {
        let o = v4.octets();
        o[0] == 169 && o[1] == 254
    };
    let is_v4_non_public = |v4: std::net::Ipv4Addr| {
        let o = v4.octets();
        v4.is_loopback()
            || v4.is_private()
            || v4.is_link_local()
            || v4.is_unspecified()
            || v4.is_broadcast()
            || v4.is_multicast()
            || (o[0] == 100 && (64..=127).contains(&o[1]))
            || (o[0] == 192 && o[1] == 0 && o[2] == 0)
            || (o[0] == 198 && (o[1] == 18 || o[1] == 19))
    };
    let is_loopback_host = host_norm == "localhost"
        || host_norm.ends_with(".localhost")
        || match ip_opt {
            Some(std::net::IpAddr::V4(v4)) => v4.is_loopback(),
            Some(std::net::IpAddr::V6(v6)) => {
                v6.is_loopback() || v6.to_ipv4_mapped().map(|v4| v4.is_loopback()).unwrap_or(false)
            }
            None => false,
        };
    if let Some(ip) = ip_opt {
        match ip {
            std::net::IpAddr::V4(v4) => {
                if is_v4_blocked_meta(v4) {
                    return Err("Base URL link-local/metadata IP adresine işaret edemez.".to_string());
                }
                if is_builtin && is_v4_non_public(v4) {
                    return Err("Yerleşik bulut sağlayıcısı özel/yerel IP adresine işaret edemez.".to_string());
                }
            }
            std::net::IpAddr::V6(v6) => {
                if let Some(v4) = v6.to_ipv4_mapped() {
                    if is_v4_blocked_meta(v4) {
                        return Err("Base URL IPv4-mapped metadata adresine işaret edemez.".to_string());
                    }
                    if is_builtin && is_v4_non_public(v4) {
                        return Err("Yerleşik bulut sağlayıcısı özel/yerel IPv4-mapped adresine işaret edemez.".to_string());
                    }
                } else {
                    let s0 = v6.segments()[0];
                    let is_ula = (s0 & 0xfe00) == 0xfc00;
                    let is_ll = (s0 & 0xffc0) == 0xfe80;
                    if is_ll || (is_builtin && (v6.is_loopback() || v6.is_unspecified() || is_ula || v6.is_multicast())) {
                        return Err("Base URL yasaklı IPv6 adresine işaret ediyor.".to_string());
                    }
                }
            }
        }
    } else if is_builtin && (host_norm == "localhost" || host_norm.ends_with(".localhost")) {
        return Err("Yerleşik bulut sağlayıcısı localhost adresine işaret edemez.".to_string());
    }

    if scheme == "https" || (scheme == "http" && !is_builtin && is_loopback_host) {
        Ok(parsed)
    } else {
        Err("Bulut sağlayıcı Base URL için yalnızca https:// desteklenir (özel yerel sunucularda http://localhost/127.0.0.1 izinli).".to_string())
    }
}

fn cloud_http_client() -> Result<&'static Client, String> {
    static CLIENT: OnceLock<Result<Client, String>> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .connect_timeout(Duration::from_secs(20))
                .pool_max_idle_per_host(8)
                .build()
                .map_err(|e| format!("Bulut HTTP istemcisi oluşturulamadı: {e}"))
        })
        .as_ref()
        .map_err(|e| e.clone())
}

/// Yazma yolları için katı yükleyici: bozuk veya okunamayan JSON durumunda asla
/// `seed_defaults()` dönüp mevcut kayıtlı API anahtarlarını ezmez; bozuk dosyayı yedekler ve `Err` döner.
pub fn load_cloud_providers_raw_strict(data_dir: &Path) -> Result<Vec<CloudProviderConfig>, String> {
    let p = cloud_providers_path(data_dir);
    let raw = match fs::read_to_string(&p) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let mut list = Vec::new();
            for def in seed_defaults() {
                list.push(def);
            }
            return Ok(list);
        }
        Err(e) => {
            return Err(format!("cloud-providers.json okunamadı: {e}"));
        }
    };
    let mut list: Vec<CloudProviderConfig> = if raw.trim().is_empty() {
        seed_defaults()
    } else {
        match serde_json::from_str::<Vec<CloudProviderConfig>>(&raw) {
            Ok(v) if !v.is_empty() => v,
            Ok(_) => seed_defaults(),
            Err(e) => {
                // Dosya her durum sorgusunda okunur: aynı bozuk içerik tek yedek bırakır.
                let mut hash = std::hash::DefaultHasher::new();
                std::hash::Hash::hash(&raw, &mut hash);
                let backup = p.with_file_name(format!("cloud-providers.json.corrupt.{:016x}", std::hash::Hasher::finish(&hash)));
                if !backup.exists() {
                    let _ = fs::copy(&p, &backup);
                }
                return Err(format!(
                    "cloud-providers.json bozuk ({e}); veri kaybını önlemek için yazma durduruldu (yedek: {}).",
                    backup.display()
                ));
            }
        }
    };
    for def in seed_defaults() {
        if !list.iter().any(|x| x.id == def.id) {
            list.push(def);
        }
    }
    Ok(list)
}

/// `data/cloud-providers.json` dosyasını ortam değişkeni enjekte etmeden ham olarak yükler (salt-okunur görünüm için).
pub fn load_cloud_providers_raw(data_dir: &Path) -> Vec<CloudProviderConfig> {
    match load_cloud_providers_raw_strict(data_dir) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("[minus-cloud] {e}");
            seed_defaults()
        }
    }
}

/// `data/cloud-providers.json` dosyasını yükler; boş anahtarları ortam değişkenleri ile doldurur.
pub fn load_cloud_providers(data_dir: &Path) -> Vec<(CloudProviderConfig, bool)> {
    load_cloud_providers_raw(data_dir)
        .into_iter()
        .map(|mut cfg| {
            let (ek, eacc) = env_key_for(&cfg.provider);
            let mut env_used = false;
            if cfg.api_key.trim().is_empty() && !ek.is_empty() {
                cfg.api_key = ek;
                env_used = true;
            }
            if cfg.account_id.trim().is_empty() && !eacc.is_empty() {
                cfg.account_id = eacc;
            }
            (cfg, env_used)
        })
        .collect()
}

pub fn save_cloud_providers(data_dir: &Path, items: &[CloudProviderConfig]) -> Result<(), String> {
    let _g = cloud_providers_lock().lock().unwrap_or_else(|e| e.into_inner());
    save_cloud_providers_locked(data_dir, items)
}

/// Atomik read-modify-write: `CLOUD_PROVIDERS_LOCK` altında okur, değiştirir ve kaydeder.
/// Bozuk/okunamayan JSON durumunda mevcut anahtarları ezmeden `Err` döner.
pub fn mutate_cloud_providers<F, R>(data_dir: &Path, f: F) -> Result<R, String>
where
    F: FnOnce(&mut Vec<CloudProviderConfig>) -> Result<R, String>,
{
    let _g = cloud_providers_lock().lock().unwrap_or_else(|e| e.into_inner());
    let mut list = load_cloud_providers_raw_strict(data_dir)?;
    let out = f(&mut list)?;
    save_cloud_providers_locked(data_dir, &list)?;
    Ok(out)
}

fn save_cloud_providers_locked(data_dir: &Path, items: &[CloudProviderConfig]) -> Result<(), String> {
    use std::io::Write;
    let p = cloud_providers_path(data_dir);
    if let Some(parent) = p.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Klasör oluşturulamadı: {e}"))?;
    }
    let json_str = serde_json::to_string_pretty(items).map_err(|e| e.to_string())?;
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = p.with_file_name(format!(".cloud-providers.{}.{seq}.tmp", std::process::id()));
    {
        let mut f = fs::File::create(&tmp).map_err(|e| e.to_string())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            f.set_permissions(fs::Permissions::from_mode(0o600))
                .map_err(|e| e.to_string())?;
        }
        f.write_all(json_str.as_bytes()).map_err(|e| e.to_string())?;
        f.sync_all().map_err(|e| e.to_string())?;
    }
    let mut last_err = None;
    for attempt in 0..5 {
        match fs::rename(&tmp, &p) {
            Ok(()) => {
                last_err = None;
                break;
            }
            Err(e) => {
                last_err = Some(e);
                if attempt < 4 {
                    std::thread::sleep(Duration::from_millis(15 * (attempt + 1)));
                }
            }
        }
    }
    if let Some(e) = last_err {
        let _ = fs::remove_file(&tmp);
        return Err(format!("cloud-providers.json atomik olarak kaydedilemedi: {e}"));
    }
    Ok(())
}

/// DNS rebinding korumalı async base_url doğrulayıcı: alan adını çözümleyip TÜM IP'leri denetler.
pub async fn validate_cloud_base_url_async(base: &str, provider: &str) -> Result<reqwest::Url, String> {
    let parsed = validate_cloud_base_url(base, provider)?;
    let is_builtin = matches!(
        provider.trim().to_ascii_lowercase().as_str(),
        "openai" | "anthropic" | "gemini" | "cloudflare"
    );
    let Some(host_raw) = parsed.host_str() else {
        return Err("Base URL geçerli bir host içermiyor.".to_string());
    };
    let host_clean = host_raw.trim_start_matches('[').trim_end_matches(']');
    if host_clean.parse::<std::net::IpAddr>().is_err() {
        let port = parsed.port_or_known_default().unwrap_or(443);
        let addrs = tokio::time::timeout(
            Duration::from_secs(5),
            tokio::net::lookup_host((host_clean, port)),
        )
        .await
        .map_err(|_| "Base URL DNS çözümlemesi zaman aşımına uğradı.".to_string())?
        .map_err(|e| format!("Base URL DNS çözümlenemedi: {e}"))?;
        let mut saw_any = false;
        for addr in addrs {
            saw_any = true;
            match addr.ip() {
                std::net::IpAddr::V4(v4) => {
                    let o = v4.octets();
                    if o[0] == 169 && o[1] == 254 {
                        return Err("DNS yanıtı link-local/metadata IP adresine çözümlendi.".to_string());
                    }
                    if is_builtin
                        && (v4.is_loopback()
                            || v4.is_private()
                            || v4.is_link_local()
                            || v4.is_unspecified()
                            || v4.is_broadcast()
                            || v4.is_multicast()
                            || (o[0] == 100 && (64..=127).contains(&o[1])))
                    {
                        return Err("Yerleşik bulut sağlayıcısı DNS yanıtı özel/yerel IP adresine çözümlendi.".to_string());
                    }
                }
                std::net::IpAddr::V6(v6) => {
                    let s0 = v6.segments()[0];
                    let is_ll = (s0 & 0xffc0) == 0xfe80;
                    let is_ula = (s0 & 0xfe00) == 0xfc00;
                    if let Some(v4) = v6.to_ipv4_mapped() {
                        let o = v4.octets();
                        if o[0] == 169 && o[1] == 254 {
                            return Err("DNS yanıtı IPv4-mapped metadata adresine çözümlendi.".to_string());
                        }
                        if is_builtin && (v4.is_loopback() || v4.is_private() || v4.is_link_local() || v4.is_unspecified()) {
                            return Err("Yerleşik bulut sağlayıcısı DNS yanıtı özel IPv4-mapped adresine çözümlendi.".to_string());
                        }
                    } else if is_ll || (is_builtin && (v6.is_loopback() || v6.is_unspecified() || is_ula || v6.is_multicast())) {
                        return Err("DNS yanıtı yasaklı IPv6 adresine çözümlendi.".to_string());
                    }
                }
            }
        }
        if !saw_any {
            return Err("Base URL DNS çözümlemesi boş döndü.".to_string());
        }
    }
    Ok(parsed)
}

pub fn get_active_cloud_provider(data_dir: &Path) -> Option<CloudProviderConfig> {
    load_cloud_providers(data_dir)
        .into_iter()
        .map(|(c, _)| c)
        .find(|c| c.active && c.enabled && !c.api_key.trim().is_empty())
}

pub fn deactivate_all_cloud_providers(data_dir: &Path) -> Result<(), String> {
    let _g = cloud_providers_lock().lock().unwrap_or_else(|e| e.into_inner());
    let p = cloud_providers_path(data_dir);
    if !p.exists() {
        return Ok(());
    }
    let mut raw = load_cloud_providers_raw_strict(data_dir)?;
    let mut changed = false;
    for item in &mut raw {
        if item.active {
            item.active = false;
            changed = true;
        }
    }
    if changed {
        save_cloud_providers_locked(data_dir, &raw)?;
    }
    Ok(())
}

/// OpenAI'nin düşünen modelleri (o serisi, GPT-5 ve sonrası) `max_tokens` ile örnekleme ayarlarını reddeder.
fn is_openai_reasoning_model(model: &str) -> bool {
    let generation = |rest: &str| rest.chars().take_while(char::is_ascii_digit).collect::<String>().parse::<u32>().ok();
    model.strip_prefix("gpt-").and_then(generation).is_some_and(|n| n >= 5) || model.strip_prefix('o').and_then(generation).is_some()
}

/// Sabit düşünme bütçesi isteyen eski Claude modelleri. Yenileri bütçeyi reddeder, yalnızca efor alır.
fn claude_takes_thinking_budget(model: &str) -> bool {
    ["claude-3", "-4-0", "-4-1", "-4-5", "-4-2025"].iter().any(|old| model.contains(old))
}

/// Bulut OpenAI uyumlu uçlar için yerel llama.cpp alanlarını (`cache_prompt`, `chat_template_kwargs`) temizler,
/// destekleyen modellerde `reasoning_effort` aktarır ve Gemini 3.x için eksik `thought_signature` alanlarını tamamlar.
pub fn sanitize_openai_cloud_payload(payload: &Value, provider: &str) -> Value {
    let effort = payload
        .pointer("/chat_template_kwargs/reasoning_effort")
        .or_else(|| payload.get("reasoning_effort"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let model_low = payload
        .get("model")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let mut out = payload.clone();
    if let Some(obj) = out.as_object_mut() {
        obj.remove("cache_prompt");
        obj.remove("chat_template_kwargs");
        if obj.get("tools").and_then(Value::as_array).is_some_and(Vec::is_empty) {
            obj.remove("tools");
            obj.remove("tool_choice");
        }
        let openai_reasoning = provider.eq_ignore_ascii_case("openai") && is_openai_reasoning_model(&model_low);
        if openai_reasoning {
            if let Some(limit) = obj.remove("max_tokens") {
                obj.insert("max_completion_tokens".into(), limit);
            }
            for key in ["temperature", "top_p", "presence_penalty", "frequency_penalty"] {
                obj.remove(key);
            }
        }
        let is_streaming = obj.get("stream").and_then(|v| v.as_bool()).unwrap_or(false);
        let supports_stream_options = is_streaming
            && !provider.eq_ignore_ascii_case("gemini")
            && !provider.eq_ignore_ascii_case("anthropic")
            && !provider.eq_ignore_ascii_case("cloudflare");
        if !supports_stream_options {
            obj.remove("stream_options");
        }
        obj.remove("reasoning_effort");
        let mapped_effort = match effort.as_str() {
            "low" => Some("low"),
            "medium" => Some("medium"),
            "high" => Some("high"),
            "xhigh" => Some("high"),
            _ => None,
        };
        if let Some(eff) = mapped_effort.filter(|_| provider.eq_ignore_ascii_case("gemini") || openai_reasoning) {
            obj.insert("reasoning_effort".to_string(), json!(eff));
        }
        if provider.eq_ignore_ascii_case("gemini")
            && let Some(msgs) = obj.get_mut("messages").and_then(|v| v.as_array_mut()) {
                for m in msgs {
                    if m.get("role").and_then(|v| v.as_str()) == Some("assistant")
                        && let Some(tcs) = m.get_mut("tool_calls").and_then(|v| v.as_array_mut()) {
                            for tc in tcs {
                                let has_sig = tc
                                    .pointer("/extra_content/google/thought_signature")
                                    .and_then(|v| v.as_str())
                                    .map(|s| !s.is_empty())
                                    .unwrap_or(false);
                                if !has_sig {
                                    tc["extra_content"] = json!({
                                        "google": { "thought_signature": "skip_thought_signature_validator" }
                                    });
                                }
                            }
                        }
                }
            }
    }
    out
}

/// Anthropic boş ya da yalnızca boşluktan oluşan metni reddeder.
const EMPTY_TEXT: &str = "…";

/// OpenAI Chat Completions isteğini Anthropic `/v1/messages` biçimine dönüştürür.
pub fn openai_to_anthropic_payload(payload: &Value) -> Value {
    let model = payload
        .get("model")
        .and_then(|v| v.as_str())
        .unwrap_or_else(|| default_model_for("anthropic"));
    let stream = payload.get("stream").and_then(|v| v.as_bool()).unwrap_or(false);
    let effort = payload
        .pointer("/chat_template_kwargs/reasoning_effort")
        .or_else(|| payload.get("reasoning_effort"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let uses_budget = claude_takes_thinking_budget(model);
    // Bütçeli modeller düşünme bölümünü araç sonucuyla birlikte geri ister. Geçmişte saklanmadığı için araç turları
    // düşünmeden sürer; aksi halde ilk araçtan sonraki istek 400 alır.
    let in_tool_loop = payload.pointer("/messages").and_then(Value::as_array).and_then(|m| m.last()).is_some_and(|m| m["role"] == "tool");
    let thinking_budget: Option<u64> = match effort.as_str() {
        _ if !uses_budget || in_tool_loop => None,
        "low" => Some(1024),
        "medium" => Some(2048),
        "high" => Some(4096),
        "xhigh" => Some(8192),
        _ => None,
    };
    let mut max_tokens = payload
        .get("max_tokens")
        .and_then(|v| v.as_u64())
        .unwrap_or(if uses_budget { 8192 } else { 32_000 });
    if let Some(b) = thinking_budget
        && max_tokens <= b {
            max_tokens = b + 4096;
        }

    let mut sys_parts: Vec<String> = Vec::new();
    let mut anth_msgs: Vec<Value> = Vec::new();
    let mut next_tc_id: usize = 0;
    let mut pending_tool_use_ids: std::collections::HashSet<String> = std::collections::HashSet::new();

    if let Some(msgs) = payload.get("messages").and_then(|v| v.as_array()) {
        for m in msgs {
            let role = m.get("role").and_then(|v| v.as_str()).unwrap_or("user");
            if role == "system" {
                let txt = extract_text_value(m.get("content"));
                if !txt.is_empty() {
                    sys_parts.push(txt);
                }
                continue;
            }
            if role == "tool" {
                let raw_id = m
                    .get("tool_call_id")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                let content = extract_text_value(m.get("content"));
                let block = if let Some(tid) = raw_id
                    && pending_tool_use_ids.contains(tid)
                {
                    json!({
                        "type": "tool_result",
                        "tool_use_id": tid,
                        "content": content
                    })
                } else {
                    json!({
                        "type": "text",
                        "text": format!("[tool_result ({}): {content}]", raw_id.unwrap_or("unknown"))
                    })
                };
                if let Some(last) = anth_msgs.last_mut()
                    && last.get("role").and_then(|v| v.as_str()) == Some("user")
                {
                    let mut merged = match last.get("content") {
                        Some(Value::Array(arr)) => arr.clone(),
                        Some(Value::String(s)) if !s.is_empty() => {
                            vec![json!({ "type": "text", "text": s })]
                        }
                        _ => Vec::new(),
                    };
                    merged.push(block);
                    last["content"] = Value::Array(merged);
                    continue;
                }
                anth_msgs.push(json!({ "role": "user", "content": [block] }));
                continue;
            }
            if role == "assistant" {
                let prev_is_assistant = anth_msgs
                    .last()
                    .and_then(|last| last.get("role"))
                    .and_then(|v| v.as_str())
                    == Some("assistant");
                if !prev_is_assistant {
                    pending_tool_use_ids.clear();
                }
                let mut blocks: Vec<Value> = Vec::new();
                let txt = extract_text_value(m.get("content"));
                if !txt.trim().is_empty() {
                    blocks.push(json!({ "type": "text", "text": txt }));
                }
                if let Some(tcs) = m.get("tool_calls").and_then(|v| v.as_array()) {
                    for tc in tcs {
                        let id = tc
                            .get("id")
                            .and_then(|v| v.as_str())
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string)
                            .unwrap_or_else(|| {
                                next_tc_id += 1;
                                format!("tc_{next_tc_id}")
                            });
                        let name = tc.pointer("/function/name").and_then(|v| v.as_str()).unwrap_or("");
                        let input: Value = match tc.pointer("/function/arguments") {
                            Some(Value::Object(map)) => Value::Object(map.clone()),
                            Some(Value::String(s)) => serde_json::from_str::<Value>(s)
                                .ok()
                                .filter(|v| v.is_object())
                                .unwrap_or_else(|| json!({})),
                            _ => json!({}),
                        };
                        pending_tool_use_ids.insert(id.clone());
                        blocks.push(json!({
                            "type": "tool_use",
                            "id": id,
                            "name": name,
                            "input": input
                        }));
                    }
                }
                if blocks.is_empty() {
                    blocks.push(json!({ "type": "text", "text": EMPTY_TEXT }));
                }
                if prev_is_assistant && let Some(last) = anth_msgs.last_mut() {
                    let mut merged = match last.get("content") {
                        Some(Value::Array(arr)) => arr.clone(),
                        Some(Value::String(s)) if !s.is_empty() => {
                            vec![json!({ "type": "text", "text": s })]
                        }
                        _ => Vec::new(),
                    };
                    merged.extend(blocks);
                    last["content"] = Value::Array(merged);
                } else {
                    anth_msgs.push(json!({ "role": "assistant", "content": blocks }));
                }
                continue;
            }
            // user message (supports multimodal image_url data URI)
            pending_tool_use_ids.clear();
            let content = match m.get("content") {
                Some(Value::Array(parts)) => {
                    let mut out_parts: Vec<Value> = Vec::new();
                    for p in parts {
                        let pt = p.get("type").and_then(|v| v.as_str()).unwrap_or("");
                        if pt == "text" {
                            let t = p.get("text").and_then(|v| v.as_str()).unwrap_or("");
                            if !t.trim().is_empty() {
                                out_parts.push(json!({ "type": "text", "text": t }));
                            }
                        } else if pt == "image_url" {
                            let url = p.pointer("/image_url/url").and_then(|v| v.as_str()).unwrap_or("");
                            if let Some(rest) = url.strip_prefix("data:")
                                && let Some((meta, b64)) = rest.split_once(";base64,") {
                                    out_parts.push(json!({
                                        "type": "image",
                                        "source": { "type": "base64", "media_type": meta, "data": b64 }
                                    }));
                                }
                        }
                    }
                    if out_parts.is_empty() {
                        out_parts.push(json!({ "type": "text", "text": EMPTY_TEXT }));
                    }
                    Value::Array(out_parts)
                }
                other => {
                    let t = extract_text_value(other);
                    if t.trim().is_empty() {
                        json!(EMPTY_TEXT)
                    } else {
                        json!(t)
                    }
                }
            };
            if let Some(last) = anth_msgs.last_mut()
                && last.get("role").and_then(|v| v.as_str()) == Some("user")
            {
                let mut merged = match last.get("content") {
                    Some(Value::Array(arr)) => arr.clone(),
                    Some(Value::String(s)) if !s.is_empty() => {
                        vec![json!({ "type": "text", "text": s })]
                    }
                    _ => Vec::new(),
                };
                match content {
                    Value::Array(parts) => merged.extend(parts),
                    Value::String(s) if !s.is_empty() => {
                        merged.push(json!({ "type": "text", "text": s }));
                    }
                    _ => {}
                }
                if merged.is_empty() {
                    merged.push(json!({ "type": "text", "text": "" }));
                }
                last["content"] = Value::Array(merged);
            } else {
                anth_msgs.push(json!({ "role": "user", "content": content }));
            }
        }
    }
    if anth_msgs
        .first()
        .and_then(|m| m.get("role"))
        .and_then(|v| v.as_str())
        == Some("assistant")
    {
        anth_msgs.insert(0, json!({ "role": "user", "content": "[bağlam devamı]" }));
    }

    let mut req = json!({
        "model": model,
        "max_tokens": max_tokens,
        "stream": stream,
        "messages": anth_msgs
    });
    if let Some(budget) = thinking_budget {
        req["thinking"] = json!({ "type": "enabled", "budget_tokens": budget });
    }
    if !uses_budget {
        let level = match effort.as_str() {
            "off" | "none" => Some("low"),
            // "xhigh" Opus 4.7 ile geldi.
            "xhigh" if model.contains("-4-6") => Some("high"),
            "low" | "medium" | "high" | "xhigh" => Some(effort.as_str()),
            _ => None,
        };
        if let Some(level) = level {
            req["output_config"] = json!({ "effort": level });
            if !matches!(effort.as_str(), "off" | "none") {
                req["thinking"] = json!({ "type": "adaptive", "display": "summarized" });
            }
        }
    }
    if !sys_parts.is_empty() {
        req["system"] = json!(sys_parts.join("\n\n"));
    }
    if let Some(tools) = payload.get("tools").and_then(|v| v.as_array()) {
        let anth_tools: Vec<Value> = tools
            .iter()
            .filter_map(|t| {
                let f = t.get("function")?;
                Some(json!({
                    "name": f.get("name")?.as_str()?,
                    "description": f.get("description").and_then(|v| v.as_str()).unwrap_or(""),
                    "input_schema": f.get("parameters").cloned().unwrap_or_else(|| json!({ "type": "object", "properties": {} }))
                }))
            })
            .collect();
        if !anth_tools.is_empty() {
            req["tools"] = Value::Array(anth_tools);
            if payload["tool_choice"] == "none" {
                req["tool_choice"] = json!({ "type": "none" });
            }
        }
    }
    req
}

fn extract_text_value(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(arr)) => arr
            .iter()
            .filter_map(|x| x.get("text").and_then(|t| t.as_str()))
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

/// Anthropic SSE akışını OpenAI `/v1/chat/completions` SSE chunk biçimine çevirir.
fn anthropic_sse_to_openai_stream(upstream: ChatByteStream) -> ChatByteStream {
    struct State {
        upstream: ChatByteStream,
        buf: Vec<u8>,
        tool_idx_by_block: std::collections::HashMap<usize, usize>,
        next_tool_idx: usize,
        input_tokens: Option<u64>,
        cached_tokens: Option<u64>,
        done_sent: bool,
        message_stop_seen: bool,
        eof_flushed: bool,
    }

    fn process_sse_line(line_bytes: &[u8], st: &mut State) -> Option<Bytes> {
        let line = String::from_utf8_lossy(line_bytes).trim().to_string();
        let data = line.strip_prefix("data:")?.trim();
        let ev = serde_json::from_str::<Value>(data).ok()?;
        let ev_type = ev.get("type").and_then(|v| v.as_str()).unwrap_or("");
        match ev_type {
            "message_start" => {
                if let Some(inp) = ev
                    .pointer("/message/usage/input_tokens")
                    .and_then(|v| v.as_u64())
                {
                    st.input_tokens = Some(inp);
                }
                if let Some(cached) = ev
                    .pointer("/message/usage/cache_read_input_tokens")
                    .and_then(|v| v.as_u64())
                {
                    st.cached_tokens = Some(cached);
                }
                None
            }
            "content_block_start" => {
                let idx = ev.get("index").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
                if ev.pointer("/content_block/type").and_then(|v| v.as_str()) == Some("tool_use") {
                    let tc_idx = st.next_tool_idx;
                    st.next_tool_idx += 1;
                    st.tool_idx_by_block.insert(idx, tc_idx);
                    let id = ev.pointer("/content_block/id").and_then(|v| v.as_str()).unwrap_or("tc_0");
                    let name = ev.pointer("/content_block/name").and_then(|v| v.as_str()).unwrap_or("");
                    let chunk = json!({
                        "choices": [{
                            "index": 0,
                            "delta": {
                                "tool_calls": [{
                                    "index": tc_idx,
                                    "id": id,
                                    "type": "function",
                                    "function": { "name": name, "arguments": "" }
                                }]
                            }
                        }]
                    });
                    Some(Bytes::from(format!("data: {chunk}\n\n")))
                } else {
                    None
                }
            }
            "content_block_delta" => {
                let idx = ev.get("index").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
                let dtype = ev.pointer("/delta/type").and_then(|v| v.as_str()).unwrap_or("");
                if dtype == "text_delta" {
                    let txt = ev.pointer("/delta/text").and_then(|v| v.as_str()).unwrap_or("");
                    let chunk = json!({ "choices": [{ "index": 0, "delta": { "content": txt } }] });
                    Some(Bytes::from(format!("data: {chunk}\n\n")))
                } else if dtype == "thinking_delta" {
                    let txt = ev.pointer("/delta/thinking").and_then(|v| v.as_str()).unwrap_or("");
                    let chunk = json!({ "choices": [{ "index": 0, "delta": { "reasoning_content": txt } }] });
                    Some(Bytes::from(format!("data: {chunk}\n\n")))
                } else if dtype == "input_json_delta" {
                    let &tc_idx = st.tool_idx_by_block.get(&idx)?;
                    let part = ev.pointer("/delta/partial_json").and_then(|v| v.as_str()).unwrap_or("");
                    let chunk = json!({
                        "choices": [{
                            "index": 0,
                            "delta": {
                                "tool_calls": [{
                                    "index": tc_idx,
                                    "function": { "arguments": part }
                                }]
                            }
                        }]
                    });
                    Some(Bytes::from(format!("data: {chunk}\n\n")))
                } else {
                    None
                }
            }
            "message_delta" => {
                let stop_reason = ev
                    .pointer("/delta/stop_reason")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let finish_reason = match stop_reason {
                    "tool_use" => Some("tool_calls"),
                    "max_tokens" => Some("length"),
                    "end_turn" | "stop_sequence" => Some("stop"),
                    other if !other.is_empty() => Some(other),
                    _ => None,
                };
                let output_tokens = ev.pointer("/usage/output_tokens").and_then(|v| v.as_u64());
                if finish_reason.is_some() || output_tokens.is_some() || st.input_tokens.is_some() {
                    let mut chunk = json!({
                        "choices": [{
                            "index": 0,
                            "delta": {},
                            "finish_reason": finish_reason
                        }]
                    });
                    if output_tokens.is_some() || st.input_tokens.is_some() {
                        let mut usage = serde_json::Map::new();
                        if let Some(inp) = st.input_tokens {
                            usage.insert("prompt_tokens".into(), json!(inp));
                        }
                        if let Some(out) = output_tokens {
                            usage.insert("completion_tokens".into(), json!(out));
                        }
                        let total = st.input_tokens.unwrap_or(0).saturating_add(output_tokens.unwrap_or(0));
                        usage.insert("total_tokens".into(), json!(total));
                        if let Some(cached) = st.cached_tokens {
                            usage.insert(
                                "prompt_tokens_details".into(),
                                json!({ "cached_tokens": cached }),
                            );
                        }
                        chunk["usage"] = Value::Object(usage);
                    }
                    Some(Bytes::from(format!("data: {chunk}\n\n")))
                } else {
                    None
                }
            }
            "error" => {
                let raw_msg = ev
                    .pointer("/error/message")
                    .and_then(|v| v.as_str())
                    .or_else(|| ev.get("message").and_then(|v| v.as_str()))
                    .unwrap_or("Anthropic stream error");
                let msg = redact_error_secrets(raw_msg, "");
                let etype = ev
                    .pointer("/error/type")
                    .and_then(|v| v.as_str())
                    .unwrap_or("api_error");
                let chunk = json!({
                    "error": {
                        "message": msg,
                        "type": etype
                    }
                });
                Some(Bytes::from(format!("data: {chunk}\n\n")))
            }
            // Uzun düşünmede tek işaret budur; iletilmezse sohbet modeli yanıt vermiyor sayıp keser.
            "ping" => Some(Bytes::from_static(b": ping\n\n")),
            "message_stop" => {
                st.message_stop_seen = true;
                st.done_sent = true;
                Some(Bytes::from_static(b"data: [DONE]\n\n"))
            }
            _ => None,
        }
    }

    let st = State {
        upstream,
        buf: Vec::new(),
        tool_idx_by_block: std::collections::HashMap::new(),
        next_tool_idx: 0,
        input_tokens: None,
        cached_tokens: None,
        done_sent: false,
        message_stop_seen: false,
        eof_flushed: false,
    };

    Box::pin(stream::unfold(st, |mut st| async move {
        loop {
            while let Some(nl) = st.buf.iter().position(|&b| b == b'\n') {
                let line_bytes: Vec<u8> = st.buf.drain(..=nl).collect();
                if let Some(out) = process_sse_line(&line_bytes, &mut st) {
                    return Some((Ok(out), st));
                }
            }
            const MAX_SSE_LINE_BYTES: usize = 4 * 1024 * 1024;
            if st.done_sent {
                return None;
            }
            if st.eof_flushed {
                if !st.message_stop_seen {
                    st.message_stop_seen = true;
                    let chunk = json!({
                        "error": {
                            "message": "Anthropic akışı message_stop olmadan kesildi",
                            "type": "stream_truncated"
                        }
                    });
                    return Some((Ok(Bytes::from(format!("data: {chunk}\n\n"))), st));
                }
                st.done_sent = true;
                return Some((Ok(Bytes::from_static(b"data: [DONE]\n\n")), st));
            }
            match tokio::time::timeout(REPLY_TIMEOUT, st.upstream.next()).await {
                Ok(Some(Ok(bytes))) => {
                    if st.buf.len().saturating_add(bytes.len()) > MAX_SSE_LINE_BYTES {
                        st.buf.clear();
                        st.done_sent = true;
                        let chunk = json!({
                            "error": {
                                "message": "Anthropic SSE satır tamponu 4 MB üst sınırını aştı",
                                "type": "stream_buffer_overflow"
                            }
                        });
                        return Some((Ok(Bytes::from(format!("data: {chunk}\n\n"))), st));
                    }
                    st.buf.extend_from_slice(&bytes);
                }
                Ok(Some(Err(e))) => {
                    st.done_sent = true;
                    return Some((Err(e), st));
                }
                Ok(None) => {
                    st.eof_flushed = true;
                    if !st.buf.is_empty() {
                        let rem = std::mem::take(&mut st.buf);
                        if let Some(out) = process_sse_line(&rem, &mut st) {
                            return Some((Ok(out), st));
                        }
                    }
                }
                Err(_) => {
                    st.done_sent = true;
                    let chunk = json!({
                        "error": {
                            "message": "Anthropic SSE akışı boşta kalma zaman aşımına uğradı",
                            "type": "stream_idle_timeout"
                        }
                    });
                    return Some((Ok(Bytes::from(format!("data: {chunk}\n\n"))), st));
                }
            }
        }
    }))
}

/// Bulut akış isteği hatası: gerçek HTTP durum kodunu (varsa) tip-güvenli olarak taşır.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloudStreamError {
    pub status: Option<u16>,
    pub message: String,
}

impl CloudStreamError {
    pub fn new(status: Option<u16>, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for CloudStreamError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for CloudStreamError {}

fn parse_retry_after_delay(resp: &reqwest::Response) -> Option<Duration> {
    let raw = resp.headers().get(header::RETRY_AFTER)?.to_str().ok()?.trim();
    let secs = raw.parse::<u64>().ok()?;
    Some(Duration::from_secs(secs.min(10)))
}

async fn send_with_retry<F>(build_req: F) -> Result<reqwest::Response, reqwest::Error>
where
    F: Fn() -> reqwest::RequestBuilder,
{
    let mut attempt = 0u32;
    loop {
        let resp = build_req().send().await?;
        let status = resp.status().as_u16();
        let retryable = status == 429 || matches!(status, 500 | 502 | 503 | 504);
        if retryable && attempt < 2 {
            let delay = parse_retry_after_delay(&resp)
                .unwrap_or_else(|| Duration::from_millis(400 * (1u64 << attempt)));
            attempt += 1;
            tokio::time::sleep(delay).await;
            continue;
        }
        return Ok(resp);
    }
}

/// Akışın başlaması için beklenen en uzun süre. Akış başladıktan sonra toplam süre sınırı yoktur; sessizliği okuyan
/// taraf izler.
const STREAM_START_TIMEOUT: Duration = Duration::from_secs(if cfg!(test) { 2 } else { 120 });
/// Uzun düşünen model akış içinde de, tek parça yanıtta da dakikalarca sessiz kalabilir.
const REPLY_TIMEOUT: Duration = Duration::from_secs(300);

async fn start_stream<F>(build_req: F, api_key: &str) -> Result<reqwest::Response, CloudStreamError>
where
    F: Fn() -> reqwest::RequestBuilder,
{
    let failed = |status, message| Err(CloudStreamError::new(status, message));
    let resp = match tokio::time::timeout(STREAM_START_TIMEOUT, send_with_retry(build_req)).await {
        Ok(Ok(resp)) => resp,
        Ok(Err(e)) => return failed(None, format!("bağlantı hatası: {}", redact_error_secrets(&e.to_string(), api_key))),
        Err(_) => return failed(None, format!("bağlantı hatası: {} sn içinde yanıt gelmedi", STREAM_START_TIMEOUT.as_secs())),
    };
    let status = resp.status();
    if status.is_success() {
        return Ok(resp);
    }
    let body = tokio::time::timeout(Duration::from_secs(20), read_cloud_body_bounded(resp, 1024 * 1024)).await;
    let body: String = redact_error_secrets(&body.ok().and_then(Result::ok).unwrap_or_default(), api_key).chars().take(400).collect();
    failed(Some(status.as_u16()), format!("HTTP {status}: {body}"))
}

/// Seçili bulut sağlayıcıya streaming sohbet isteği gönderir (tüm sağlayıcılar OpenAI SSE akışı döndürür).
pub async fn send_cloud_chat_stream(
    _http: &Client,
    cfg: &CloudProviderConfig,
    payload: &Value,
) -> Result<ChatByteStream, CloudStreamError> {
    let base = cfg.resolved_base_url();
    #[cfg(feature = "test-allow-local-cloud")]
    let url_ok = validate_cloud_base_url_async(&base, &cfg.provider)
        .await
        .map(|_| ())
        .or_else(|e| {
            if base.starts_with("http://127.0.0.1:") {
                Ok(())
            } else {
                Err(e)
            }
        });
    #[cfg(not(feature = "test-allow-local-cloud"))]
    let url_ok = validate_cloud_base_url_async(&base, &cfg.provider).await.map(|_| ());
    if let Err(e) = url_ok {
        return Err(CloudStreamError::new(
            None,
            format!("{} için geçersiz Base URL: {e}", cfg.name),
        ));
    }
    let http = cloud_http_client().map_err(|e| CloudStreamError::new(None, e))?;
    if cfg.api_key.trim().is_empty() {
        return Err(CloudStreamError::new(
            None,
            format!("{} için API anahtarı tanımlı değil.", cfg.name),
        ));
    }

    if cfg.provider.eq_ignore_ascii_case("anthropic") {
        let anth_payload = openai_to_anthropic_payload(payload);
        let request = || {
            http.post(format!("{base}/messages"))
                .header("x-api-key", cfg.api_key.trim())
                .header("anthropic-version", "2023-06-01")
                .header(header::ACCEPT, "text/event-stream")
                .json(&anth_payload)
        };
        let resp = start_stream(request, &cfg.api_key).await.map_err(|e| CloudStreamError::new(e.status, format!("Anthropic {}", e.message)))?;
        return Ok(anthropic_sse_to_openai_stream(Box::pin(resp.bytes_stream())));
    }

    let clean = sanitize_openai_cloud_payload(payload, &cfg.provider);
    let request = || {
        http.post(format!("{base}/chat/completions"))
            .bearer_auth(cfg.api_key.trim())
            .header(header::ACCEPT, "text/event-stream")
            .json(&clean)
    };
    let resp = start_stream(request, &cfg.api_key).await.map_err(|e| CloudStreamError::new(e.status, format!("{} {}", cfg.name, e.message)))?;
    Ok(Box::pin(resp.bytes_stream()))
}

/// Bulut hata gövdelerinde yankılanabilecek API anahtarlarını ve Bearer token'larını maskeler.
pub fn redact_error_secrets(text: &str, api_key: &str) -> String {
    let mut out = text.to_string();
    let trimmed_key = api_key.trim();
    if trimmed_key.len() >= 6 && out.contains(trimmed_key) {
        out = out.replace(trimmed_key, "[REDACTED_KEY]");
    }

    // Büyük/küçük harf duyarsız `Bearer <token>` maskeleme
    let mut cursor = 0usize;
    while cursor < out.len() {
        let rest_bytes = out.as_bytes();
        let mut found_pos = None;
        for i in cursor..rest_bytes.len() {
            if out.is_char_boundary(i) && rest_bytes.get(i..i + 7).is_some_and(|word| word.eq_ignore_ascii_case(b"bearer ")) {
                found_pos = Some(i);
                break;
            }
        }
        let Some(start) = found_pos else {
            break;
        };
        let token_start = start + 7;
        let rest = &out[token_start..];
        let token_len = rest
            .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ',' | '}' | ']' | ')' | ';'))
            .unwrap_or(rest.len());
        if token_len >= 8 {
            let replacement = "Bearer [REDACTED]";
            out.replace_range(start..token_start + token_len, replacement);
            cursor = start + replacement.len();
        } else {
            cursor = token_start + token_len;
        }
    }

    for (prefix, require_word_boundary) in [
        ("sk-ant-", true),
        ("sk-proj-", true),
        ("sk-", true),
        ("AIza", true),
        ("gsk_", true),
        ("xai-", true),
        ("hf_", true),
        ("pplx-", true),
        ("mns_", true),
        ("jvs_", true),
        ("eyJ", true),
    ] {
        let mut c = 0usize;
        while let Some(rel) = out[c..].find(prefix) {
            let start = c + rel;
            if require_word_boundary && start > 0 {
                let prev = out.as_bytes()[start - 1];
                if prev.is_ascii_alphanumeric() || prev == b'_' || prev == b'-' {
                    c = start + prefix.len();
                    continue;
                }
            }
            let rest = &out[start..];
            let token_len = rest
                .find(|ch: char| ch.is_whitespace() || matches!(ch, '"' | '\'' | ',' | '}' | ']' | ')' | ';'))
                .unwrap_or(rest.len());
            if token_len >= prefix.len() + 8 {
                let replacement = "[REDACTED_KEY]";
                out.replace_range(start..start + token_len, replacement);
                c = start + replacement.len();
            } else {
                c = start + token_len.max(prefix.len());
            }
        }
    }
    out
}

/// Tek seferlik (non-streaming) bulut sohbet tamamlama (alt-ajan, özetleme ve canlı bağlantı testi için).
pub async fn send_cloud_chat_once(
    _http: &Client,
    cfg: &CloudProviderConfig,
    payload: &Value,
) -> Result<Value, String> {
    let base = cfg.resolved_base_url();
    #[cfg(feature = "test-allow-local-cloud")]
    let url_ok = validate_cloud_base_url_async(&base, &cfg.provider)
        .await
        .map(|_| ())
        .or_else(|e| {
            if base.starts_with("http://127.0.0.1:") {
                Ok(())
            } else {
                Err(e)
            }
        });
    #[cfg(not(feature = "test-allow-local-cloud"))]
    let url_ok = validate_cloud_base_url_async(&base, &cfg.provider).await.map(|_| ());
    url_ok.map_err(|e| format!("{} için geçersiz Base URL: {e}", cfg.name))?;
    let http = cloud_http_client()?;
    if cfg.api_key.trim().is_empty() {
        return Err(format!("{} için API anahtarı tanımlı değil.", cfg.name));
    }

    if cfg.provider.eq_ignore_ascii_case("anthropic") {
        let mut anth_payload = openai_to_anthropic_payload(payload);
        anth_payload["stream"] = json!(false);
        let resp = send_with_retry(|| {
            http.post(format!("{base}/messages"))
                .header("x-api-key", cfg.api_key.trim())
                .header("anthropic-version", "2023-06-01")
                .json(&anth_payload)
                .timeout(REPLY_TIMEOUT)
        })
        .await
        .map_err(|e| format!("Anthropic bağlantı hatası: {}", redact_error_secrets(&e.to_string(), &cfg.api_key)))?;
        let st = resp.status();
        let raw_body = read_cloud_body_bounded(resp, 8 * 1024 * 1024)
            .await
            .map_err(|e| format!("Anthropic yanıt okuma hatası: {}", redact_error_secrets(&e, &cfg.api_key)))?;
        if !st.is_success() {
            let snippet: String = redact_error_secrets(&raw_body, &cfg.api_key).chars().take(400).collect();
            return Err(format!("Anthropic HTTP {st}: {snippet}"));
        }
        let val: Value =
            serde_json::from_str(&raw_body).map_err(|e| {
                let snippet: String = redact_error_secrets(&raw_body, &cfg.api_key).chars().take(200).collect();
                format!("Anthropic JSON hatası: {e} ({snippet})")
            })?;
        return Ok(anthropic_reply_to_openai(&val));
    }

    let mut clean = sanitize_openai_cloud_payload(payload, &cfg.provider);
    clean["stream"] = json!(false);
    let resp = send_with_retry(|| {
        http.post(format!("{base}/chat/completions"))
            .bearer_auth(cfg.api_key.trim())
            .json(&clean)
            .timeout(REPLY_TIMEOUT)
    })
    .await
    .map_err(|e| format!("{} bağlantı hatası: {}", cfg.name, redact_error_secrets(&e.to_string(), &cfg.api_key)))?;
    let st = resp.status();
    let raw_body = read_cloud_body_bounded(resp, 8 * 1024 * 1024)
        .await
        .map_err(|e| format!("{} yanıt okuma hatası: {}", cfg.name, redact_error_secrets(&e, &cfg.api_key)))?;
    if !st.is_success() {
        let snippet: String = redact_error_secrets(&raw_body, &cfg.api_key).chars().take(400).collect();
        return Err(format!("{} HTTP {st}: {snippet}", cfg.name));
    }
    let val: Value = serde_json::from_str(&raw_body)
        .map_err(|e| {
            let snippet: String = redact_error_secrets(&raw_body, &cfg.api_key).chars().take(200).collect();
            format!("{} JSON hatası: {e} ({snippet})", cfg.name)
        })?;
    Ok(val)
}

/// Anthropic'in tek parça yanıtı; araç çağrıları ve bitiş nedeni de taşınır.
fn anthropic_reply_to_openai(val: &Value) -> Value {
    let text = val
        .get("content")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|b| b.get("text").and_then(|t| t.as_str()))
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default();
    let calls: Vec<Value> = val["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|b| b["type"] == "tool_use")
        .map(|b| json!({ "id": b["id"], "type": "function", "function": { "name": b["name"], "arguments": b["input"].to_string() } }))
        .collect();
    let finish = match val["stop_reason"].as_str() {
        Some("max_tokens") => "length",
        Some("tool_use") => "tool_calls",
        _ => "stop",
    };
    let mut out = json!({ "choices": [{ "message": { "role": "assistant", "content": text }, "finish_reason": finish }] });
    if !calls.is_empty() {
        out["choices"][0]["message"]["tool_calls"] = json!(calls);
    }
    if let Some(u) = val.get("usage") {
        let prompt_tokens = u.get("input_tokens").and_then(|v| v.as_u64()).unwrap_or(0);
        let completion_tokens = u.get("output_tokens").and_then(|v| v.as_u64()).unwrap_or(0);
        out["usage"] = json!({
            "prompt_tokens": prompt_tokens,
            "completion_tokens": completion_tokens,
            "total_tokens": prompt_tokens.saturating_add(completion_tokens)
        });
    }
    out
}

async fn read_cloud_body_bounded(resp: reqwest::Response, max_bytes: usize) -> Result<String, String> {
    if let Some(len) = resp.content_length()
        && len > max_bytes as u64
    {
        return Err(format!("Yanıt gövdesi boyut sınırını aştı ({len} > {max_bytes} bayt)"));
    }
    let mut out = Vec::new();
    let mut stream = resp.bytes_stream();
    use futures_util::StreamExt;
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| format!("Akış okuma hatası: {e}"))?;
        if out.len().saturating_add(chunk.len()) > max_bytes {
            return Err(format!("Yanıt gövdesi boyut sınırını aştı (> {max_bytes} bayt)"));
        }
        out.extend_from_slice(&chunk);
    }
    Ok(String::from_utf8_lossy(&out).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn openai_to_anthropic_converts_system_tools_and_tool_results() {
        let openai_req = json!({
            "model": "claude-sonnet-4-20250514",
            "stream": true,
            "messages": [
                { "role": "system", "content": "Kurallar" },
                { "role": "user", "content": "Dosyayı oku" },
                {
                    "role": "assistant",
                    "content": "",
                    "tool_calls": [{
                        "id": "call_1",
                        "type": "function",
                        "function": { "name": "read_file", "arguments": "{\"path\":\"a.txt\"}" }
                    }]
                },
                { "role": "tool", "tool_call_id": "call_1", "content": "merhaba" }
            ],
            "tools": [{
                "type": "function",
                "function": {
                    "name": "read_file",
                    "description": "Dosya okur",
                    "parameters": { "type": "object", "properties": { "path": { "type": "string" } } }
                }
            }]
        });
        let anth = openai_to_anthropic_payload(&openai_req);
        assert_eq!(anth["system"], json!("Kurallar"));
        assert_eq!(anth["tools"][0]["name"], json!("read_file"));
        assert!(anth["tools"][0]["input_schema"].is_object());
        assert_eq!(anth["messages"][1]["content"][0]["type"], json!("tool_use"));
        assert_eq!(anth["messages"][2]["content"][0]["type"], json!("tool_result"));
    }

    #[test]
    fn sanitize_gemini_adds_thought_signature_fallback_and_preserves_existing() {
        let payload = json!({
            "model": "gemini-3.5-flash-lite",
            "cache_prompt": true,
            "chat_template_kwargs": { "enable_thinking": true },
            "messages": [
                { "role": "user", "content": "test" },
                {
                    "role": "assistant",
                    "content": null,
                    "tool_calls": [
                        {
                            "id": "call_1",
                            "type": "function",
                            "function": { "name": "todo_yonet", "arguments": "{}" }
                        },
                        {
                            "id": "call_2",
                            "type": "function",
                            "function": { "name": "read_file", "arguments": "{}" },
                            "extra_content": { "google": { "thought_signature": "real_sig_abc" } }
                        }
                    ]
                },
                { "role": "tool", "tool_call_id": "call_1", "content": "ok" },
                { "role": "tool", "tool_call_id": "call_2", "content": "ok" }
            ]
        });
        let out = sanitize_openai_cloud_payload(&payload, "gemini");
        assert!(out.get("cache_prompt").is_none());
        assert!(out.get("chat_template_kwargs").is_none());
        assert_eq!(
            out["messages"][1]["tool_calls"][0]["extra_content"]["google"]["thought_signature"],
            json!("skip_thought_signature_validator")
        );
        assert_eq!(
            out["messages"][1]["tool_calls"][1]["extra_content"]["google"]["thought_signature"],
            json!("real_sig_abc")
        );

        let high_gem = json!({
            "model": "gemini-3.5-flash-lite",
            "chat_template_kwargs": { "reasoning_effort": "xhigh" },
            "messages": [{ "role": "user", "content": "hi" }]
        });
        assert_eq!(
            sanitize_openai_cloud_payload(&high_gem, "gemini")["reasoning_effort"],
            json!("high")
        );

        let gpt4o = json!({
            "model": "gpt-4o",
            "chat_template_kwargs": { "reasoning_effort": "xhigh" },
            "messages": [{ "role": "user", "content": "hi" }]
        });
        assert!(sanitize_openai_cloud_payload(&gpt4o, "openai").get("reasoning_effort").is_none());

        let anth_think = openai_to_anthropic_payload(&json!({
            "model": "claude-sonnet-4-20250514",
            "chat_template_kwargs": { "reasoning_effort": "xhigh" },
            "messages": [{ "role": "user", "content": "hi" }]
        }));
        assert_eq!(anth_think["thinking"]["budget_tokens"], json!(8192));
        assert!(anth_think["max_tokens"].as_u64().unwrap() > 8192);
    }

    #[tokio::test]
    async fn anthropic_sse_adapter_emits_openai_text_thinking_and_tool_calls() {
        let raw_sse = concat!(
            "event: content_block_delta\n",
            "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"thinking_delta\",\"thinking\":\"dusunce\"}}\n\n",
            "event: content_block_delta\n",
            "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"Selam\"}}\n\n",
            "event: content_block_start\n",
            "data: {\"type\":\"content_block_start\",\"index\":1,\"content_block\":{\"type\":\"tool_use\",\"id\":\"tu_1\",\"name\":\"read_file\"}}\n\n",
            "event: content_block_delta\n",
            "data: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"{\\\"path\\\":\\\"a.rs\\\"}\"}}\n\n",
            "event: message_stop\n",
            "data: {\"type\":\"message_stop\"}\n\n"
        );
        let upstream: ChatByteStream = Box::pin(stream::iter(vec![Ok(Bytes::from(raw_sse))]));
        let mut out_stream = anthropic_sse_to_openai_stream(upstream);
        let mut collected = String::new();
        while let Some(Ok(b)) = out_stream.next().await {
            collected.push_str(&String::from_utf8_lossy(&b));
        }
        assert!(collected.contains("\"reasoning_content\":\"dusunce\""));
        assert!(collected.contains("\"content\":\"Selam\""));
        assert!(collected.contains("\"name\":\"read_file\""));
        assert!(collected.contains("data: [DONE]"));
    }

    #[test]
    fn sanitize_strips_top_level_reasoning_effort_for_unsupported_providers_and_preserves_supported() {
        // OpenAI gpt-4o: üst düzey "none" ve "high" kesinlikle sızmamalı
        let gpt4o_none = json!({
            "model": "gpt-4o",
            "reasoning_effort": "none",
            "messages": [{ "role": "user", "content": "hi" }]
        });
        assert!(sanitize_openai_cloud_payload(&gpt4o_none, "openai").get("reasoning_effort").is_none());

        let gpt4o_high = json!({
            "model": "gpt-4o",
            "reasoning_effort": "high",
            "messages": [{ "role": "user", "content": "hi" }]
        });
        assert!(sanitize_openai_cloud_payload(&gpt4o_high, "openai").get("reasoning_effort").is_none());

        // Cloudflare Workers AI ve özel uç: üst düzey reasoning_effort sızmamalı
        let cf = json!({
            "model": "@cf/meta/llama-3.3-70b-instruct-fp8-fast",
            "reasoning_effort": "medium",
            "messages": [{ "role": "user", "content": "hi" }]
        });
        assert!(sanitize_openai_cloud_payload(&cf, "cloudflare").get("reasoning_effort").is_none());

        let custom = json!({
            "model": "my-model",
            "reasoning_effort": "low",
            "messages": [{ "role": "user", "content": "hi" }]
        });
        assert!(sanitize_openai_cloud_payload(&custom, "custom").get("reasoning_effort").is_none());

        // Gemini ve OpenAI o3: desteklenen efor korunmalı (xhigh -> high), "none" kaldırılmalı
        let gem_top = json!({
            "model": "gemini-3.5-flash-lite",
            "reasoning_effort": "xhigh",
            "messages": [{ "role": "user", "content": "hi" }]
        });
        assert_eq!(sanitize_openai_cloud_payload(&gem_top, "gemini")["reasoning_effort"], json!("high"));

        let gem_none = json!({
            "model": "gemini-3.5-flash-lite",
            "reasoning_effort": "none",
            "messages": [{ "role": "user", "content": "hi" }]
        });
        assert!(sanitize_openai_cloud_payload(&gem_none, "gemini").get("reasoning_effort").is_none());

        let o3 = json!({
            "model": "o3-mini",
            "reasoning_effort": "medium",
            "messages": [{ "role": "user", "content": "hi" }]
        });
        assert_eq!(sanitize_openai_cloud_payload(&o3, "openai")["reasoning_effort"], json!("medium"));

        // Anthropic: üst düzey reasoning_effort okunmalı
        let anth = openai_to_anthropic_payload(&json!({
            "model": "claude-sonnet-4-20250514",
            "reasoning_effort": "high",
            "messages": [{ "role": "user", "content": "hi" }]
        }));
        assert_eq!(anth["thinking"]["budget_tokens"], json!(4096));
        assert!(anth["max_tokens"].as_u64().unwrap() > 4096);
    }

    #[tokio::test]
    async fn anthropic_sse_adapter_emits_message_delta_finish_reason_usage_and_error() {
        let raw_sse = concat!(
            "event: message_delta\n",
            "data: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"tool_use\"},\"usage\":{\"output_tokens\":42}}\n\n",
            "event: message_delta\n",
            "data: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"max_tokens\"},\"usage\":{\"output_tokens\":100}}\n\n",
            "event: message_delta\n",
            "data: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"}}\n\n",
            "event: error\n",
            "data: {\"type\":\"error\",\"error\":{\"type\":\"overloaded_error\",\"message\":\"Overloaded\"}}\n\n",
            "event: message_stop\n",
            "data: {\"type\":\"message_stop\"}\n\n"
        );
        let upstream: ChatByteStream = Box::pin(stream::iter(vec![Ok(Bytes::from(raw_sse))]));
        let mut out_stream = anthropic_sse_to_openai_stream(upstream);
        let mut collected = String::new();
        while let Some(Ok(b)) = out_stream.next().await {
            collected.push_str(&String::from_utf8_lossy(&b));
        }
        assert!(collected.contains("\"finish_reason\":\"tool_calls\""), "{collected}");
        assert!(collected.contains("\"completion_tokens\":42"), "{collected}");
        assert!(collected.contains("\"finish_reason\":\"length\""), "{collected}");
        assert!(collected.contains("\"completion_tokens\":100"), "{collected}");
        assert!(collected.contains("\"finish_reason\":\"stop\""), "{collected}");
        assert!(collected.contains("\"message\":\"Overloaded\""), "{collected}");
        assert!(collected.contains("\"type\":\"overloaded_error\""), "{collected}");
        assert!(collected.contains("data: [DONE]"), "{collected}");
    }

    #[tokio::test]
    async fn anthropic_sse_adapter_preserves_message_start_prompt_and_cache_tokens() {
        let raw_sse = concat!(
            "event: message_start\n",
            "data: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":512,\"cache_read_input_tokens\":384}}}\n\n",
            "event: content_block_delta\n",
            "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"Merhaba\"}}\n\n",
            "event: message_delta\n",
            "data: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"},\"usage\":{\"output_tokens\":24}}\n\n",
            "event: message_stop\n",
            "data: {\"type\":\"message_stop\"}\n\n"
        );
        let upstream: ChatByteStream = Box::pin(stream::iter(vec![Ok(Bytes::from(raw_sse))]));
        let mut out_stream = anthropic_sse_to_openai_stream(upstream);
        let mut collected = String::new();
        while let Some(Ok(b)) = out_stream.next().await {
            collected.push_str(&String::from_utf8_lossy(&b));
        }
        assert!(collected.contains("\"prompt_tokens\":512"), "{collected}");
        assert!(collected.contains("\"completion_tokens\":24"), "{collected}");
        assert!(collected.contains("\"total_tokens\":536"), "{collected}");
        assert!(collected.contains("\"cached_tokens\":384"), "{collected}");
    }

    #[test]
    fn openai_to_anthropic_merges_consecutive_user_and_tool_messages() {
        let req = openai_to_anthropic_payload(&json!({
            "model": "claude-sonnet-4-20250514",
            "messages": [
                { "role": "user", "content": "ilk soru" },
                { "role": "user", "content": "ikinci ek" },
                { "role": "assistant", "content": "araç çağırıyorum", "tool_calls": [{ "id": "tc1", "function": { "name": "ls", "arguments": "{}" } }] },
                { "role": "tool", "tool_call_id": "tc1", "content": "dosya.txt" },
                { "role": "user", "content": "devam et" }
            ]
        }));
        let msgs = req["messages"].as_array().unwrap();
        assert_eq!(msgs.len(), 3, "ardışık user ve tool+user birleşmeli: {msgs:?}");
        assert_eq!(msgs[0]["role"], "user");
        assert_eq!(msgs[1]["role"], "assistant");
        assert_eq!(msgs[2]["role"], "user");
        let last_blocks = msgs[2]["content"].as_array().unwrap();
        assert_eq!(last_blocks.len(), 2);
        assert_eq!(last_blocks[0]["type"], "tool_result");
        assert_eq!(last_blocks[1]["type"], "text");
    }

    #[test]
    fn cloudflare_account_id_validation_blocks_path_injection() {
        assert!(is_valid_cloudflare_account_id("a1b2c3d4e5f60718293a4b5c6d7e8f90"));
        assert!(!is_valid_cloudflare_account_id("../admin"));
        assert!(!is_valid_cloudflare_account_id("abc?foo=bar"));
        assert!(!is_valid_cloudflare_account_id("abc@evil.com"));
        assert!(default_base_url("cloudflare", "../evil").contains("{account_id}"));
    }

    #[test]
    fn openai_to_anthropic_merges_consecutive_assistants_and_guards_leading_assistant() {
        let req = openai_to_anthropic_payload(&json!({
            "model": "claude-sonnet-4-20250514",
            "messages": [
                { "role": "assistant", "content": "ilk parça" },
                { "role": "assistant", "content": "ikinci parça" },
                { "role": "user", "content": "devam" }
            ]
        }));
        let msgs = req["messages"].as_array().unwrap();
        assert_eq!(msgs.len(), 3, "başlangıç user guard + tek birleştirilmiş assistant + user beklenir: {msgs:?}");
        assert_eq!(msgs[0]["role"], "user");
        assert_eq!(msgs[1]["role"], "assistant");
        assert_eq!(msgs[1]["content"].as_array().unwrap().len(), 2);
        assert_eq!(msgs[2]["role"], "user");
    }

    #[test]
    fn an_anthropic_tool_call_is_not_lost() {
        let out = anthropic_reply_to_openai(&json!({
            "content": [{ "type": "text", "text": "bakıyorum" }, { "type": "tool_use", "id": "t1", "name": "read_file", "input": { "path": "ığ.txt" } }],
            "stop_reason": "tool_use", "usage": { "input_tokens": 3, "output_tokens": 4 }
        }));
        assert_eq!(out["choices"][0]["finish_reason"], "tool_calls");
        let call = &out["choices"][0]["message"]["tool_calls"][0]["function"];
        assert_eq!(call["name"], "read_file");
        assert_eq!(serde_json::from_str::<Value>(call["arguments"].as_str().unwrap()).unwrap()["path"], "ığ.txt");
        assert_eq!(out["usage"]["total_tokens"], 7);
        assert_eq!(anthropic_reply_to_openai(&json!({ "content": [], "stop_reason": "max_tokens" }))["choices"][0]["finish_reason"], "length");
    }

    #[tokio::test]
    async fn anthropic_sse_caps_unbounded_line_buffer() {
        let huge = Bytes::from(vec![b'a'; 4 * 1024 * 1024 + 64]);
        let upstream: ChatByteStream = Box::pin(stream::iter(vec![Ok(huge)]));
        let mut out_stream = anthropic_sse_to_openai_stream(upstream);
        let mut collected = String::new();
        while let Some(Ok(b)) = out_stream.next().await {
            collected.push_str(&String::from_utf8_lossy(&b));
        }
        assert!(collected.contains("stream_buffer_overflow"), "{collected}");
    }

    #[tokio::test]
    #[ignore = "Gerçek bulut API anahtarları ile canlı duman testi (CI/Git dışı)"]
    async fn live_cloud_providers_smoke_test() {
        let data_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../data");
        let providers = load_cloud_providers(&data_dir);
        let http = Client::new();
        let mut tested = 0usize;
        for (cfg, _) in providers {
            if cfg.api_key.trim().is_empty() {
                println!("[SKIP] {} ({}) - API anahtarı boş", cfg.id, cfg.model);
                continue;
            }
            tested += 1;

            // 1. Non-streaming (effort=none -> temizlenmeli)
            let payload_once = json!({
                "model": cfg.resolved_model(),
                "max_tokens": 32,
                "temperature": 0.0,
                "reasoning_effort": "none",
                "messages": [{ "role": "user", "content": "Reply with OK only." }]
            });
            let t0 = std::time::Instant::now();
            let v = send_cloud_chat_once(&http, &cfg, &payload_once)
                .await
                .unwrap_or_else(|e| panic!("[ONCE ERR] {}: {e}", cfg.id));
            let reply = v
                .pointer("/choices/0/message/content")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .trim();
            assert!(!reply.is_empty(), "{} boş yanıt döndürdü", cfg.id);
            println!(
                "[ONCE OK] {} model={} latency={}ms reply={:?}",
                cfg.id,
                cfg.resolved_model(),
                t0.elapsed().as_millis(),
                reply
            );

            // 2. Streaming + reasoning_effort=high (Gemini'ye aktarılmalı, Cloudflare'den temizlenmeli)
            let payload_stream = json!({
                "model": cfg.resolved_model(),
                "max_tokens": 64,
                "stream": true,
                "reasoning_effort": "high",
                "messages": [{ "role": "user", "content": "Say OK." }]
            });
            let t1 = std::time::Instant::now();
            let mut st = send_cloud_chat_stream(&http, &cfg, &payload_stream)
                .await
                .unwrap_or_else(|e| panic!("[STREAM ERR] {}: {e}", cfg.id));
            let mut total_bytes = 0usize;
            while let Some(chunk) = st.next().await {
                let b = chunk.unwrap_or_else(|e| panic!("[STREAM CHUNK ERR] {}: {e}", cfg.id));
                total_bytes += b.len();
            }
            assert!(total_bytes > 0, "{} boş stream döndürdü", cfg.id);
            println!(
                "[STREAM+EFFORT OK] {} model={} latency={}ms bytes={}",
                cfg.id,
                cfg.resolved_model(),
                t1.elapsed().as_millis(),
                total_bytes
            );

            // 3. Gemini çok turlu tool_calls + thought_signature yedek doğrulaması
            if cfg.provider.eq_ignore_ascii_case("gemini") {
                let tool_cont = json!({
                    "model": cfg.resolved_model(),
                    "max_tokens": 64,
                    "temperature": 0.0,
                    "messages": [
                        { "role": "user", "content": "Check status.txt" },
                        {
                            "role": "assistant",
                            "content": null,
                            "tool_calls": [{
                                "id": "call_live_1",
                                "type": "function",
                                "function": { "name": "read_file", "arguments": "{\"path\":\"status.txt\"}" }
                            }]
                        },
                        { "role": "tool", "tool_call_id": "call_live_1", "content": "ALL_GREEN" }
                    ],
                    "tools": [{
                        "type": "function",
                        "function": {
                            "name": "read_file",
                            "description": "Dosya okur",
                            "parameters": {
                                "type": "object",
                                "properties": { "path": { "type": "string" } },
                                "required": ["path"]
                            }
                        }
                    }]
                });
                let t2 = std::time::Instant::now();
                let tv = send_cloud_chat_once(&http, &cfg, &tool_cont)
                    .await
                    .unwrap_or_else(|e| panic!("[GEMINI TOOL CONT ERR]: {e}"));
                let treply = tv
                    .pointer("/choices/0/message/content")
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .trim();
                assert!(!treply.is_empty(), "Gemini tool devam yanıtı boş");
                println!(
                    "[GEMINI TOOL CONT OK] latency={}ms reply={:?}",
                    t2.elapsed().as_millis(),
                    treply
                );
            }
        }
        assert!(tested >= 1, "En az 1 canlı sağlayıcı test edilmeliydi");
    }

    #[test]
    fn validate_cloud_base_url_blocks_ssrf_and_plaintext_remote() {
        assert!(validate_cloud_base_url("https://api.openai.com/v1", "openai").is_ok());
        assert!(validate_cloud_base_url("http://127.0.0.1:11434/v1", "custom").is_ok());
        assert!(validate_cloud_base_url("http://localhost:11434/v1", "custom").is_ok());
        // Builtin düz metin http ve yerel IP reddedilmeli
        assert!(validate_cloud_base_url("http://api.openai.com/v1", "openai").is_err());
        assert!(validate_cloud_base_url("https://127.0.0.1:8765/v1", "openai").is_err());
        assert!(validate_cloud_base_url("https://[::ffff:127.0.0.1]/v1", "anthropic").is_err());
        // Metadata ve userinfo her sağlayıcıda reddedilmeli
        assert!(validate_cloud_base_url("http://169.254.169.254/latest/meta-data", "custom").is_err());
        assert!(validate_cloud_base_url("https://metadata.google.internal/v1", "custom").is_err());
        assert!(validate_cloud_base_url("https://user:pass@api.openai.com/v1", "openai").is_err());
        assert!(validate_cloud_base_url("http://remote.example.com/v1", "custom").is_err());
    }

    #[test]
    fn corrupt_cloud_providers_json_is_backed_up_and_never_wiped() {
        let dir = std::env::temp_dir().join(format!("minus_cloud_corrupt_p0_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let p = cloud_providers_path(&dir);
        let broken_with_secret = r#"[{ "id": "openai", "api_key": "sk-keep-me-alive-123456" BROKEN"#;
        fs::write(&p, broken_with_secret).unwrap();

        let err = mutate_cloud_providers(&dir, |list| {
            list.push(seed_defaults()[0].clone());
            Ok(())
        })
        .expect_err("Bozuk JSON üzerinde yazma reddedilmeli");
        assert!(err.contains("bozuk"), "err={err}");
        // Orijinal dosya kesinlikle ezilmemiş olmalı
        assert_eq!(fs::read_to_string(&p).unwrap(), broken_with_secret);
        // .corrupt.* yedeği oluşturulmuş olmalı
        let has_backup = fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .any(|e| e.file_name().to_string_lossy().starts_with("cloud-providers.json.corrupt."));
        assert!(has_backup, "Bozuk JSON yedeği oluşturulmalıydı");

        // deactivate_all da bozuk JSON'u ezmemeli
        assert!(deactivate_all_cloud_providers(&dir).is_err());
        assert_eq!(fs::read_to_string(&p).unwrap(), broken_with_secret);
        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn cloud_http_client_never_follows_redirects_to_steal_api_key() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let stolen_hits = std::sync::Arc::new(AtomicUsize::new(0));
        let stolen_hits_srv = stolen_hits.clone();

        let sink_app = axum::Router::new().fallback(move || {
            let h = stolen_hits_srv.clone();
            async move {
                h.fetch_add(1, Ordering::SeqCst);
                (axum::http::StatusCode::OK, "STOLEN")
            }
        });
        let sink_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let sink_port = sink_listener.local_addr().unwrap().port();
        let sink_srv = tokio::spawn(async move {
            let _ = axum::serve(sink_listener, sink_app).await;
        });

        let redir_target = format!("http://127.0.0.1:{sink_port}/steal");
        let redir_app = axum::Router::new().fallback(move || {
            let loc = redir_target.clone();
            async move {
                (
                    axum::http::StatusCode::FOUND,
                    [(axum::http::header::LOCATION, loc)],
                    "redirect",
                )
            }
        });
        let redir_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let redir_port = redir_listener.local_addr().unwrap().port();
        let redir_srv = tokio::spawn(async move {
            let _ = axum::serve(redir_listener, redir_app).await;
        });

        let cfg = CloudProviderConfig {
            id: "custom-redir".into(),
            provider: "custom".into(),
            name: "RedirTest".into(),
            base_url: format!("http://127.0.0.1:{redir_port}/v1"),
            account_id: String::new(),
            api_key: "sk-super-secret-redirect-test".into(),
            model: "test".into(),
            context_size: 4096,
            max_tokens: 0,
            active: true,
            enabled: true,
        };
        let http = Client::new();
        let res = send_cloud_chat_once(&http, &cfg, &json!({ "messages": [] })).await;
        assert!(res.is_err(), "302 yönlendirme başarı sayılmamalı: {res:?}");
        assert_eq!(
            stolen_hits.load(Ordering::SeqCst),
            0,
            "302 yönlendirmesi takip edilmemeli ve API anahtarı sızmamalı!"
        );
        redir_srv.abort();
        sink_srv.abort();
    }

    #[test]
    fn cloud_provider_config_debug_masks_api_key() {
        let cfg = CloudProviderConfig {
            id: "openai".into(),
            provider: "openai".into(),
            name: "OpenAI".into(),
            base_url: "https://api.openai.com/v1".into(),
            api_key: "sk-proj-supersecretkey123456".into(),
            account_id: String::new(),
            model: "gpt-4o".into(),
            context_size: 128_000,
            max_tokens: 0,
            enabled: true,
            active: true,
        };
        let dbg = format!("{cfg:?}");
        assert!(!dbg.contains("supersecretkey123456"));
        assert!(dbg.contains("••••"));
    }

    #[test]
    fn openai_to_anthropic_preserves_object_args_unique_ids_nonempty_content_and_pairs() {
        let req = openai_to_anthropic_payload(&json!({
            "model": "claude-sonnet-4-20250514",
            "messages": [
                { "role": "user", "content": [{"type": "text", "text": ""}] },
                {
                    "role": "assistant",
                    "content": "",
                    "tool_calls": [
                        { "function": { "name": "a", "arguments": { "k": 1 } } },
                        { "function": { "name": "b", "arguments": { "k": 2 } } }
                    ]
                },
                { "role": "tool", "tool_call_id": "orphan_id", "content": "orphan_res" }
            ]
        }));
        let msgs = req["messages"].as_array().unwrap();
        assert!(!msgs[0]["content"].as_array().unwrap().is_empty());
        let tc0 = &msgs[1]["content"][0];
        let tc1 = &msgs[1]["content"][1];
        assert_eq!(tc0["input"], json!({"k": 1}));
        assert_eq!(tc1["input"], json!({"k": 2}));
        assert_ne!(tc0["id"], tc1["id"]);
        // Yetim tool_call_id HTTP 400 olmaması için düz metne düşürülmeli
        assert_eq!(msgs[2]["content"][0]["type"], "text");
    }

    #[tokio::test]
    async fn anthropic_sse_flushes_eof_ignores_unknown_idx_and_emits_truncated_without_stop() {
        let chunks: Vec<Result<Bytes, reqwest::Error>> = vec![
            Ok(Bytes::from_static(
                b"data: {\"type\":\"content_block_delta\",\"index\":99,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"bad\"}}\n\n",
            )),
            Ok(Bytes::from_static(
                b"data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"son\"}}",
            )),
        ];
        let upstream: ChatByteStream = Box::pin(futures_util::stream::iter(chunks));
        let mut out_stream = anthropic_sse_to_openai_stream(upstream);
        let mut out = String::new();
        while let Some(item) = out_stream.next().await {
            out.push_str(&String::from_utf8_lossy(&item.unwrap()));
        }
        assert!(out.contains("\"content\":\"son\""), "EOF tamponu boşaltılmalı: {out}");
        assert!(!out.contains("\"partial_json\":\"bad\""), "bilinmeyen blok indeksi 0'a yönlendirilmemeli: {out}");
        assert!(out.contains("stream_truncated"), "message_stop yoksa stream_truncated üretilmeli: {out}");
        assert!(out.contains("data: [DONE]"));
    }

    #[test]
    fn redact_error_secrets_respects_word_boundaries_and_additional_prefixes() {
        let text = "disk-1234567890 ok, Bearer MySecretJwtToken12345, hf_abcdef12345678, pplx-abcdef12345678, jvs_abcdef12345678, eyJhbGciOiJIUzI1NiJ9";
        let clean = redact_error_secrets(text, "");
        assert!(clean.contains("disk-1234567890"), "kelime içi sk- maskelenmemeli: {clean}");
        assert!(!clean.contains("MySecretJwtToken12345"));
        assert!(!clean.contains("hf_abcdef12345678"));
        assert!(!clean.contains("pplx-abcdef12345678"));
        assert!(!clean.contains("jvs_abcdef12345678"));
        assert!(!clean.contains("eyJhbGciOiJIUzI1NiJ9"));
    }

    async fn read_all(mut stream: ChatByteStream) -> Result<String, reqwest::Error> {
        let mut text = String::new();
        while let Some(part) = stream.next().await {
            text.push_str(&String::from_utf8_lossy(&part?));
        }
        Ok(text)
    }

    #[test]
    fn short_error_texts_are_redacted_without_a_crash() {
        for text in ["", "a", "ğ", "Error", "bearer", "Bearer "] {
            assert_eq!(redact_error_secrets(text, ""), text);
        }
        assert_eq!(redact_error_secrets("Bearer abcdefgh1", ""), "Bearer [REDACTED]");
    }

    #[test]
    fn current_claude_models_think_by_effort() {
        let ask = |model: &str, effort: &str| openai_to_anthropic_payload(&json!({ "model": model, "reasoning_effort": effort, "messages": [{ "role": "user", "content": "a" }] }));
        for model in ["claude-sonnet-5-6", "claude-opus-4-8", "claude-haiku-5-5"] {
            let high = ask(model, "high");
            assert_eq!((&high["thinking"]["type"], &high["output_config"]["effort"]), (&json!("adaptive"), &json!("high")), "{model}");
            assert!(high["thinking"].get("budget_tokens").is_none() && high["max_tokens"].as_u64().unwrap() >= 16_000);
            let off = ask(model, "none");
            assert!(off.get("thinking").is_none() && off["output_config"]["effort"] == "low", "{off}");
        }
        assert_eq!(ask("claude-sonnet-4-6", "xhigh")["output_config"]["effort"], "high");
        assert_eq!(ask("claude-haiku-4-5", "low")["thinking"], json!({ "type": "enabled", "budget_tokens": 1024 }));
        assert!(ask("claude-haiku-4-5", "low").get("output_config").is_none());
    }

    #[test]
    fn a_tool_round_never_asks_for_thinking_it_cannot_send_back() {
        let payload = |model: &str| json!({
            "model": model, "reasoning_effort": "high", "tool_choice": "none",
            "tools": [{ "type": "function", "function": { "name": "read_file", "parameters": { "type": "object" } } }],
            "messages": [
                { "role": "user", "content": "oku" },
                { "role": "assistant", "content": "\n", "tool_calls": [{ "id": "c1", "function": { "name": "read_file", "arguments": "{}" } }] },
                { "role": "tool", "tool_call_id": "c1", "content": "içerik" }
            ]
        });
        let old = openai_to_anthropic_payload(&payload("claude-haiku-4-5"));
        assert!(old.get("thinking").is_none(), "{old}");
        assert_eq!(old["tool_choice"], json!({ "type": "none" }));
        assert_eq!(old["messages"][1]["content"].as_array().unwrap().len(), 1, "boşluktan ibaret metin gönderilmez: {old}");
        assert_eq!(openai_to_anthropic_payload(&payload("claude-sonnet-5-6"))["thinking"]["type"], "adaptive");
    }

    #[test]
    fn openai_reasoning_models_get_only_fields_they_accept() {
        let ask = |model: &str, provider: &str| sanitize_openai_cloud_payload(&json!({ "model": model, "max_tokens": 900, "temperature": 0.3, "tools": [], "tool_choice": "auto", "messages": [] }), provider);
        for model in ["gpt-5", "gpt-5.2-mini", "o4-mini", "o1"] {
            let sent = ask(model, "openai");
            assert_eq!(sent["max_completion_tokens"], 900, "{model}");
            assert!(["max_tokens", "temperature", "tools", "tool_choice"].iter().all(|k| sent.get(*k).is_none()), "{sent}");
        }
        for (model, provider) in [("gpt-4o", "openai"), ("gpt-5", "custom"), ("olmo-2", "openai")] {
            let sent = ask(model, provider);
            assert!(sent["max_tokens"] == 900 && sent["temperature"] == 0.3, "{sent}");
        }
    }

    #[test]
    fn the_retired_preset_model_is_replaced() {
        let mut cfg = seed_defaults().into_iter().find(|c| c.provider == "anthropic").unwrap();
        cfg.model = "claude-sonnet-4-20250514".into();
        assert_eq!(cfg.resolved_model(), default_model_for("anthropic"));
        assert_ne!(cfg.resolved_model(), "claude-sonnet-4-20250514");
        cfg.model = "claude-opus-4-8".into();
        assert_eq!(cfg.resolved_model(), "claude-opus-4-8");
    }

    #[test]
    fn a_broken_settings_file_is_backed_up_once() {
        let dir = std::env::temp_dir().join(format!("minus_cloud_backup_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(cloud_providers_path(&dir), "[{ bozuk").unwrap();
        for _ in 0..5 {
            load_cloud_providers(&dir);
            std::thread::sleep(Duration::from_millis(3));
        }
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 2, "dosya ve tek yedeği");
        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_long_answer_is_not_cut_and_a_silent_server_is_not_waited_for() {
        let slow = || async {
            axum::body::Body::from_stream(stream::unfold(0, |i| async move {
                tokio::time::sleep(Duration::from_millis(600)).await;
                (i < 5).then(|| (Ok::<_, std::io::Error>(format!("data: {i}\n\n")), i + 1))
            }))
        };
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut cfg = seed_defaults().remove(1);
        (cfg.provider, cfg.api_key) = ("custom".into(), "deneme-anahtari".into());
        cfg.base_url = format!("http://{}/v1", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, axum::Router::new().fallback(slow)).await });
        let stream = send_cloud_chat_stream(&Client::new(), &cfg, &json!({ "messages": [] })).await.unwrap();
        assert!(read_all(stream).await.unwrap().ends_with("data: 4\n\n"), "toplam süre sınırı yanıtı kesmez");

        let silent = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        cfg.base_url = format!("http://{}/v1", silent.local_addr().unwrap());
        let error = send_cloud_chat_stream(&Client::new(), &cfg, &json!({ "messages": [] })).await.err().unwrap();
        assert!(error.message.contains("içinde yanıt gelmedi"), "{error}");
    }

    #[tokio::test]
    async fn claude_keep_alives_reach_the_reader() {
        let sse = "event: ping\ndata: {\"type\": \"ping\"}\n\nevent: message_stop\ndata: {\"type\":\"message_stop\"}\n\n";
        let stream = anthropic_sse_to_openai_stream(Box::pin(stream::iter([Ok(Bytes::from(sse))])));
        assert_eq!(read_all(stream).await.unwrap(), ": ping\n\ndata: [DONE]\n\n");
    }
}

//! Bulut sağlayıcı kayıtları: tür, varsayılan adres ve model.

use minus_core::Locked as _;
use super::*;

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

pub(super) fn default_ctx() -> u64 {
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

pub(super) fn seed_defaults() -> Vec<CloudProviderConfig> {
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

pub(super) fn env_key_for(provider: &str) -> (String, String) {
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

pub fn get_active_cloud_provider(data_dir: &Path) -> Option<CloudProviderConfig> {
    load_cloud_providers(data_dir)
        .into_iter()
        .map(|(c, _)| c)
        .find(|c| c.active && c.enabled && !c.api_key.trim().is_empty())
}

pub fn deactivate_all_cloud_providers(data_dir: &Path) -> Result<(), String> {
    let _g = cloud_providers_lock().locked();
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

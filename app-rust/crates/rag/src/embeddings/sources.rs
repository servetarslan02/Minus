//! Gömme kaynakları ve anahtarları.

use super::*;

/// Metnin rolü: saklanan bilgi ve arama sorusu modele farklı biçimde verilir, eşleşme bununla belirgin artar.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EmbedRole {
    Document,
    Query,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EmbedSource {
    Gemini,
    Cloudflare,
    Custom,
    Local,
}

impl EmbedSource {
    pub fn label(self) -> &'static str {
        match self {
            Self::Gemini => "gemini_cloud",
            Self::Cloudflare => "cloudflare_cloud",
            Self::Custom => "cloud_api",
            Self::Local => "local_gguf",
        }
    }

    /// Farklı modellerin vektörleri birbiriyle karşılaştırılamaz; bu ad her vektörle birlikte saklanır.
    pub fn model(self, cfg: &EmbedConfig) -> String {
        let chosen = match self {
            Self::Gemini if !cfg.model.trim().starts_with("@cf/") => cfg.model.trim(),
            Self::Gemini => "",
            Self::Cloudflare => cfg.cf_model.trim(),
            Self::Custom => return cfg.model.trim().to_string(),
            Self::Local => {
                let file = crate::find_local_embedding_gguf();
                return file.and_then(|f| Some(f.file_stem()?.to_str()?.to_ascii_lowercase())).unwrap_or_else(|| "local".into());
            }
        };
        let default = if self == Self::Gemini { DEFAULT_GEMINI_EMBED_MODEL } else { DEFAULT_CLOUDFLARE_EMBED_MODEL };
        if chosen.is_empty() { default.into() } else { chosen.into() }
    }
}

#[derive(Clone, Debug)]
pub struct Embedded {
    pub vectors: Vec<Vec<f32>>,
    pub model: String,
    pub source: EmbedSource,
}

/// Ayara göre kullanılacak kaynaklar, tercih sırasıyla.
pub fn embed_sources(cfg: &EmbedConfig) -> Vec<EmbedSource> {
    let gemini = || (!discover_gemini_keys(cfg).is_empty()).then_some(EmbedSource::Gemini);
    let cloudflare = || (!discover_cloudflare_accounts(cfg).is_empty()).then_some(EmbedSource::Cloudflare);
    match cfg.provider.as_str() {
        "auto" => gemini().into_iter().chain(cloudflare()).collect(),
        "gemini" => gemini().into_iter().collect(),
        "cloudflare" => cloudflare().into_iter().collect(),
        "cloud" if !cfg.api_url.trim().is_empty() => vec![EmbedSource::Custom],
        "local" if minus_core::port_open(DEFAULT_EMBED_PORT) => vec![EmbedSource::Local],
        _ => Vec::new(),
    }
}

//! Belge araması (`minus-rag`): sözcük (FTS5) ve anlam (vektör) sıraları birlikte kullanılır.
//!
//! Metin kaydedildiği anda sözcükle aranır; vektörü ayarlı kaynak (bulut ya da yerel model) sonradan ekler.

mod cloud;
pub mod embed_server;
pub mod embeddings;
pub mod extractors;
pub mod ocr;
mod office;
mod schema;
mod search;
mod store;
mod sync;
mod text;

pub use cloud::{ask_json, speak, transcribe, CloudError, TEXT_MODELS};
pub use embed_server::{
    cloudflare_embed_url, discover_cloudflare_accounts, CloudflareAccount, discover_gemini_keys, embed_base_url,
    find_local_embedding_gguf, is_valid_cf_account_id, load_embed_config, save_embed_config,
    start_embedding_server, EmbedConfig, DEFAULT_CLOUDFLARE_EMBED_MODEL, DEFAULT_EMBED_PORT,
    DEFAULT_GEMINI_EMBED_MODEL, GEMINI_EMBED_URL,
};
pub use embeddings::{
    embed_from, embed_query_blocking, embed_query_fast, embed_sources, embed_texts, redact_for_cloud_embedding, test_cloud_embeddings,
    validate_cloud_embed_url, EmbedRole, EmbedSource, Embedded,
};
pub use extractors::{decode_text, extract_document, extract_docx_text, extract_pdf_pages, extract_pdf_text_basic, is_document, MAX_DOCUMENT_BYTES};
pub use ocr::extract_image_ocr_windows;
pub use store::{plain_path, Document, Ingested, RagHit, RagStore, WORDS_ONLY};
pub use sync::{canonicalize_and_validate_sync_root, conversation_path, is_sensitive_filename};

#[cfg(test)]
mod tests;

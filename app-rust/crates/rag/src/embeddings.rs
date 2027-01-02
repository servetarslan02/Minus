use crate::cloud::{official_client, post_json, with_keys, CloudError};

use crate::{
    cloudflare_embed_url, discover_cloudflare_accounts, discover_gemini_keys, embed_base_url, CloudflareAccount,
    load_embed_config, EmbedConfig, DEFAULT_CLOUDFLARE_EMBED_MODEL, DEFAULT_EMBED_PORT,
    DEFAULT_GEMINI_EMBED_MODEL, GEMINI_EMBED_URL,
};

use futures_util::future::join_all;

use reqwest::Client;

use serde_json::{json, Value};

use std::{
    collections::VecDeque,
    path::Path,
    sync::{LazyLock, Mutex},
    time::{Duration, Instant},
};

mod url_guard;
pub use url_guard::*;
mod redaction;
pub use redaction::*;
mod sources;
pub use sources::*;
mod request;
pub use request::*;

#[cfg(test)]
mod tests;

//! MCP'nin iki yanından sunucu tarafı ve kayıtlı dış sunucular:
//! - `server`, `stdio`: hafıza, belge araması ve notları dış MCP istemcilerine açar
//! - `registry`, `importer`: dış sunucu tanımları, `${NAME}` / `${NAME:-varsayılan}` / `${env:NAME}` çözümü
//! - İzin Matrisi (`AskBeforeChanges` / `AlwaysAsk` / `AlwaysAllow`): yıkıcı ön ekler (`send_`, `create_`, `delete_`, `remove_`, `write_`) `readOnly` işaretini ezer!
//! - Çoklu-IDE MCP yapılandırma içe aktarıcı (`claude mcp add ...` veya JSON)

pub mod importer;
mod server;
mod stdio;
pub use importer::{has_control_chars, import_mcp_config, is_valid_mcp_server_name, split_cli_tokens};
pub use server::handle_mcp_jsonrpc_full;
pub use stdio::run_mcp_stdio_loop_full;

use serde::{Deserialize, Serialize};
use std::env;

/// Minus'un kendi ad alanları; bu adla kaydedilen dış sunucunun araçları çağrılamaz.
pub const RESERVED_SERVER_NAMES: &[&str] = &["core", "memory", "notes", "web", "unity", "terminator"];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum McpPermissionMode {
    AskBeforeChanges,
    AlwaysAsk,
    AlwaysAllow,
}

const DESTRUCTIVE_PREFIXES: &[&str] = &[
    "send_", "create_", "delete_", "remove_", "write_", "update_", "exec_", "run_", "post_",
    "modify_", "patch_", "put_", "set_", "upload_", "install_", "uninstall_", "reset_",
    "truncate_", "execute_", "evaluate_", "deploy_", "merge_", "navigate_", "submit_",
    "fill_", "press_", "close_", "add_", "edit_", "save_", "move_", "copy_", "rename_",
    "share_", "publish_", "grant_", "spawn_", "stop_",
];

const DESTRUCTIVE_TOKENS: &[&str] = &[
    "delete", "remove", "write", "exec", "execute", "run", "eval", "evaluate", "push",
    "drop", "click", "type", "kill", "shell", "send", "post", "modify", "patch", "put",
    "set", "upload", "install", "uninstall", "format", "reset", "truncate", "rm", "mv",
    "navigate", "submit", "fill", "press", "deploy", "merge", "close",
    "add", "edit", "save", "move", "copy", "rename", "share", "publish", "grant",
    "spawn", "stop", "create", "update",
    // Türkçe karşılıklar
    "ekle", "sil", "guncelle", "güncelle", "degistir", "değiştir", "kaydet", "yaz",
    "gonder", "gönder", "calistir", "çalıştır", "kopyala", "tasi", "taşı",
    "yayinla", "yayınla", "paylas", "paylaş", "durdur", "baslat", "başlat",
    "olustur", "oluştur", "kaldir", "kaldır",
];

fn split_identifier_tokens(name: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut cur = String::new();
    let chars: Vec<char> = name.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        if !c.is_alphanumeric() {
            if !cur.is_empty() {
                tokens.push(cur.to_lowercase());
                cur.clear();
            }
            continue;
        }
        if !cur.is_empty() && c.is_uppercase() {
            let prev = chars[i - 1];
            let next_is_lower = chars.get(i + 1).is_some_and(|n| n.is_lowercase());
            if prev.is_lowercase() || (prev.is_uppercase() && next_is_lower) {
                tokens.push(cur.to_lowercase());
                cur.clear();
            }
        }
        cur.push(c);
    }
    if !cur.is_empty() {
        tokens.push(cur.to_lowercase());
    }
    tokens
}

/// Yıkıcı ön ekli veya yıkıcı fiil içeren araçlar `readOnly: true` olarak beyan edilse bile onay gerektirir.
pub fn requires_user_approval(
    mode: McpPermissionMode,
    tool_name: &str,
    declared_read_only: bool,
) -> bool {
    let low = tool_name.to_lowercase();
    let tokens = split_identifier_tokens(tool_name);
    let is_destructive = DESTRUCTIVE_PREFIXES.iter().any(|p| low.starts_with(p))
        || tokens
            .iter()
            .any(|tok| DESTRUCTIVE_TOKENS.contains(&tok.as_str()));
    match mode {
        McpPermissionMode::AlwaysAllow => false,
        McpPermissionMode::AlwaysAsk => true,
        McpPermissionMode::AskBeforeChanges => is_destructive || !declared_read_only,
    }
}

/// Hassas ortam değişkeni adlarını (API anahtarı, token, parola, sır) tespit eder.
pub fn is_sensitive_env_key(key: &str) -> bool {
    let up = key.trim().to_ascii_uppercase();
    [
        "API_KEY",
        "APIKEY",
        "SECRET",
        "TOKEN",
        "PASSWORD",
        "PASSWD",
        "PRIVATE_KEY",
        "AUTH_KEY",
        "BEARER",
        "CREDENTIAL",
    ]
    .iter()
    .any(|needle| up.contains(needle))
}

fn is_allowed_env_key(key: &str) -> bool {
    let up = key.trim().to_ascii_uppercase();
    matches!(
        up.as_str(),
        "PATH"
            | "HOME"
            | "USERPROFILE"
            | "APPDATA"
            | "LOCALAPPDATA"
            | "TEMP"
            | "TMP"
            | "PROGRAMFILES"
            | "PROGRAMFILES(X86)"
            | "SYSTEMROOT"
            | "COMSPEC"
            | "NODE_ENV"
            | "PYTHON_HOME"
            | "PYTHONPATH"
            | "VIRTUAL_ENV"
            | "CARGO_HOME"
            | "RUSTUP_HOME"
            | "XDG_DATA_HOME"
            | "XDG_CONFIG_HOME"
            | "XDG_CACHE_HOME"
    )
}

/// `${NAME}`, `${env:NAME}` ve `${NAME:-varsayılan}` kalıplarını çözer.
/// Komut, argüman ve adres işlem listesinde ya da ağda görünür; oradaki sır ve izin dışı adlar açılmaz, olduğu gibi kalır.
pub fn expand_env_placeholders(input: &str) -> String {
    expand(input, |raw, name, default| {
        if is_sensitive_env_key(name) {
            return raw.to_string();
        }
        match (is_allowed_env_key(name).then(|| env::var(name).ok()).flatten().filter(|v| !v.is_empty()), default) {
            (Some(value), _) => value,
            (None, Some(default)) => default.to_string(),
            (None, None) if is_allowed_env_key(name) => String::new(),
            (None, None) => raw.to_string(),
        }
    })
}

/// Sunucunun kendi değişkenleri ve HTTP başlıkları içindir: kullanıcı sırrı adıyla istemiştir, her ad açılır.
pub fn expand_secret_placeholders(input: &str) -> Result<String, String> {
    let mut missing = None;
    let text = expand(input, |_, name, default| {
        env::var(name).ok().filter(|v| !v.is_empty()).or_else(|| default.map(String::from)).unwrap_or_else(|| {
            missing.get_or_insert_with(|| name.to_string());
            String::new()
        })
    });
    missing.map_or(Ok(text), |name| Err(format!("'{name}' ortam değişkeni tanımlı değil.")))
}

/// `value(ham, ad, varsayılan)` her yer tutucunun karşılığını verir; kapanmayan `${` metin sayılır.
fn expand(input: &str, mut value: impl FnMut(&str, &str, Option<&str>) -> String) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some((before, after)) = rest.split_once("${")
        && let Some((inside, tail)) = after.split_once('}')
    {
        let (name, default) = inside.split_once(":-").map_or((inside, None), |(n, d)| (n, Some(d)));
        out.push_str(before);
        out.push_str(&value(&rest[before.len()..rest.len() - tail.len()], name.strip_prefix("env:").unwrap_or(name), default));
        rest = tail;
    }
    out + rest
}

/// `mcp_servers.db` — dış MCP sunucu profilleri ve izin politikaları deposu.
pub mod registry;
pub use registry::{index_tools, tool_category, unindex_tools, McpRegistryStore, McpServerDef};

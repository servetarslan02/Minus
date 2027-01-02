//! MCP hedefi, hata türü ve süre sınırları.

use super::*;

pub(super) const INIT_TIMEOUT: Duration = Duration::from_secs(45);

/// Yanıtsız geçen süre; sunucu ilerleme bildirdikçe yeniden başlar.
pub(super) const CALL_TIMEOUT: Duration = Duration::from_secs(120);

pub(super) const CALL_MAX: Duration = Duration::from_secs(1800);

/// Zaman aşımından sonra sunucunun hâlâ ayakta olup olmadığına bakılan süre.
pub(super) const PING_TIMEOUT: Duration = Duration::from_secs(3);

/// Girdisi kapanan sunucunun kendi kendine çıkması için tanınan süre.
pub(super) const EXIT_GRACE: Duration = Duration::from_millis(400);

pub(super) const IDLE_TTL: Duration = Duration::from_secs(600);

pub(super) const MAX_CONNECTIONS: usize = 16;

pub(super) const STDERR_TAIL: usize = 8192;

/// Sunucuya nasıl bağlanılacağı.
#[derive(Clone, Debug)]
pub enum McpTarget {
    Stdio { program: String, args: Vec<String>, env: Vec<(String, String)> },
    /// `address`: denetlenmiş DNS sonucu; bağlantı başka bir adrese gidemez.
    Http { url: String, headers: Vec<(String, String)>, address: Option<(String, Vec<SocketAddr>)> },
}

impl McpTarget {
    pub fn stdio(program: &str, args: &[&str]) -> Self {
        Self::Stdio { program: program.into(), args: args.iter().map(|a| a.to_string()).collect(), env: Vec::new() }
    }

    pub(super) fn label(&self) -> &str {
        match self {
            Self::Stdio { program, .. } => program,
            Self::Http { url, .. } => url,
        }
    }
}

/// DNS sonucunun sırası değişince bağlantı yenilenmez.
impl PartialEq for McpTarget {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Stdio { program: a, args: b, env: c }, Self::Stdio { program: x, args: y, env: z }) => a == x && b == y && c == z,
            (Self::Http { url: a, headers: b, .. }, Self::Http { url: x, headers: y, .. }) => a == x && b == y,
            _ => false,
        }
    }
}

#[derive(Clone, Debug)]
pub enum McpError {
    /// Sunucu isteği reddetti; bağlantı sağlam.
    Server(String),
    /// Yanıt gelmedi; araç yine de çalışmış olabilir, bu yüzden istek yinelenmez.
    Timeout(String),
    /// Bağlantı koptu ya da hiç kurulamadı.
    Broken(String),
}

impl fmt::Display for McpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Server(text) => write!(f, "HATA: {text}"),
            Self::Timeout(text) | Self::Broken(text) => f.write_str(text),
        }
    }
}

pub(super) fn configured_timeout(default: Duration) -> Duration {
    let wanted = std::env::var("MINUS_MCP_TIMEOUT_SECS").ok().and_then(|v| v.trim().parse::<u64>().ok());
    wanted.filter(|s| (2..=600).contains(s)).map_or(default, Duration::from_secs)
}

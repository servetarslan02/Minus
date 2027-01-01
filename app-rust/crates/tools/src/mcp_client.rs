//! MCP istemcisi ve sıcak bağlantı havuzu. Protokolü resmî Rust SDK'sı (`rmcp`) konuşur; süreç açma, ortam süzgeci,
//! Windows iş nesnesi ve havuz buradadır.

use rmcp::{
    model::{
        CallToolRequestParams, CancelledNotification, CancelledNotificationParam, ClientCapabilities, ClientConfig, ClientRequest, Implementation, PingRequest, ProtocolVersion,
        Request, RequestId,
    },
    service::{serve_client_with_lifecycle, ClientInitializeError, ClientLifecycleMode, Peer, PeerRequestOptions, RoleClient, RunningService, ServiceError},
    transport::{async_rw::AsyncRwTransport, streamable_http_client::StreamableHttpClientTransportConfig, StreamableHttpClientTransport},
};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, VecDeque},
    fmt,
    io::Read,
    net::SocketAddr,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicU64, AtomicUsize, Ordering},
        Arc, Mutex, OnceLock,
    },
    time::{Duration, Instant},
};
use tokio::runtime::Runtime;

const INIT_TIMEOUT: Duration = Duration::from_secs(45);
/// Yanıtsız geçen süre; sunucu ilerleme bildirdikçe yeniden başlar.
const CALL_TIMEOUT: Duration = Duration::from_secs(120);
const CALL_MAX: Duration = Duration::from_secs(1800);
/// Zaman aşımından sonra sunucunun hâlâ ayakta olup olmadığına bakılan süre.
const PING_TIMEOUT: Duration = Duration::from_secs(3);
/// Girdisi kapanan sunucunun kendi kendine çıkması için tanınan süre.
const EXIT_GRACE: Duration = Duration::from_millis(400);
const IDLE_TTL: Duration = Duration::from_secs(600);
const MAX_CONNECTIONS: usize = 16;
const STDERR_TAIL: usize = 8192;
/// MCP süreçlerine geçen değişkenler: resmî MCP SDK'larının Windows listesi ve `%ProgramData%` gibi
/// sistem yolları. Bunlar eksikken Windows bileşenleri çalışma klasöründe `%SystemDrive%` klasörü açar.
const MCP_ENV_ALLOWLIST: &[&str] = &[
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

    fn label(&self) -> &str {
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

/// Bağlantılar çağıranın çalışma ortamından bağımsız yaşar: hem eşzamansız uçlar hem de düz iş parçacıkları kullanır.
fn runtime() -> Result<&'static Runtime, McpError> {
    static RUNTIME: OnceLock<std::io::Result<Runtime>> = OnceLock::new();
    let runtime = RUNTIME.get_or_init(|| {
        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).thread_name("minus-mcp").enable_all().build()?;
        runtime.spawn(async {
            loop {
                tokio::time::sleep(Duration::from_secs(60)).await;
                let _ = tokio::task::spawn_blocking(|| pool().close_idle(IDLE_TTL)).await;
            }
        });
        Ok(runtime)
    });
    runtime.as_ref().map_err(|e| McpError::Broken(format!("MCP çalışma ortamı açılamadı: {e}")))
}

fn configured_timeout(default: Duration) -> Duration {
    let wanted = std::env::var("MINUS_MCP_TIMEOUT_SECS").ok().and_then(|v| v.trim().parse::<u64>().ok());
    wanted.filter(|s| (2..=600).contains(s)).map_or(default, Duration::from_secs)
}

fn is_sensitive_env_key(key: &str) -> bool {
    let key = key.to_ascii_uppercase();
    ["API_KEY", "APIKEY", "SECRET", "TOKEN", "PASSWORD", "PASSWD", "PRIVATE_KEY", "AUTH_KEY", "BEARER", "CREDENTIAL"].iter().any(|word| key.contains(word))
}

fn is_allowlisted_env_key(key: &str) -> bool {
    !is_sensitive_env_key(key) && MCP_ENV_ALLOWLIST.iter().any(|allowed| key.eq_ignore_ascii_case(allowed))
}

/// `npx`, `uvx` gibi uzantısız adları PATH içinde bulur. `CreateProcess` yalnızca `.exe` dener; oysa `npx` Windows'ta
/// `npx.cmd`'dir ve MCP belgelerindeki örneklerin çoğu böyledir.
fn resolve_program(program: &str, path: &str, extensions: &str) -> PathBuf {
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
fn build_command(program: &str, args: &[String], env: &[(String, String)]) -> Command {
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
        command.creation_flags(0x0800_0000);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    command
}

/// Sunucu süreci; bırakılınca bütün ağacıyla kapanır.
struct ServerProcess {
    child: Child,
    stderr: Arc<Mutex<VecDeque<u8>>>,
}

impl ServerProcess {
    fn spawn(ns: &str, program: &str, args: &[String], env: &[(String, String)]) -> Result<Self, McpError> {
        let mut child = build_command(program, args, env).spawn().map_err(|e| McpError::Broken(format!("{ns} başlatılamadı ({program}): {e}")))?;
        // Sunucunun kullanıcı için açtığı uygulamalar Minus kapanınca açık kalır.
        let _ = minus_core::assign_shell_to_job(&child);
        let stderr = Arc::new(Mutex::new(VecDeque::new()));
        if let Some(mut pipe) = child.stderr.take() {
            let tail = stderr.clone();
            std::thread::spawn(move || {
                let mut chunk = [0u8; 1024];
                while let Ok(n @ 1..) = pipe.read(&mut chunk) {
                    let mut tail = tail.lock().unwrap_or_else(|e| e.into_inner());
                    tail.extend(&chunk[..n]);
                    let excess = tail.len().saturating_sub(STDERR_TAIL);
                    tail.drain(..excess);
                }
            });
        }
        Ok(Self { child, stderr })
    }

    /// Hata iletisine sunucunun son satırlarını ekler.
    fn explain(&self, error: McpError) -> McpError {
        let bytes: Vec<u8> = self.stderr.lock().unwrap_or_else(|e| e.into_inner()).iter().copied().collect();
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

    fn exited(&mut self) -> bool {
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

/// Tek bir sunucuya açık oturum. Aynı anda birden çok çağrı taşır.
struct McpClient {
    ns: String,
    // Alanlar sırayla bırakılır: önce oturum (girdi kapanır), sonra süreç.
    session: RunningService<RoleClient, ClientConfig>,
    process: Option<Mutex<ServerProcess>>,
}

/// Sunucu çalışıyor ama bu açılış yöntemini tanımıyor.
struct Refused;

impl McpClient {
    async fn connect(ns: &str, target: &McpTarget, timeout: Duration) -> Result<Self, McpError> {
        // Bugünkü sunucuların çoğu `initialize` ile başlar; onu tanımayan yeni sunucuya `server/discover` ile bağlanılır.
        match Self::connect_with(ns, target, ClientLifecycleMode::Initialize, timeout).await {
            Err((Some(Refused), _)) => {
                let modern = ClientLifecycleMode::Discover { preferred_versions: vec![ProtocolVersion::LATEST] };
                Self::connect_with(ns, target, modern, timeout).await
            }
            other => other,
        }
        .map_err(|(_, error)| error)
    }

    async fn connect_with(ns: &str, target: &McpTarget, lifecycle: ClientLifecycleMode, timeout: Duration) -> Result<Self, (Option<Refused>, McpError)> {
        let broken = |error: McpError| (None, error);
        let config = ClientConfig::new(ClientCapabilities::default(), Implementation::new("minus", env!("CARGO_PKG_VERSION")));
        let (session, mut process) = match target {
            McpTarget::Stdio { program, args, env } => {
                let mut process = ServerProcess::spawn(ns, program, args, env).map_err(broken)?;
                let pipes = process.child.stdin.take().zip(process.child.stdout.take());
                let pipes = pipes.and_then(|(i, o)| Some((tokio::process::ChildStdin::from_std(i).ok()?, tokio::process::ChildStdout::from_std(o).ok()?)));
                let (stdin, stdout) = pipes.ok_or_else(|| broken(McpError::Broken(format!("{ns} girdi/çıktı kanalı açılamadı"))))?;
                let transport = AsyncRwTransport::new_client(stdout, stdin);
                (tokio::time::timeout(timeout, serve_client_with_lifecycle(config, transport, lifecycle)).await, Some(process))
            }
            McpTarget::Http { url, headers, address } => {
                let transport = http_transport(url, headers, address.as_ref()).map_err(|e| broken(McpError::Broken(format!("HTTP MCP ({ns}) {e}"))))?;
                (tokio::time::timeout(timeout, serve_client_with_lifecycle(config, transport, lifecycle)).await, None)
            }
        };
        match session {
            Ok(Ok(session)) => Ok(Self { ns: ns.into(), session, process: process.map(Mutex::new) }),
            Ok(Err(error)) => {
                let text = match &error {
                    ClientInitializeError::ConnectionClosed(_) => format!("{ns} sunucusu beklenmedik şekilde kapandı"),
                    other => format!("{ns} MCP oturumu açılamadı: {}", full_error(other)),
                };
                // Son satırların okunması için sürece çıkma fırsatı verilir.
                let text = McpError::Broken(text);
                let text = match process.as_mut() {
                    Some(process) => {
                        let deadline = Instant::now() + EXIT_GRACE;
                        while !process.exited() && Instant::now() < deadline {
                            tokio::time::sleep(Duration::from_millis(10)).await;
                        }
                        process.explain(text)
                    }
                    None => text,
                };
                let refused = matches!(error, ClientInitializeError::JsonRpcError(_) | ClientInitializeError::NoCompatibleProtocolVersion { .. });
                Err((refused.then_some(Refused), text))
            }
            Err(_) => {
                let error = McpError::Timeout(format!("{ns} zaman aşımına uğradı ({} sn, yöntem: initialize)", timeout.as_secs().max(1)));
                Err(broken(process.as_ref().map_or(error.clone(), |p| p.explain(error))))
            }
        }
    }

    fn explain(&self, error: McpError) -> McpError {
        match &self.process {
            Some(process) => process.lock().unwrap_or_else(|e| e.into_inner()).explain(error),
            None => error,
        }
    }

    fn is_alive(&self) -> bool {
        !self.session.is_closed() && self.process.as_ref().is_none_or(|p| !p.lock().unwrap_or_else(|e| e.into_inner()).exited())
    }

    fn pid(&self) -> Option<u32> {
        self.process.as_ref().map(|p| p.lock().unwrap_or_else(|e| e.into_inner()).child.id())
    }

    async fn request(&self, request: ClientRequest, name: &str, timeout: Duration) -> Result<Value, McpError> {
        let peer = self.session.peer();
        let options = PeerRequestOptions::with_timeout(timeout).reset_timeout_on_progress().with_max_total_timeout(CALL_MAX.max(timeout));
        let handle = match tokio::time::timeout(timeout, peer.send_cancellable_request(request, options)).await {
            Ok(handle) => handle.map_err(|e| self.failure(e, name, timeout))?,
            Err(_) => return Err(self.failure(ServiceError::Timeout { timeout }, name, timeout)),
        };
        let mut abandoned = CancelOnDrop { peer: peer.clone(), id: Some(handle.id.clone()) };
        let result = handle.await_response().await;
        abandoned.id = None;
        let result = result.map_err(|e| self.failure(e, name, timeout))?;
        serde_json::to_value(result).map_err(|e| McpError::Server(format!("yanıt okunamadı: {e}")))
    }

    fn failure(&self, error: ServiceError, name: &str, timeout: Duration) -> McpError {
        let ns = &self.ns;
        self.explain(match error {
            ServiceError::McpError(e) => McpError::Server(e.message.to_string()),
            ServiceError::Timeout { .. } => McpError::Timeout(format!("{ns} zaman aşımına uğradı ({} sn, {name})", timeout.as_secs().max(1))),
            ServiceError::TransportClosed => McpError::Broken(format!("{ns} sunucusu beklenmedik şekilde kapandı")),
            ServiceError::TransportSend(e) => McpError::Broken(format!("{ns} bağlantı hatası: {}", full_error(&e))),
            ServiceError::ResponseTooLarge { max_line_length } => McpError::Server(format!("{name} yanıtı {} MB sınırını aştı", max_line_length / 1024 / 1024)),
            other => McpError::Server(other.to_string()),
        })
    }

    async fn list_tools(&self) -> Result<Vec<Value>, McpError> {
        let timeout = configured_timeout(CALL_TIMEOUT);
        let listed = tokio::time::timeout(timeout, self.session.peer().list_all_tools_with_max_pages(200));
        let tools = match listed.await {
            Ok(tools) => tools.map_err(|e| self.failure(e, "tools/list", timeout))?,
            Err(_) => return Err(self.failure(ServiceError::Timeout { timeout }, "tools/list", timeout)),
        };
        tools.items.into_iter().map(|t| serde_json::to_value(t).map_err(|e| McpError::Server(e.to_string()))).collect()
    }

    async fn call_tool(&self, tool: &str, args: Value, timeout: Duration) -> Result<Value, McpError> {
        let arguments = match args {
            Value::Object(map) => map,
            Value::Null => Default::default(),
            _ => return Err(McpError::Server("araç argümanları bir JSON nesnesi olmalı".into())),
        };
        let params = CallToolRequestParams::new(tool.to_string()).with_arguments(arguments);
        self.request(ClientRequest::CallToolRequest(Request::new(params)), tool, timeout).await
    }

    /// Zaman aşımından sonra: sunucu yanıt veriyorsa yalnızca o araç yavaştır, oturum korunur.
    async fn still_answers(&self) -> bool {
        self.request(ClientRequest::PingRequest(PingRequest::default()), "ping", PING_TIMEOUT).await.is_ok()
    }
}

/// Çağıran vazgeçerse (kullanıcı durdurdu) sunucuya da söylenir; iş arkada sürmez.
struct CancelOnDrop {
    peer: Peer<RoleClient>,
    id: Option<RequestId>,
}

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        if let Some(id) = self.id.take() {
            let peer = self.peer.clone();
            let Ok(runtime) = runtime() else { return };
            runtime.spawn(async move {
                let params = CancelledNotificationParam::new(Some(id), Some("kullanıcı durdurdu".into()));
                let _ = peer.send_notification(CancelledNotification::new(params).into()).await;
            });
        }
    }
}

/// SDK hataları nedeni iç içe taşır; kullanıcı asıl nedeni görmeli.
fn full_error(error: &dyn std::error::Error) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(inner) = source {
        let part = inner.to_string();
        if !text.contains(&part) {
            text = format!("{text}: {part}");
        }
        source = inner.source();
    }
    text.chars().take(600).collect()
}

/// Yönlendirme izlenmez ve bağlantı yalnızca denetlenmiş adrese gider; sunucu adı sonradan iç ağa çevrilemez.
fn http_transport(url: &str, headers: &[(String, String)], address: Option<&(String, Vec<SocketAddr>)>) -> Result<StreamableHttpClientTransport<reqwest::Client>, String> {
    let mut builder = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).connect_timeout(Duration::from_secs(10));
    if let Some((host, addresses)) = address {
        builder = builder.resolve_to_addrs(host, addresses);
    }
    let client = builder.build().map_err(|e| format!("istemci oluşturulamadı: {e}"))?;
    let mut config = StreamableHttpClientTransportConfig::with_uri(url.to_string());
    for (name, value) in headers {
        let name = name.parse::<reqwest::header::HeaderName>().map_err(|_| format!("geçersiz başlık adı: {name}"))?;
        let mut value = value.parse::<reqwest::header::HeaderValue>().map_err(|_| format!("geçersiz başlık değeri: {name}"))?;
        value.set_sensitive(true);
        config.custom_headers.insert(name, value);
    }
    Ok(StreamableHttpClientTransport::with_client(client, config))
}

struct Connection {
    client: McpClient,
    target: McpTarget,
    created: Instant,
    last_used: Mutex<Instant>,
    calls: AtomicU64,
    active: AtomicUsize,
}

impl Connection {
    fn idle(&self) -> Duration {
        self.last_used.lock().unwrap_or_else(|e| e.into_inner()).elapsed()
    }

    fn is_busy(&self) -> bool {
        self.active.load(Ordering::SeqCst) > 0
    }

    fn is_usable(&self) -> bool {
        self.client.is_alive() && (self.is_busy() || self.idle() < IDLE_TTL)
    }
}

/// Çağrı sürerken bağlantı boşta sayılmaz ve havuzdan atılmaz.
struct InUse(Arc<Connection>);

impl InUse {
    fn new(connection: Arc<Connection>) -> Self {
        connection.active.fetch_add(1, Ordering::SeqCst);
        Self(connection)
    }
}

impl Drop for InUse {
    fn drop(&mut self) {
        *self.0.last_used.lock().unwrap_or_else(|e| e.into_inner()) = Instant::now();
        self.0.active.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Bir sunucunun yeri. Kilit yalnızca bağlantı kurulurken tutulur; çağrılar yan yana yürür.
type Slot = Arc<tokio::sync::Mutex<Option<Arc<Connection>>>>;

#[derive(Default)]
struct Pool(Mutex<HashMap<String, Slot>>);

fn pool() -> &'static Pool {
    static POOL: OnceLock<Pool> = OnceLock::new();
    POOL.get_or_init(Pool::default)
}

/// Minus'un yerleşik köprüleri (`minus:playwright` gibi) açık sahne ve sayfa tutar; boşta kaldıkları için kapatılmaz.
/// Kullanıcının verdiği adlarda `:` olamaz.
fn is_pinned(ns: &str) -> bool {
    ns.starts_with("minus:")
}

impl Pool {
    fn slots(&self) -> std::sync::MutexGuard<'_, HashMap<String, Slot>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn slot(&self, ns: &str) -> Result<Slot, McpError> {
        let key = ns.to_lowercase();
        // Bırakılan süreçlerin kapanması havuz kilidi dışında beklenir.
        let mut evicted = None;
        let mut slots = self.slots();
        if !slots.contains_key(&key) && slots.len() >= MAX_CONNECTIONS {
            let idle = slots.iter().filter(|(name, _)| !is_pinned(name)).filter_map(|(name, slot)| {
                let held = slot.try_lock().ok()?;
                match held.as_ref() {
                    Some(connection) if connection.is_busy() => None,
                    Some(connection) => Some((name.clone(), connection.idle())),
                    None => Some((name.clone(), Duration::MAX)),
                }
            });
            let Some((oldest, _)) = idle.max_by_key(|(_, idle)| *idle) else {
                return Err(McpError::Broken(format!("MCP havuzu dolu ({MAX_CONNECTIONS}/{MAX_CONNECTIONS} yuva meşgul); '{ns}' açılamadı")));
            };
            evicted = slots.remove(&oldest);
        }
        let slot = slots.entry(key).or_default().clone();
        drop(slots);
        drop(evicted);
        Ok(slot)
    }

    async fn connection(&self, ns: &str, target: &McpTarget) -> Result<InUse, McpError> {
        let slot = self.slot(ns)?;
        let mut held = slot.lock().await;
        if let Some(connection) = held.as_ref().filter(|c| c.target == *target && c.is_usable()) {
            return Ok(InUse::new(connection.clone()));
        }
        drop(held.take());
        let client = McpClient::connect(ns, target, configured_timeout(INIT_TIMEOUT)).await?;
        let now = Instant::now();
        let connection = Arc::new(Connection { client, target: target.clone(), created: now, last_used: Mutex::new(now), calls: AtomicU64::new(0), active: AtomicUsize::new(0) });
        *held = Some(connection.clone());
        Ok(InUse::new(connection))
    }

    async fn forget(&self, ns: &str, connection: &Arc<Connection>) {
        let slot = self.slots().get(&ns.to_lowercase()).cloned();
        if let Some(slot) = slot {
            let mut held = slot.lock().await;
            if held.as_ref().is_some_and(|c| Arc::ptr_eq(c, connection)) {
                *held = None;
            }
        }
    }

    fn close_idle(&self, ttl: Duration) {
        let mut closed = Vec::new();
        self.slots().retain(|name, slot| {
            let Ok(mut held) = slot.try_lock() else { return true };
            if held.as_ref().is_some_and(|c| c.is_busy() || (c.client.is_alive() && (c.idle() < ttl || is_pinned(name)))) {
                return true;
            }
            closed.extend(held.take());
            false
        });
    }

    /// Kapatılan bağlantı sayısı. Süren çağrılar kopar.
    fn close(&self, ns: Option<&str>) -> usize {
        let removed: Vec<Slot> = {
            let mut slots = self.slots();
            match ns.map(str::trim).filter(|s| !s.is_empty()) {
                Some(ns) => slots.remove(&ns.to_lowercase()).into_iter().collect(),
                None => slots.drain().map(|(_, slot)| slot).collect(),
            }
        };
        let mut closed = 0;
        for slot in removed {
            let Ok(mut held) = slot.try_lock() else { continue };
            if let Some(connection) = held.take() {
                closed += 1;
                connection.client.session.cancellation_token().cancel();
                if let Some(process) = connection.client.process.as_ref().filter(|_| connection.is_busy()) {
                    minus_core::kill_process_tree(&mut process.lock().unwrap_or_else(|e| e.into_inner()).child);
                }
            }
        }
        closed
    }

    fn status(&self) -> Vec<Value> {
        let slots: Vec<(String, Slot)> = self.slots().iter().map(|(k, v)| (k.clone(), v.clone())).collect();
        let mut items: Vec<Value> = slots.into_iter().filter_map(|(key, slot)| {
            // Kilitli yer, bağlantısı kurulmakta olan sunucudur.
            let Ok(held) = slot.try_lock() else {
                return Some(json!({ "name": key, "warm": false, "alive": true, "busy": true }));
            };
            let connection = held.as_ref().filter(|c| c.client.is_alive())?;
            Some(json!({
                "name": connection.client.ns, "warm": true, "alive": true, "busy": connection.is_busy(), "pid": connection.client.pid(),
                "call_count": connection.calls.load(Ordering::Relaxed), "idle_secs": connection.idle().as_secs(),
                "uptime_secs": connection.created.elapsed().as_secs(), "program": connection.target.label()
            }))
        }).collect();
        items.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
        items
    }
}

/// İşi bağlantıların yaşadığı ortamda yürütür; çağıran vazgeçerse iş de durur.
async fn on_runtime<T: Send + 'static>(work: impl Future<Output = Result<T, McpError>> + Send + 'static) -> Result<T, McpError> {
    struct AbortOnDrop(tokio::task::AbortHandle);
    impl Drop for AbortOnDrop {
        fn drop(&mut self) {
            self.0.abort();
        }
    }
    let task = runtime()?.spawn(work);
    let _stop = AbortOnDrop(task.abort_handle());
    task.await.unwrap_or_else(|e| Err(McpError::Broken(format!("MCP görevi durdu: {e}"))))
}

async fn call_within(ns: String, target: McpTarget, tool: String, args: Value, timeout: Duration) -> Result<Value, McpError> {
    let used = pool().connection(&ns, &target).await?;
    used.0.calls.fetch_add(1, Ordering::Relaxed);
    let result = used.0.client.call_tool(&tool, args, timeout).await;
    // Yan etkili araç sunucuda tamamlanmış olabilir; hiçbir hatada kendiliğinden yinelenmez.
    let lost = match &result {
        Err(McpError::Broken(_)) => true,
        Err(McpError::Timeout(_)) => !used.0.client.still_answers().await,
        _ => false,
    };
    if lost {
        pool().forget(&ns, &used.0).await;
    }
    result
}

/// Sıcak bağlantı üzerinden araç çağırır.
pub async fn call_tool(ns: &str, target: &McpTarget, tool: &str, args: Value) -> Result<Value, McpError> {
    on_runtime(call_within(ns.into(), target.clone(), tool.into(), args, configured_timeout(CALL_TIMEOUT))).await
}

/// Sunucunun bütün sayfalarıyla araç listesi, ham hâliyle. Yalnızca okuduğu için kopmada bir kez yinelenir.
pub async fn list_tools(ns: &str, target: &McpTarget) -> Result<Vec<Value>, McpError> {
    let (ns, target) = (ns.to_string(), target.clone());
    on_runtime(async move {
        let mut last = None;
        for _ in 0..2 {
            let used = pool().connection(&ns, &target).await?;
            match used.0.client.list_tools().await {
                Err(error @ (McpError::Broken(_) | McpError::Timeout(_))) => {
                    pool().forget(&ns, &used.0).await;
                    if matches!(error, McpError::Timeout(_)) {
                        return Err(error);
                    }
                    last = Some(error);
                }
                other => return other,
            }
        }
        Err(last.unwrap_or_else(|| McpError::Broken(format!("{ns} araç listesi alınamadı"))))
    })
    .await
}

/// `call_tool`'un eşzamansız olmayan kod için karşılığı.
pub fn call_tool_blocking(ns: &str, target: &McpTarget, tool: &str, args: Value) -> Result<Value, McpError> {
    let (tx, rx) = std::sync::mpsc::channel();
    let work = call_within(ns.into(), target.clone(), tool.into(), args, configured_timeout(CALL_TIMEOUT));
    runtime()?.spawn(async move { tx.send(work.await) });
    rx.recv().unwrap_or_else(|_| Err(McpError::Broken(format!("{ns} MCP görevi durdu"))))
}

/// Havuzdaki sıcak bağlantıların durumu.
pub fn pool_status() -> Vec<Value> {
    pool().status()
}

/// Verilen sunucunun (ya da `None` ise hepsinin) bağlantısını kapatır.
pub fn pool_reset(ns: Option<&str>) -> usize {
    pool().close(ns)
}

const TOOL_DESC_MAX_CHARS: usize = 180;
const PARAM_DESC_MAX_CHARS: usize = 90;

fn trim_schema_text(text: &str, max_chars: usize) -> String {
    let normalized = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if normalized.chars().count() <= max_chars {
        return normalized;
    }
    let cut: String = normalized.chars().take(max_chars).collect();
    let sentence_cut = cut.rfind(". ").or_else(|| cut.rfind("; "));
    if let Some(pos) = sentence_cut
        && pos > cut.len() / 2 {
            return cut[..=pos].to_string();
        }
    if let Some(space) = cut.rfind(' ')
        && space > cut.len() / 2 {
            return format!("{}…", &cut[..space]);
        }
    format!("{cut}…")
}

fn compact_schema_node(node: Value) -> Value {
    match node {
        Value::Array(arr) => Value::Array(arr.into_iter().map(compact_schema_node).collect()),
        Value::Object(map) => {
            let mut out = serde_json::Map::with_capacity(map.len());
            for (k, v) in map {
                if k == "default" && v.is_null() {
                    continue;
                }
                if matches!(k.as_str(), "title" | "examples") && !v.is_object() {
                    continue;
                }
                // `additionalProperties: false` katı şema kısıtlamasıdır, korunmalıdır;
                // yalnızca varsayılan olan `additionalProperties: true` atılır.
                if k == "additionalProperties" && v == Value::Bool(true) {
                    continue;
                }
                if k == "description"
                    && let Some(s) = v.as_str() {
                        out.insert(k, Value::String(trim_schema_text(s, PARAM_DESC_MAX_CHARS)));
                        continue;
                    }
                out.insert(k, compact_schema_node(v));
            }
            if let Some(Value::Array(any_of)) = out.get("anyOf").cloned() {
                let filtered: Vec<Value> = any_of
                    .into_iter()
                    .filter(|s| s != &json!({"type": "null"}))
                    .collect();
                if filtered.len() == 1 {
                    if let Some(Value::Object(single)) = filtered.into_iter().next() {
                        out.remove("anyOf");
                        for (sk, sv) in single {
                            out.entry(sk).or_insert(sv);
                        }
                    }
                } else if !filtered.is_empty() {
                    out.insert("anyOf".to_string(), Value::Array(filtered));
                }
            }
            Value::Object(out)
        }
        other => other,
    }
}

/// `tools/list` çıktısındaki gereksiz şema meta verilerini atar ve uzun açıklamaları kısaltır.
/// Araç adı, parametre adları, tipler, `enum`, `required` ve `additionalProperties: false` alanları korunur.
pub fn compact_mcp_tools(tools: Vec<Value>) -> Vec<Value> {
    tools
        .into_iter()
        .map(|mut tool| {
            if let Some(obj) = tool.as_object_mut() {
                for noisy in ["outputSchema", "annotations", "_meta", "title"] {
                    obj.remove(noisy);
                }
                if let Some(desc) = obj.get("description").and_then(|v| v.as_str()) {
                    obj.insert(
                        "description".to_string(),
                        Value::String(trim_schema_text(desc, TOOL_DESC_MAX_CHARS)),
                    );
                }
                if let Some(schema) = obj.remove("inputSchema") {
                    let mut compacted = compact_schema_node(schema);
                    if let Some(s_obj) = compacted.as_object_mut() {
                        s_obj.remove("$schema");
                    }
                    obj.insert("inputSchema".to_string(), compacted);
                }
            }
            tool
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    /// Test programını ikinci kez, yalnızca `mock_server` testini çalıştıran bir MCP sunucusu olarak açar.
    /// `role` hiçbir testin adı olmadığından test koşucusu onu yok sayar; sunucu ise davranışını ondan okur.
    struct Mock {
        target: McpTarget,
    }

    impl Mock {
        fn new(role: &str) -> Self {
            let exe = std::env::current_exe().unwrap().display().to_string();
            let target = McpTarget::stdio(&exe, &["--exact", "mcp_client::tests::mock_server", "--nocapture", &format!("mock:{role}")]);
            Self { target }
        }

        fn call(&self, ns: &str, tool: &str) -> Result<Value, McpError> {
            call_tool_blocking(ns, &self.target, tool, json!({}))
        }

        fn ask(&self, ns: &str, tool: &str) -> String {
            self.call(ns, tool).unwrap()["content"][0]["text"].as_str().unwrap().to_string()
        }

        fn pid(&self, ns: &str) -> String {
            self.ask(ns, "echo_pid")
        }
    }

    fn block<T>(work: impl Future<Output = T>) -> T {
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(work)
    }

    fn counter_file(name: &str) -> PathBuf {
        let file = std::env::temp_dir().join(format!("minus_mcp_{name}_{}.txt", std::process::id()));
        let _ = std::fs::remove_file(&file);
        file
    }

    fn count_calls(file: &Path) -> usize {
        let count = std::fs::read_to_string(file).unwrap_or_default().lines().count();
        let _ = std::fs::remove_file(file);
        count
    }

    #[test]
    fn mock_server() {
        let Some(role) = std::env::args().find_map(|a| a.strip_prefix("mock:").map(String::from)) else {
            return;
        };
        let count_call = || {
            let mut file = std::fs::File::options().create(true).append(true).open(&role).unwrap();
            writeln!(file, "1").unwrap();
        };
        let send = |value: Value| {
            let mut out = std::io::stdout().lock();
            writeln!(out, "{value}").unwrap();
            out.flush().unwrap();
        };
        // Test koşucusu satırı yarım bırakır; ilk yanıt ona yapışmasın.
        println!();
        match role.as_str() {
            "flood" => std::io::stdout().write_all("not-json\n".repeat(4500).as_bytes()).unwrap(),
            "quit" => {
                eprintln!("ayar dosyası yok");
                std::process::exit(0);
            }
            "silent" => std::thread::sleep(Duration::from_secs(30)),
            _ => {}
        }
        for line in std::io::stdin().lines() {
            let msg: Value = serde_json::from_str(&line.unwrap()).unwrap();
            if msg["method"] == "notifications/cancelled" && role.ends_with(".txt") {
                count_call();
            }
            let Some(id) = msg.get("id").cloned().filter(|_| msg.get("method").is_some()) else { continue };
            let tool = msg.pointer("/params/name").and_then(Value::as_str).unwrap_or_default().to_string();
            let text = |t: String| json!({ "content": [{ "type": "text", "text": t }] });
            let result = match (msg["method"].as_str().unwrap_or_default(), tool.as_str()) {
                ("initialize", _) if role == "modern" => {
                    send(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": "initialize yok" } }));
                    continue;
                }
                ("server/discover", _) => json!({
                    "resultType": "complete", "supportedVersions": ["2026-07-28"], "capabilities": { "tools": {} }, "serverInfo": { "name": "m", "version": "1" }, "ttlMs": 0, "cacheScope": "private"
                }),
                ("initialize", _) => json!({ "protocolVersion": "2024-11-05", "capabilities": { "tools": {} }, "serverInfo": { "name": "mock", "version": "1" } }),
                ("ping", _) if role == "hung" || tool == "hang" => continue,
                ("ping", _) => json!({}),
                ("tools/list", _) => match msg.pointer("/params/cursor").and_then(Value::as_str) {
                    None => json!({ "tools": [{ "name": "one", "inputSchema": { "type": "object" }, "annotations": { "readOnlyHint": true } }], "nextCursor": "2" }),
                    Some(_) => json!({ "tools": [{ "name": "two", "inputSchema": { "type": "object" } }] }),
                },
                (_, "crash") => {
                    count_call();
                    std::process::exit(42);
                }
                (_, "hang") => {
                    count_call();
                    std::thread::sleep(Duration::from_secs(30));
                    continue;
                }
                (_, "never") => continue,
                (_, "slow") => {
                    std::thread::spawn(move || {
                        std::thread::sleep(Duration::from_millis(500));
                        send(json!({ "jsonrpc": "2.0", "id": id, "result": { "content": [{ "type": "text", "text": "slow" }] } }));
                    });
                    continue;
                }
                // Sunucunun kendi isteği aynı numarayı taşır; yanıtla karıştırılmamalı.
                (_, "asks_back") => {
                    send(json!({ "jsonrpc": "2.0", "id": id, "method": "ping" }));
                    text("sorduktan sonra".into())
                }
                (_, "env") => text(std::env::var("MOCK_KEY").unwrap_or_else(|_| "yok".into())),
                (_, "refuse") => {
                    send(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32602, "message": "geçersiz yol" } }));
                    continue;
                }
                _ => text(std::process::id().to_string()),
            };
            send(json!({ "jsonrpc": "2.0", "id": id, "result": result }));
            if role == "deaf" {
                std::thread::sleep(Duration::from_secs(30));
            }
        }
    }

    #[test]
    fn pool_reuses_same_pid_and_resets_cleanly() {
        let (mock, ns) = (Mock::new("plain"), "test_warm_reuse");
        let first = mock.pid(ns);
        assert_eq!(first, mock.pid(ns));
        assert_eq!(first, mock.pid(ns));
        let status = pool_status();
        let entry = status.iter().find(|x| x["name"] == ns).unwrap();
        assert_eq!(entry["call_count"], json!(3));
        assert_eq!(entry["busy"], json!(false));

        assert_eq!(pool_reset(Some(ns)), 1);
        assert!(pool_status().iter().all(|x| x["name"] != ns));
        assert_ne!(first, mock.pid(ns), "sıfırlamadan sonra yeni süreç açılmalı");
        pool_reset(Some(ns));
    }

    #[test]
    fn changed_args_replace_the_warm_process() {
        let ns = "test_args_change";
        let first = Mock::new("plain").pid(ns);
        assert_ne!(first, Mock::new("plain-v2").pid(ns));
        pool_reset(Some(ns));
    }

    #[test]
    fn concurrent_calls_share_one_process_and_do_not_queue() {
        let (mock, ns) = (Mock::new("plain"), "test_hammer");
        let first = mock.pid(ns);
        let started = Instant::now();
        std::thread::scope(|s| (0..6).for_each(|_| drop(s.spawn(|| assert_eq!(mock.ask(ns, "slow"), "slow")))));
        assert!(started.elapsed() < Duration::from_millis(1500), "altı yarım saniyelik çağrı yan yana yürümeli: {:?}", started.elapsed());
        assert_eq!(first, mock.pid(ns));
        let status = pool_status();
        let entry = status.iter().find(|x| x["name"] == ns).unwrap();
        assert_eq!(entry["call_count"], json!(8));
        pool_reset(Some(ns));
    }

    #[test]
    fn a_server_that_quits_at_once_is_a_clear_error() {
        let error = Mock::new("quit").call("test_garbage", "x").unwrap_err().to_string();
        assert!(error.contains("beklenmedik şekilde kapandı") && error.contains("ayar dosyası yok"), "{error}");
        assert_eq!(pool_reset(Some("nonexistent_xyz")), 0);
        let missing = call_tool_blocking("test_missing", &McpTarget::stdio("minus-boyle-bir-program-yok", &[]), "x", json!({})).unwrap_err().to_string();
        assert!(missing.contains("başlatılamadı"), "{missing}");
    }

    #[test]
    fn client_rejects_hung_server_via_timeout_and_kills_child() {
        let started = Instant::now();
        let mock = Mock::new("silent");
        let result = block(async { on_runtime(async move { McpClient::connect("test_hung_init", &mock.target, Duration::from_millis(1500)).await }).await });
        let error = result.err().expect("Donan MCP başlatması zaman aşımı hatası dönmeli").to_string();
        assert!(error.contains("zaman aşımına uğradı"), "Beklenen timeout hatası: {error}");
        assert!(started.elapsed() < Duration::from_secs(8), "{:?}", started.elapsed());
    }

    #[test]
    fn newer_servers_without_initialize_still_connect() {
        let (mock, ns) = (Mock::new("modern"), "test_modern");
        assert!(!mock.pid(ns).is_empty());
        pool_reset(Some(ns));
    }

    #[test]
    fn all_pages_of_the_tool_list_are_read() {
        let (mock, ns) = (Mock::new("plain"), "test_pages");
        let tools = block(list_tools(ns, &mock.target)).unwrap();
        assert_eq!(tools.iter().map(|t| t["name"].as_str().unwrap()).collect::<Vec<_>>(), ["one", "two"]);
        assert_eq!(tools[0]["annotations"]["readOnlyHint"], true);
        pool_reset(Some(ns));
    }

    #[test]
    fn a_question_from_the_server_is_not_mistaken_for_the_answer() {
        let (mock, ns) = (Mock::new("plain"), "test_asks_back");
        assert_eq!(mock.ask(ns, "asks_back"), "sorduktan sonra");
        let refused = mock.call(ns, "refuse").unwrap_err();
        assert!(matches!(&refused, McpError::Server(text) if text == "geçersiz yol"), "{refused:?}");
        assert_eq!(mock.ask(ns, "asks_back"), "sorduktan sonra", "reddedilen istek oturumu bozmamalı");
        pool_reset(Some(ns));
    }

    #[test]
    fn configured_variables_reach_the_server_and_changing_them_reconnects() {
        let ns = "test_env";
        let with = |value: Option<&str>| {
            let mut mock = Mock::new("plain");
            if let (McpTarget::Stdio { env, .. }, Some(value)) = (&mut mock.target, value) {
                env.push(("MOCK_KEY".into(), value.into()));
            }
            mock.ask(ns, "env")
        };
        assert_eq!((with(Some("bir")), with(Some("iki")), with(None)), ("bir".into(), "iki".into(), "yok".into()));
        pool_reset(Some(ns));
    }

    #[test]
    fn programs_without_extension_are_found_like_in_a_shell() {
        let dir = std::env::temp_dir().join(format!("minus_mcp_path_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for name in ["npx", "npx.cmd", "uvx.exe", "sürüm.1.cmd"] {
            std::fs::write(dir.join(name), "").unwrap();
        }
        let path = dir.display().to_string();
        let find = |name: &str| resolve_program(name, &path, ".COM;.EXE;.BAT;.CMD").file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!(find("npx"), "npx.cmd", "uzantısız dosya kabuk betiğidir, Windows çalıştıramaz");
        assert_eq!((find("uvx"), find("uvx.exe"), find("sürüm.1")), ("uvx.exe".into(), "uvx.exe".into(), "sürüm.1.cmd".into()));
        assert_eq!(find("yok"), "yok");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn a_cmd_launcher_works_as_a_server() {
        let dir = std::env::temp_dir().join(format!("minus_mcp_cmd_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = std::env::current_exe().unwrap();
        std::fs::write(dir.join("sunucu.cmd"), format!("@\"{}\" --exact mcp_client::tests::mock_server --nocapture %1\r\n", exe.display())).unwrap();
        let target = McpTarget::stdio(&dir.join("sunucu").display().to_string(), &["mock:plain"]);
        let answer = call_tool_blocking("test_cmd", &target, "echo_pid", json!({}));
        pool_reset(Some("test_cmd"));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(answer.is_ok(), "{answer:?}");
    }

    #[test]
    fn pool_status_does_not_block_while_slot_is_locked() {
        let slot = pool().slot("test_busy_nonblock").unwrap();
        let held = slot.try_lock().unwrap();
        let started = Instant::now();
        let status = pool_status();
        assert!(started.elapsed() < Duration::from_secs(1), "pool_status bloklanmamalı");
        assert_eq!(status.iter().find(|x| x["name"] == "test_busy_nonblock").unwrap()["busy"], json!(true));
        drop(held);
        pool_reset(Some("test_busy_nonblock"));
    }

    fn call_for(mock: &Mock, ns: &str, tool: &str, timeout: Duration) -> Result<Value, McpError> {
        block(on_runtime(call_within(ns.into(), mock.target.clone(), tool.into(), json!({}), timeout)))
    }

    #[test]
    fn timed_out_tool_call_is_never_retried() {
        let (counter, ns) = (counter_file("timeout"), "test_no_retry_on_timeout");
        let mock = Mock::new(&counter.display().to_string());
        let first = mock.pid(ns);
        let error = call_for(&mock, ns, "hang", Duration::from_secs(1)).unwrap_err();
        assert!(matches!(&error, McpError::Timeout(text) if text.contains("zaman aşımına uğradı")), "{error}");
        assert_eq!(count_calls(&counter), 1, "yan etkili araç ikinci kez çalıştırılmamalı");
        assert_ne!(first, mock.pid(ns), "donan sunucu yenilenmeli");
        pool_reset(Some(ns));
    }

    #[test]
    fn a_slow_tool_does_not_cost_the_session() {
        let (mock, ns) = (Mock::new("plain"), "test_slow_keeps");
        let first = mock.pid(ns);
        let error = call_for(&mock, ns, "never", Duration::from_millis(400)).unwrap_err();
        assert!(matches!(error, McpError::Timeout(_)), "{error}");
        assert_eq!(first, mock.pid(ns), "yanıt veren sunucunun tarayıcı gibi durumu korunmalı");
        pool_reset(Some(ns));
    }

    #[test]
    fn an_abandoned_call_is_cancelled_on_the_server() {
        let (counter, ns) = (counter_file("cancel"), "test_cancel");
        let mock = Mock::new(&counter.display().to_string());
        mock.pid(ns);
        block(async {
            let call = call_tool(ns, &mock.target, "never", json!({}));
            assert!(tokio::time::timeout(Duration::from_millis(400), call).await.is_err());
        });
        let told = (0..500).any(|_| {
            std::thread::sleep(Duration::from_millis(20));
            count_calls(&counter) == 1
        });
        pool_reset(Some(ns));
        assert!(told, "sunucu vazgeçildiğini öğrenmeli");
    }

    #[test]
    fn mid_call_crash_tool_call_is_never_retried_and_next_call_recovers() {
        let (counter, ns) = (counter_file("crash"), "test_no_retry_on_crash");
        let mock = Mock::new(&counter.display().to_string());
        let first = mock.pid(ns);
        assert!(matches!(mock.call(ns, "crash"), Err(McpError::Broken(_))));
        assert_eq!(count_calls(&counter), 1, "yan etkili araç ikinci kez çalıştırılmamalı");
        assert_ne!(first, mock.pid(ns), "sonraki çağrı yeni süreçle toparlanmalı");
        pool_reset(Some(ns));
    }

    #[test]
    fn a_server_that_stops_reading_times_out() {
        let mock = Mock::new("deaf");
        let started = Instant::now();
        // Karşı taraf okumadığı için 256 KB boruya sığmaz ve yazma sonsuza dek beklerdi.
        let result = block(on_runtime(async move {
            let client = McpClient::connect("test_stdin_pipe_full", &mock.target, Duration::from_secs(40)).await?;
            client.call_tool("x", json!({ "blob": "A".repeat(256 * 1024) }), Duration::from_millis(400)).await
        }));
        assert!(matches!(result, Err(McpError::Timeout(_))), "{result:?}");
        assert!(started.elapsed() < Duration::from_secs(20));
    }

    #[test]
    fn noise_before_the_protocol_is_skipped() {
        let (mock, ns) = (Mock::new("flood"), "test_flood_skip");
        assert!(!mock.pid(ns).is_empty());
        pool_reset(Some(ns));
    }

    #[test]
    fn pool_holds_sixteen_servers_and_drops_only_idle_ones() {
        let pool = Pool::default();
        let slots: Vec<Slot> = (0..MAX_CONNECTIONS).map(|i| pool.slot(&format!("srv_{i}")).unwrap()).collect();
        let mut held: Vec<_> = slots.iter().map(|s| s.try_lock().unwrap()).collect();
        let error = pool.slot("srv_overflow").err().unwrap().to_string();
        assert!(error.contains("havuzu dolu"), "{error}");
        assert_eq!(pool.slots().len(), MAX_CONNECTIONS);
        held.pop();
        pool.slot("srv_evict_ok").unwrap();
        assert_eq!(pool.slots().len(), MAX_CONNECTIONS);
        assert!(pool.slots().contains_key("srv_0") && !pool.slots().contains_key("srv_15"));
    }

    #[test]
    fn idle_connections_are_closed_without_a_new_call() {
        let (mock, ns) = (Mock::new("plain"), "test_idle");
        let pool = Arc::new(Pool::default());
        let open = |ns: &'static str| {
            let (pool, target) = (pool.clone(), mock.target.clone());
            block(on_runtime(async move { pool.connection(ns, &target).await })).unwrap()
        };
        drop(open("minus:test"));
        let used = open(ns);
        pool.close_idle(Duration::ZERO);
        assert_eq!(pool.status().len(), 2, "süren çağrı kapatılmamalı");
        drop(used);
        pool.close_idle(Duration::ZERO);
        assert_eq!(pool.status().iter().map(|s| s["name"].as_str().unwrap()).collect::<Vec<_>>(), ["minus:test"], "yerleşik köprü açık kalmalı");
        pool.close(None);
    }

    /// Streamable HTTP sunucusu: oturum kimliği verir, sonraki isteklerde onu ve `Accept` başlığını ister, çağrıya SSE ile yanıt verir.
    fn http_server() -> (String, Arc<Mutex<Vec<String>>>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/mcp", listener.local_addr().unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let (mut stream, log) = (stream.unwrap(), log.clone());
                std::thread::spawn(move || {
                    let mut raw = Vec::new();
                    let mut chunk = [0u8; 4096];
                    let (head, body) = loop {
                        let Ok(n @ 1..) = stream.read(&mut chunk) else { return };
                        raw.extend_from_slice(&chunk[..n]);
                        let text = String::from_utf8_lossy(&raw).into_owned();
                        let Some((head, body)) = text.split_once("\r\n\r\n") else { continue };
                        let head = head.to_ascii_lowercase();
                        let length = head.lines().find_map(|l| l.strip_prefix("content-length:")?.trim().parse().ok()).unwrap_or(0usize);
                        if body.len() >= length {
                            break (head, body.to_string());
                        }
                    };
                    let msg: Value = serde_json::from_str(&body).unwrap_or_default();
                    let method = msg["method"].as_str().unwrap_or("").to_string();
                    log.lock().unwrap().push(format!("{method}|{head}"));
                    let result = match method.as_str() {
                        "initialize" => Some(json!({ "protocolVersion": "2025-06-18", "capabilities": { "tools": {} }, "serverInfo": { "name": "h", "version": "1" } })),
                        "tools/call" => Some(json!({ "content": [{ "type": "text", "text": "http yanıtı ğüş" }] })),
                        _ => None,
                    };
                    let allowed = method == "initialize" || head.contains("mcp-session-id: oturum-1");
                    let reply = match result {
                        _ if !head.contains("text/event-stream") && head.starts_with("post") => "HTTP/1.1 406 Not Acceptable\r\ncontent-length: 0\r\nconnection: close\r\n\r\n".to_string(),
                        _ if !allowed => "HTTP/1.1 400 Bad Request\r\ncontent-length: 0\r\nconnection: close\r\n\r\n".to_string(),
                        Some(result) => {
                            let data = json!({ "jsonrpc": "2.0", "id": msg["id"], "result": result }).to_string();
                            let (kind, data) = if method == "initialize" { ("application/json", data) } else { ("text/event-stream", format!("event: message\ndata: {data}\n\n")) };
                            format!("HTTP/1.1 200 OK\r\ncontent-type: {kind}\r\nmcp-session-id: oturum-1\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{data}", data.len())
                        }
                        None if head.starts_with("get") => "HTTP/1.1 405 Method Not Allowed\r\ncontent-length: 0\r\nconnection: close\r\n\r\n".to_string(),
                        None => "HTTP/1.1 202 Accepted\r\ncontent-length: 0\r\nconnection: close\r\n\r\n".to_string(),
                    };
                    let _ = stream.write_all(reply.as_bytes());
                });
            }
        });
        (url, seen)
    }

    #[test]
    fn http_servers_get_a_real_session_with_their_headers() {
        let (url, seen) = http_server();
        let target = McpTarget::Http { url, headers: vec![("Authorization".into(), "Bearer abc".into())], address: None };
        for _ in 0..2 {
            let answer = block(call_tool("test_http", &target, "x", json!({}))).unwrap();
            assert_eq!(answer["content"][0]["text"], "http yanıtı ğüş");
        }
        pool_reset(Some("test_http"));
        let seen = seen.lock().unwrap();
        assert_eq!(seen.iter().filter(|s| s.starts_with("initialize|")).count(), 1, "oturum çağrılar arasında korunmalı");
        assert!(seen.iter().filter(|s| s.contains("|post")).all(|s| s.contains("authorization: bearer abc")), "{seen:?}");
    }

    #[test]
    fn compact_mcp_tools_trims_bloat_and_preserves_schema_contract() {
        let long_desc = "This tool navigates a browser page to a target URL and waits for network idle. It supports multiple tabs, isolated profiles, custom headers, and returns a full accessibility tree snapshot for downstream automation agents.";
        let long_param = "The absolute HTTP or HTTPS URL to navigate to, including optional query parameters and hash fragments for single-page apps.";
        let raw = vec![json!({
            "name": "browser_navigate",
            "title": "Navigate",
            "description": long_desc,
            "outputSchema": {"type": "object"},
            "annotations": {"readOnlyHint": false},
            "_meta": {"internal": true},
            "inputSchema": {
                "$schema": "http://json-schema.org/draft-07/schema#",
                "type": "object",
                "additionalProperties": false,
                "required": ["url"],
                "properties": {
                    "url": {
                        "title": "URL",
                        "description": long_param,
                        "default": null,
                        "anyOf": [{"type": "string"}, {"type": "null"}]
                    },
                    "mode": {
                        "type": "string",
                        "enum": ["fast", "full"]
                    }
                }
            }
        })];
        let out = compact_mcp_tools(raw);
        assert_eq!(out.len(), 1);
        let t = &out[0];
        assert_eq!(t["name"], json!("browser_navigate"));
        assert!(t.get("outputSchema").is_none());
        assert!(t.get("annotations").is_none());
        assert!(t.get("_meta").is_none());
        assert!(t.get("title").is_none());
        assert!(t["description"].as_str().unwrap().chars().count() <= TOOL_DESC_MAX_CHARS + 1);
        let schema = &t["inputSchema"];
        assert!(schema.get("$schema").is_none());
        assert_eq!(schema["additionalProperties"], json!(false), "additionalProperties: false korunmalı");
        assert_eq!(schema["required"], json!(["url"]));
        assert_eq!(schema["properties"]["url"]["type"], json!("string"));
        assert!(schema["properties"]["url"].get("anyOf").is_none());
        assert!(schema["properties"]["url"].get("default").is_none());
        assert!(schema["properties"]["url"]["description"].as_str().unwrap().chars().count() <= PARAM_DESC_MAX_CHARS + 1);
        assert_eq!(schema["properties"]["mode"]["enum"], json!(["fast", "full"]));
    }

    #[test]
    fn p04_mcp_client_nested_schema_regression() {
        // P04-13: additionalProperties: false korunmalı, true atılmalı, iç içe properties.description kısaltılmalı
        let nested_long = "A very long nested parameter description that exceeds the ninety character limit by a wide margin so it must be truncated cleanly.";
        let compacted = compact_mcp_tools(vec![json!({
            "name": "search",
            "inputSchema": {
                "type": "object",
                "additionalProperties": true,
                "properties": {
                    "filter": {
                        "type": "object",
                        "additionalProperties": false,
                        "properties": {
                            "query": {
                                "type": "string",
                                "description": nested_long
                            }
                        }
                    }
                }
            }
        })]);
        let s = &compacted[0]["inputSchema"];
        assert!(s.get("additionalProperties").is_none(), "additionalProperties: true atılmalı");
        assert_eq!(s["properties"]["filter"]["additionalProperties"], json!(false), "iç içe additionalProperties: false korunmalı");
        let qdesc = s["properties"]["filter"]["properties"]["query"]["description"].as_str().unwrap();
        assert!(qdesc.chars().count() <= PARAM_DESC_MAX_CHARS + 1, "iç içe description kısaltılmalı: {qdesc}");
    }

    #[test]
    fn sensitive_env_key_filter_strips_secrets_and_keeps_runtime_vars() {
        assert!(is_sensitive_env_key("OPENAI_API_KEY"));
        assert!(is_sensitive_env_key("ANTHROPIC_API_KEY"));
        assert!(is_sensitive_env_key("GEMINI_API_KEY"));
        assert!(is_sensitive_env_key("CLOUDFLARE_API_TOKEN"));
        assert!(is_sensitive_env_key("STRATA_API_KEY"));
        assert!(is_sensitive_env_key("my_app_secret"));
        assert!(is_sensitive_env_key("DB_PASSWORD"));
        assert!(!is_sensitive_env_key("PATH"));
        assert!(!is_sensitive_env_key("SYSTEMROOT"));
        for key in ["SystemDrive", "SYSTEMDRIVE", "ProgramData", "PATHEXT", "windir"] {
            assert!(is_allowlisted_env_key(key), "{key}");
        }
        assert!(!is_sensitive_env_key("USERPROFILE"));
        assert!(!is_sensitive_env_key("TEMP"));
    }

    #[test]
    fn env_allowlist_clears_secrets_and_preserves_runtime_and_explicit_vars() {
        let secrets = [
            "AWS_ACCESS_KEY_ID",
            "FREESOUND_KEY",
            "KAGGLE_KEY",
            "GH_PAT",
            "DATABASE_URL",
            "COOKIE",
            "JWT",
        ];
        for s in &secrets {
            assert!(
                !is_allowlisted_env_key(s),
                "Secret key {s} must NOT be allowlisted"
            );
        }
        for allowed in MCP_ENV_ALLOWLIST {
            assert!(
                is_allowlisted_env_key(allowed),
                "Allowlisted key {allowed} must be accepted"
            );
        }

        // SAFETY: test-only env setup restored immediately after Command inspection
        let prev: Vec<(&str, Option<std::ffi::OsString>)> = secrets
            .iter()
            .map(|k| {
                let old = std::env::var_os(k);
                unsafe { std::env::set_var(k, "SUPER_SECRET_VALUE_123"); }
                (*k, old)
            })
            .collect();

        let cmd = build_command("powershell.exe", &["-NoProfile".into()], &[("MCP_EXPLICIT_VAR".into(), "explicit_ok".into())]);
        let envs: Vec<(String, Option<String>)> = cmd
            .get_envs()
            .map(|(k, v)| {
                (
                    k.to_string_lossy().into_owned(),
                    v.map(|val| val.to_string_lossy().into_owned()),
                )
            })
            .collect();

        for (k, old) in prev {
            match old {
                Some(v) => unsafe { std::env::set_var(k, v); },
                None => unsafe { std::env::remove_var(k); },
            }
        }

        for s in &secrets {
            assert!(
                !envs.iter().any(|(k, v)| k.eq_ignore_ascii_case(s) && v.is_some()),
                "Leaked secret env var {s} in child Command!"
            );
        }
        assert!(
            envs.iter()
                .any(|(k, v)| k == "MCP_EXPLICIT_VAR" && v.as_deref() == Some("explicit_ok")),
            "Explicitly configured MCP env var must be passed"
        );
    }
}

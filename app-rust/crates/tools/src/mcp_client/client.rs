//! Bir MCP sunucusuyla konuşur.

use minus_core::Locked as _;
use super::*;

/// Tek bir sunucuya açık oturum. Aynı anda birden çok çağrı taşır.
pub(super) struct McpClient {
    pub(super) ns: String,
    // Alanlar sırayla bırakılır: önce oturum (girdi kapanır), sonra süreç.
    pub(super) session: RunningService<RoleClient, ClientConfig>,
    pub(super) process: Option<Mutex<ServerProcess>>,
}

/// Sunucu çalışıyor ama bu açılış yöntemini tanımıyor.
pub(super) struct Refused;

impl McpClient {
    pub(super) async fn connect(ns: &str, target: &McpTarget, timeout: Duration) -> Result<Self, McpError> {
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

    pub(super) async fn connect_with(ns: &str, target: &McpTarget, lifecycle: ClientLifecycleMode, timeout: Duration) -> Result<Self, (Option<Refused>, McpError)> {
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

    pub(super) fn explain(&self, error: McpError) -> McpError {
        match &self.process {
            Some(process) => process.locked().explain(error),
            None => error,
        }
    }

    pub(super) fn is_alive(&self) -> bool {
        !self.session.is_closed() && self.process.as_ref().is_none_or(|p| !p.locked().exited())
    }

    pub(super) fn pid(&self) -> Option<u32> {
        self.process.as_ref().map(|p| p.locked().child.id())
    }

    pub(super) async fn request(&self, request: ClientRequest, name: &str, timeout: Duration) -> Result<Value, McpError> {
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

    pub(super) fn failure(&self, error: ServiceError, name: &str, timeout: Duration) -> McpError {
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

    pub(super) async fn list_tools(&self) -> Result<Vec<Value>, McpError> {
        let timeout = configured_timeout(CALL_TIMEOUT);
        let listed = tokio::time::timeout(timeout, self.session.peer().list_all_tools_with_max_pages(200));
        let tools = match listed.await {
            Ok(tools) => tools.map_err(|e| self.failure(e, "tools/list", timeout))?,
            Err(_) => return Err(self.failure(ServiceError::Timeout { timeout }, "tools/list", timeout)),
        };
        tools.items.into_iter().map(|t| serde_json::to_value(t).map_err(|e| McpError::Server(e.to_string()))).collect()
    }

    pub(super) async fn call_tool(&self, tool: &str, args: Value, timeout: Duration) -> Result<Value, McpError> {
        let arguments = match args {
            Value::Object(map) => map,
            Value::Null => Default::default(),
            _ => return Err(McpError::Server("araç argümanları bir JSON nesnesi olmalı".into())),
        };
        let params = CallToolRequestParams::new(tool.to_string()).with_arguments(arguments);
        self.request(ClientRequest::CallToolRequest(Request::new(params)), tool, timeout).await
    }

    /// Zaman aşımından sonra: sunucu yanıt veriyorsa yalnızca o araç yavaştır, oturum korunur.
    pub(super) async fn still_answers(&self) -> bool {
        self.request(ClientRequest::PingRequest(PingRequest::default()), "ping", PING_TIMEOUT).await.is_ok()
    }
}

/// Çağıran vazgeçerse (kullanıcı durdurdu) sunucuya da söylenir; iş arkada sürmez.
pub(super) struct CancelOnDrop {
    pub(super) peer: Peer<RoleClient>,
    pub(super) id: Option<RequestId>,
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
pub(super) fn full_error(error: &dyn std::error::Error) -> String {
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
pub(super) fn http_transport(url: &str, headers: &[(String, String)], address: Option<&(String, Vec<SocketAddr>)>) -> Result<StreamableHttpClientTransport<reqwest::Client>, String> {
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

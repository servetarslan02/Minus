//! Açık MCP bağlantılarını saklar ve yeniden kullanır.

use minus_core::Locked as _;
use super::*;

/// Bağlantılar çağıranın çalışma ortamından bağımsız yaşar: hem eşzamansız uçlar hem de düz iş parçacıkları kullanır.
pub(super) fn runtime() -> Result<&'static Runtime, McpError> {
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

pub(super) struct Connection {
    pub(super) client: McpClient,
    pub(super) target: McpTarget,
    pub(super) created: Instant,
    pub(super) last_used: Mutex<Instant>,
    pub(super) calls: AtomicU64,
    pub(super) active: AtomicUsize,
}

impl Connection {
    pub(super) fn idle(&self) -> Duration {
        self.last_used.locked().elapsed()
    }

    pub(super) fn is_busy(&self) -> bool {
        self.active.load(Ordering::SeqCst) > 0
    }

    pub(super) fn is_usable(&self) -> bool {
        self.client.is_alive() && (self.is_busy() || self.idle() < IDLE_TTL)
    }
}

/// Çağrı sürerken bağlantı boşta sayılmaz ve havuzdan atılmaz.
pub(super) struct InUse(Arc<Connection>);

impl InUse {
    pub(super) fn new(connection: Arc<Connection>) -> Self {
        connection.active.fetch_add(1, Ordering::SeqCst);
        Self(connection)
    }
}

impl Drop for InUse {
    fn drop(&mut self) {
        *self.0.last_used.locked() = Instant::now();
        self.0.active.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Bir sunucunun yeri. Kilit yalnızca bağlantı kurulurken tutulur; çağrılar yan yana yürür.
pub(super) type Slot = Arc<tokio::sync::Mutex<Option<Arc<Connection>>>>;

#[derive(Default)]
pub(super) struct Pool(Mutex<HashMap<String, Slot>>);

pub(super) fn pool() -> &'static Pool {
    static POOL: OnceLock<Pool> = OnceLock::new();
    POOL.get_or_init(Pool::default)
}

/// Minus'un yerleşik köprüleri (`minus:playwright` gibi) açık sahne ve sayfa tutar; boşta kaldıkları için kapatılmaz.
/// Kullanıcının verdiği adlarda `:` olamaz.
pub(super) fn is_pinned(ns: &str) -> bool {
    ns.starts_with("minus:")
}

impl Pool {
    pub(super) fn slots(&self) -> std::sync::MutexGuard<'_, HashMap<String, Slot>> {
        self.0.locked()
    }

    pub(super) fn slot(&self, ns: &str) -> Result<Slot, McpError> {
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

    pub(super) async fn connection(&self, ns: &str, target: &McpTarget) -> Result<InUse, McpError> {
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

    pub(super) async fn forget(&self, ns: &str, connection: &Arc<Connection>) {
        let slot = self.slots().get(&ns.to_lowercase()).cloned();
        if let Some(slot) = slot {
            let mut held = slot.lock().await;
            if held.as_ref().is_some_and(|c| Arc::ptr_eq(c, connection)) {
                *held = None;
            }
        }
    }

    pub(super) fn close_idle(&self, ttl: Duration) {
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
    pub(super) fn close(&self, ns: Option<&str>) -> usize {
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
                    minus_core::kill_process_tree(&mut process.locked().child);
                }
            }
        }
        closed
    }

    pub(super) fn status(&self) -> Vec<Value> {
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
pub(super) async fn on_runtime<T: Send + 'static>(work: impl Future<Output = Result<T, McpError>> + Send + 'static) -> Result<T, McpError> {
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

pub(super) async fn call_within(ns: String, target: McpTarget, tool: String, args: Value, timeout: Duration) -> Result<Value, McpError> {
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

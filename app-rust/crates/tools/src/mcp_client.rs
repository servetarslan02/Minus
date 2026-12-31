    use serde_json::{json, Value};
    use std::io::{BufRead, BufReader, Write};
    use std::process::{Child, Command, Stdio};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};

    const MCP_DEFAULT_INIT_TIMEOUT_SECS: u64 = 45;
    const MCP_DEFAULT_CALL_TIMEOUT_SECS: u64 = 120;
    const MCP_READER_CHANNEL_CAP: usize = 32;
    const MCP_ENV_ALLOWLIST: &[&str] = &[
        "PATH",
        "SYSTEMROOT",
        "TEMP",
        "TMP",
        "HOME",
        "USERPROFILE",
        "LANG",
        "LC_ALL",
        "NODE_ENV",
        "APPDATA",
        "LOCALAPPDATA",
        "ProgramFiles",
        "ComSpec",
    ];

    type WriteRequest = (String, SyncSender<Result<(), String>>);

    fn configured_mcp_timeout(default_secs: u64) -> Duration {
        let secs = std::env::var("MINUS_MCP_TIMEOUT_SECS")
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
            .filter(|&s| (2..=600).contains(&s))
            .unwrap_or(default_secs);
        Duration::from_secs(secs)
    }

    fn is_timeout_error_msg(err: &str) -> bool {
        err.contains("zaman aşımına uğradı")
    }

    pub struct McpClient {
        pub ns: String,
        child: Child,
        stdin_tx: Option<SyncSender<WriteRequest>>,
        rx: Receiver<Result<String, String>>,
        stderr_tail: Arc<Mutex<Vec<u8>>>,
        next_id: AtomicU64,
        last_timed_out: bool,
    }

    impl McpClient {
        pub fn spawn(ns: &str, program: &str, args: &[&str]) -> Result<Self, String> {
            Self::spawn_with_timeout(
                ns,
                program,
                args,
                configured_mcp_timeout(MCP_DEFAULT_INIT_TIMEOUT_SECS),
            )
        }

        fn is_sensitive_env_key(key: &str) -> bool {
            let up = key.to_ascii_uppercase();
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

        fn is_allowlisted_env_key(key: &str) -> bool {
            !Self::is_sensitive_env_key(key)
                && MCP_ENV_ALLOWLIST
                    .iter()
                    .any(|allowed| key.eq_ignore_ascii_case(allowed))
        }

        fn build_mcp_command(
            program: &str,
            args: &[&str],
            extra_env: &[(&str, &str)],
        ) -> Command {
            let mut cmd = Command::new(program);
            // Üst süreçteki gizli anahtarların (AWS_ACCESS_KEY_ID, GH_PAT, DATABASE_URL, JWT vb.)
            // harici MCP süreçlerine sızmaması için ortamı tamamen temizle ve yalnızca sıkı allowlist uygula.
            cmd.env_clear();
            for (k, v) in std::env::vars_os() {
                if let Some(ks) = k.to_str()
                    && Self::is_allowlisted_env_key(ks)
                {
                    cmd.env(&k, &v);
                }
            }
            for (k, v) in extra_env {
                cmd.env(k, v);
            }
            cmd.args(args)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                cmd.creation_flags(0x0800_0000);
            }
            #[cfg(unix)]
            {
                use std::os::unix::process::CommandExt;
                cmd.process_group(0);
            }
            cmd
        }

        pub fn spawn_with_timeout(
            ns: &str,
            program: &str,
            args: &[&str],
            init_timeout: Duration,
        ) -> Result<Self, String> {
            Self::spawn_with_env(ns, program, args, &[], init_timeout)
        }

        pub fn spawn_with_env(
            ns: &str,
            program: &str,
            args: &[&str],
            extra_env: &[(&str, &str)],
            init_timeout: Duration,
        ) -> Result<Self, String> {
            let mut cmd = Self::build_mcp_command(program, args, extra_env);
            let mut child = cmd
                .spawn()
                .map_err(|e| format!("{ns} başlatılamadı: {e}"))?;
            let _ = minus_core::assign_child_to_global_job(&child);
            let Some(mut stdin) = child.stdin.take() else {
                minus_core::kill_process_tree(&mut child);
                return Err(format!("{ns} stdin kanalı açılamadı"));
            };
            let Some(stdout) = child.stdout.take() else {
                minus_core::kill_process_tree(&mut child);
                return Err(format!("{ns} stdout kanalı açılamadı"));
            };
            let stderr_tail: Arc<Mutex<Vec<u8>>> = Arc::new(Mutex::new(Vec::new()));
            if let Some(mut stderr) = child.stderr.take() {
                let tail_ref = Arc::clone(&stderr_tail);
                std::thread::spawn(move || {
                    use std::io::Read;
                    const MAX_STDERR_TAIL: usize = 8192;
                    let mut chunk = [0u8; 1024];
                    loop {
                        match stderr.read(&mut chunk) {
                            Ok(0) | Err(_) => break,
                            Ok(n) => {
                                let mut g = tail_ref.lock().unwrap_or_else(|e| e.into_inner());
                                g.extend_from_slice(&chunk[..n]);
                                if g.len() > MAX_STDERR_TAIL {
                                    let excess = g.len() - MAX_STDERR_TAIL;
                                    g.drain(..excess);
                                }
                            }
                        }
                    }
                });
            }
            let (stdin_tx, stdin_rx) = mpsc::sync_channel::<WriteRequest>(1);
            std::thread::spawn(move || {
                while let Ok((line, ack_tx)) = stdin_rx.recv() {
                    let res = writeln!(stdin, "{line}")
                        .and_then(|_| stdin.flush())
                        .map_err(|e| e.to_string());
                    let is_err = res.is_err();
                    let _ = ack_tx.send(res);
                    if is_err {
                        break;
                    }
                }
            });
            let (tx, rx) = mpsc::sync_channel::<Result<String, String>>(MCP_READER_CHANNEL_CAP);
            let ns_reader = ns.to_string();
            std::thread::spawn(move || {
                use std::io::Read;
                const MAX_MCP_LINE_BYTES: u64 = 4 * 1024 * 1024;
                let mut reader = BufReader::new(stdout);
                let mut buf = Vec::with_capacity(4096);
                loop {
                    buf.clear();
                    match (&mut reader).take(MAX_MCP_LINE_BYTES + 1).read_until(b'\n', &mut buf) {
                        Ok(0) => {
                            let _ = tx.send(Err(format!(
                                "{ns_reader} sunucusu beklenmedik şekilde kapandı"
                            )));
                            break;
                        }
                        Ok(_) => {
                            if (buf.len() as u64) > MAX_MCP_LINE_BYTES {
                                let _ = tx.send(Err(format!(
                                    "{ns_reader} tek satırda 4 MB sınırını aştı (OOM koruması)"
                                )));
                                break;
                            }
                            let line = String::from_utf8_lossy(&buf).into_owned();
                            if tx.send(Ok(line)).is_err() {
                                break;
                            }
                        }
                        Err(e) => {
                            let _ = tx.send(Err(format!("{ns_reader} okuma hatası: {e}")));
                            break;
                        }
                    }
                }
            });
            let mut client = Self {
                ns: ns.to_string(),
                child,
                stdin_tx: Some(stdin_tx),
                rx,
                stderr_tail,
                next_id: AtomicU64::new(1),
                last_timed_out: false,
            };
            if let Err(e) = client.initialize_with_timeout(init_timeout) {
                client.stdin_tx = None;
                minus_core::kill_process_tree(&mut client.child);
                return Err(e);
            }
            Ok(client)
        }

        fn next_rpc_id(&self) -> u64 {
            self.next_id.fetch_add(1, Ordering::Relaxed)
        }

        pub fn send_request(&mut self, method: &str, params: Value) -> Result<Value, String> {
            self.send_request_with_timeout(
                method,
                params,
                configured_mcp_timeout(MCP_DEFAULT_CALL_TIMEOUT_SECS),
            )
        }

        fn write_line_with_timeout(
            &mut self,
            line: String,
            timeout: Duration,
            err_prefix: &str,
        ) -> Result<(), String> {
            let Some(tx) = self.stdin_tx.as_ref() else {
                return Err(format!("{} {err_prefix}: stdin kanalı kapalı", self.ns));
            };
            let (ack_tx, ack_rx) = mpsc::sync_channel(1);
            if tx.try_send((line, ack_tx)).is_err() {
                self.stdin_tx = None;
                minus_core::kill_process_tree(&mut self.child);
                self.last_timed_out = true;
                return Err(self.with_stderr_context(format!(
                    "{} {err_prefix}: stdin yazıcı meşgul veya kapandı",
                    self.ns
                )));
            }
            match ack_rx.recv_timeout(timeout) {
                Ok(Ok(())) => Ok(()),
                Ok(Err(e)) => {
                    self.stdin_tx = None;
                    minus_core::kill_process_tree(&mut self.child);
                    Err(self.with_stderr_context(format!("{} {err_prefix}: {e}", self.ns)))
                }
                Err(RecvTimeoutError::Timeout) => {
                    self.stdin_tx = None;
                    minus_core::kill_process_tree(&mut self.child);
                    self.last_timed_out = true;
                    Err(self.with_stderr_context(format!(
                        "{} zaman aşımına uğradı ({} sn, yazma/flush)",
                        self.ns,
                        timeout.as_secs().max(1)
                    )))
                }
                Err(RecvTimeoutError::Disconnected) => {
                    self.stdin_tx = None;
                    minus_core::kill_process_tree(&mut self.child);
                    Err(self.with_stderr_context(format!(
                        "{} {err_prefix}: yazıcı iş parçacığı kapandı",
                        self.ns
                    )))
                }
            }
        }

        pub fn send_request_with_timeout(
            &mut self,
            method: &str,
            params: Value,
            timeout: Duration,
        ) -> Result<Value, String> {
            let id = self.next_rpc_id();
            let req = json!({
                "jsonrpc": "2.0",
                "id": id,
                "method": method,
                "params": params
            });
            let line = serde_json::to_string(&req).map_err(|e| e.to_string())?;
            let deadline = Instant::now() + timeout;
            self.write_line_with_timeout(line, timeout, "yazma hatası")?;

            const MAX_SKIPPED_LINES: usize = 4096;
            let mut skipped = 0usize;
            loop {
                let now = Instant::now();
                if now >= deadline {
                    minus_core::kill_process_tree(&mut self.child);
                    self.last_timed_out = true;
                    return Err(self.with_stderr_context(format!(
                        "{} zaman aşımına uğradı ({} sn, yöntem: {method})",
                        self.ns,
                        timeout.as_secs().max(1)
                    )));
                }
                let rem = deadline.saturating_duration_since(now);
                let buf = match self.rx.recv_timeout(rem) {
                    Ok(Ok(s)) => s,
                    Ok(Err(e)) => {
                        minus_core::kill_process_tree(&mut self.child);
                        return Err(self.with_stderr_context(e));
                    }
                    Err(RecvTimeoutError::Timeout) => {
                        minus_core::kill_process_tree(&mut self.child);
                        self.last_timed_out = true;
                        return Err(self.with_stderr_context(format!(
                            "{} zaman aşımına uğradı ({} sn, yöntem: {method})",
                            self.ns,
                            timeout.as_secs().max(1)
                        )));
                    }
                    Err(RecvTimeoutError::Disconnected) => {
                        minus_core::kill_process_tree(&mut self.child);
                        return Err(self.with_stderr_context(format!(
                            "{} sunucusu beklenmedik şekilde kapandı",
                            self.ns
                        )));
                    }
                };
                let trimmed = buf.trim();
                if trimmed.is_empty() {
                    skipped += 1;
                    if skipped >= MAX_SKIPPED_LINES {
                        minus_core::kill_process_tree(&mut self.child);
                        return Err(format!("{} yanıt vermeden aşırı boş satır üretti", self.ns));
                    }
                    continue;
                }
                let Ok(msg) = serde_json::from_str::<Value>(trimmed) else {
                    skipped += 1;
                    if skipped <= 3 || skipped.is_multiple_of(10) {
                        let preview: String = trimmed.chars().take(120).collect();
                        eprintln!(
                            "[minus-mcp:{}] geçersiz JSON stdout satırı atlandı ({skipped}/{MAX_SKIPPED_LINES}): {preview}",
                            self.ns
                        );
                    }
                    if skipped >= MAX_SKIPPED_LINES {
                        minus_core::kill_process_tree(&mut self.child);
                        return Err(format!("{} yanıt vermeden aşırı geçersiz çıktı üretti", self.ns));
                    }
                    continue;
                };
                if msg.get("id").and_then(|v| v.as_u64()) == Some(id) {
                    if let Some(err) = msg.get("error") {
                        return Err(format!(
                            "HATA: {}",
                            err.get("message")
                                .and_then(|v| v.as_str())
                                .unwrap_or("bilinmeyen JSON-RPC hatası")
                        ));
                    }
                    return Ok(msg.get("result").cloned().unwrap_or(Value::Null));
                }
                skipped += 1;
                if skipped >= MAX_SKIPPED_LINES {
                    minus_core::kill_process_tree(&mut self.child);
                    return Err(format!("{} beklenen istek kimliği ({id}) için yanıt dönmedi", self.ns));
                }
            }
        }

        fn send_notification_with_timeout(
            &mut self,
            method: &str,
            timeout: Duration,
        ) -> Result<(), String> {
            let req = json!({ "jsonrpc": "2.0", "method": method });
            let line = serde_json::to_string(&req).map_err(|e| e.to_string())?;
            self.write_line_with_timeout(line, timeout, "bildirim hatası")
        }

        fn initialize_with_timeout(&mut self, timeout: Duration) -> Result<(), String> {
            let res = self.send_request_with_timeout(
                "initialize",
                json!({
                    "protocolVersion": "2024-11-05",
                    "capabilities": {},
                    "clientInfo": { "name": "minus-rust-mcp", "version": env!("CARGO_PKG_VERSION") }
                }),
                timeout,
            )?;
            validate_initialize_result(&self.ns, &res)?;
            self.send_notification_with_timeout("notifications/initialized", timeout)
        }

        pub fn list_tools(&mut self) -> Result<Vec<Value>, String> {
            let res = self.send_request("tools/list", json!({}))?;
            let raw = parse_list_tools_result(&self.ns, &res)?;
            Ok(compact_mcp_tools(raw))
        }

        pub fn call_tool(&mut self, name: &str, args: Value) -> Result<Value, String> {
            self.send_request("tools/call", json!({ "name": name, "arguments": args }))
        }

        fn with_stderr_context(&self, base: String) -> String {
            let raw = self
                .stderr_tail
                .lock()
                .map(|g| String::from_utf8_lossy(&g).trim().to_string())
                .unwrap_or_default();
            if raw.is_empty() {
                return base;
            }
            let chars: Vec<char> = raw.chars().collect();
            let tail: String = if chars.len() > 400 {
                chars[chars.len() - 400..].iter().collect()
            } else {
                raw
            };
            format!("{base} | stderr: {tail}")
        }
    }

    impl Drop for McpClient {
        fn drop(&mut self) {
            self.stdin_tx = None;
            minus_core::kill_process_tree(&mut self.child);
        }
    }

    // -------------------------------------------------------------------------
    // MCP Şema Kısaltıcı (`kisalt_mcp.py` + `sema.py` yerel Rust karşılığı)
    // -------------------------------------------------------------------------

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

    pub(crate) fn validate_initialize_result(ns: &str, res: &Value) -> Result<(), String> {
        let Some(obj) = res.as_object() else {
            return Err(format!("{ns} 'initialize' yanıtı geçerli bir JSON nesnesi değil"));
        };
        if let Some(pv) = obj.get("protocolVersion") {
            let valid = pv.as_str().is_some_and(|s| !s.trim().is_empty());
            if !valid {
                return Err(format!("{ns} 'initialize' yanıtında geçersiz 'protocolVersion'"));
            }
        }
        Ok(())
    }

    pub(crate) fn parse_list_tools_result(ns: &str, res: &Value) -> Result<Vec<Value>, String> {
        res.get("tools")
            .and_then(|v| v.as_array())
            .cloned()
            .ok_or_else(|| format!("{ns} 'tools/list' yanıtında geçerli 'tools' dizisi yok"))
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

    /// MCP `tools/list` çıktısındaki gereksiz şema meta verilerini atar ve uzun açıklamaları kısaltır.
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

    // -------------------------------------------------------------------------
    // Kalıcı Sıcak MCP Bağlantı Havuzu (McpConnectionPool)
    // -------------------------------------------------------------------------

    use std::collections::HashMap;
    use std::sync::{Arc, Mutex, OnceLock};
    use std::time::{Duration, Instant};

    const MCP_POOL_IDLE_TTL: Duration = Duration::from_secs(600);
    const MAX_MCP_POOL_SLOTS: usize = 16;

    struct McpPoolEntry {
        client: McpClient,
        program: String,
        args: Vec<String>,
        created_at: Instant,
        last_used: Instant,
        call_count: u64,
    }

    impl McpPoolEntry {
        fn is_alive(&mut self) -> bool {
            matches!(self.client.child.try_wait(), Ok(None))
        }

        fn matches(&self, program: &str, args: &[&str]) -> bool {
            self.program == program
                && self.args.len() == args.len()
                && self.args.iter().zip(args.iter()).all(|(a, b)| a == b)
        }
    }

    type McpSlot = Arc<Mutex<Option<McpPoolEntry>>>;

    static MCP_POOL: OnceLock<Mutex<HashMap<String, McpSlot>>> = OnceLock::new();

    fn pool() -> &'static Mutex<HashMap<String, McpSlot>> {
        MCP_POOL.get_or_init(|| Mutex::new(HashMap::new()))
    }

    fn slot_for_in(
        pool_mutex: &Mutex<HashMap<String, McpSlot>>,
        ns: &str,
    ) -> Result<McpSlot, String> {
        let key = ns.to_ascii_lowercase();
        let mut evicted_slots: Vec<McpSlot> = Vec::new();
        let target_slot = {
            let mut map = pool_mutex
                .lock()
                .map_err(|_| "MCP havuz kilidi bozuldu".to_string())?;
            // Önce TTL'si dolmuş veya ölmüş boşta yuvaları proaktif olarak temizle
            // (kilidi bıraktıktan sonra sonlandırılır).
            let stale_keys: Vec<String> = map
                .iter()
                .filter_map(|(k, slot)| {
                    if k == &key {
                        return None;
                    }
                    if let Ok(mut guard) = slot.try_lock() {
                        match guard.as_mut() {
                            Some(e) => {
                                if e.last_used.elapsed() >= MCP_POOL_IDLE_TTL || !e.is_alive() {
                                    Some(k.clone())
                                } else {
                                    None
                                }
                            }
                            None => None,
                        }
                    } else {
                        None
                    }
                })
                .collect();
            for sk in stale_keys {
                if let Some(slot) = map.remove(&sk) {
                    evicted_slots.push(slot);
                }
            }
            if !map.contains_key(&key) && map.len() >= MAX_MCP_POOL_SLOTS {
                // Havuz 16 yuvayı aşarsa en eski boşta duran sıcak bağlantıyı haritadan çıkar;
                // kilidi bıraktıktan sonra sonlandır (taskkill/wait asla MCP_POOL kilidi altında çalışmamalı).
                let mut oldest: Option<(String, Instant)> = None;
                for (k, slot) in map.iter() {
                    if let Ok(guard) = slot.try_lock() {
                        let ts = guard.as_ref().map(|e| e.last_used).unwrap_or_else(Instant::now);
                        if oldest.as_ref().is_none_or(|(_, old_ts)| ts < *old_ts) {
                            oldest = Some((k.clone(), ts));
                        }
                    }
                }
                let Some((evict_k, _)) = oldest else {
                    return Err(format!(
                        "MCP havuzu dolu ({MAX_MCP_POOL_SLOTS}/{MAX_MCP_POOL_SLOTS} yuva meşgul); '{ns}' açılamadı"
                    ));
                };
                if let Some(slot) = map.remove(&evict_k) {
                    evicted_slots.push(slot);
                }
            }
            map.entry(key)
                .or_insert_with(|| Arc::new(Mutex::new(None)))
                .clone()
        };
        for slot in evicted_slots {
            if let Ok(mut g) = slot.lock() {
                *g = None;
            }
        }
        Ok(target_slot)
    }

    fn slot_for(ns: &str) -> Result<McpSlot, String> {
        slot_for_in(pool(), ns)
    }

    /// Ortak havuz işlemi: sunucu bazlı (`McpSlot`) kilit altında sıcak MCP istemcisini alır.
    /// `allow_retry_on_disconnect`: yalnızca idempotent salt-okunur çağrılarda (`tools/list`) `true` olmalıdır;
    /// yan etkili `tools/call` çağrılarında hem timeout hem mid-call crash durumunda otomatik tekrar yapılmaz.
    fn with_pooled_client<T, F>(
        ns: &str,
        program: &str,
        args: &[&str],
        allow_retry_on_disconnect: bool,
        mut op: F,
    ) -> Result<T, String>
    where
        F: FnMut(&mut McpClient) -> Result<T, String>,
    {
        let slot = slot_for(ns)?;
        let mut guard = slot
            .lock()
            .map_err(|_| format!("'{ns}' MCP slot kilidi bozuldu"))?;

        let need_respawn = match guard.as_mut() {
            Some(e) => {
                e.last_used.elapsed() >= MCP_POOL_IDLE_TTL
                    || !e.matches(program, args)
                    || !e.is_alive()
            }
            None => true,
        };
        if need_respawn {
            *guard = None;
            let client = McpClient::spawn(ns, program, args)?;
            let now = Instant::now();
            *guard = Some(McpPoolEntry {
                client,
                program: program.to_string(),
                args: args.iter().map(|s| (*s).to_string()).collect(),
                created_at: now,
                last_used: now,
                call_count: 0,
            });
        }

        let res = {
            let Some(e) = guard.as_mut() else {
                return Err(format!("'{ns}' MCP istemcisi başlatılamadı"));
            };
            e.client.last_timed_out = false;
            match op(&mut e.client) {
                Ok(val) => Ok(val),
                // Zaman aşımında (timeout) yan etkili araç çağrısı sunucuda tamamlanmış olabilir:
                // ASLA otomatik yeniden başlatıp 2. kez çalıştırma!
                Err(err) if e.client.last_timed_out || is_timeout_error_msg(&err) => {
                    *guard = None;
                    Err(err)
                }
                Err(err) if allow_retry_on_disconnect && !err.starts_with("HATA:") && !e.is_alive() => {
                    *guard = None;
                    let client = McpClient::spawn(ns, program, args)?;
                    let now = Instant::now();
                    *guard = Some(McpPoolEntry {
                        client,
                        program: program.to_string(),
                        args: args.iter().map(|s| (*s).to_string()).collect(),
                        created_at: now,
                        last_used: now,
                        call_count: 0,
                    });
                    if let Some(restarted) = guard.as_mut() {
                        op(&mut restarted.client)
                    } else {
                        Err(format!("'{ns}' MCP istemcisi yeniden başlatılamadı"))
                    }
                }
                Err(err) => {
                    if !err.starts_with("HATA:") && !e.is_alive() {
                        *guard = None;
                    }
                    Err(err)
                }
            }
        };

        let transport_broken = matches!(&res, Err(e) if !e.starts_with("HATA:"));
        if transport_broken {
            *guard = None;
        } else if let Some(e) = guard.as_mut() {
            e.last_used = Instant::now();
            e.call_count += 1;
            if !e.is_alive() {
                *guard = None;
            }
        }
        res
    }

    /// Havuzdaki sıcak MCP istemcisi üzerinden araç çağırır (yan etkili araçlarda otomatik tekrar yapılmaz).
    pub fn call_tool_pooled(
        ns: &str,
        program: &str,
        args: &[&str],
        tool_name: &str,
        tool_args: Value,
    ) -> Result<Value, String> {
        with_pooled_client(ns, program, args, false, |c| c.call_tool(tool_name, tool_args.clone()))
    }

    /// Havuzdaki sıcak MCP istemcisi üzerinden araç listesini alır (idempotent olduğu için kopmada 1 kez yenilenir).
    pub fn list_tools_pooled(ns: &str, program: &str, args: &[&str]) -> Result<Vec<Value>, String> {
        with_pooled_client(ns, program, args, true, |c| c.list_tools())
    }

    /// Havuzdaki tüm sıcak MCP bağlantılarının durumunu döndürür.
    pub fn reset_all_pooled_clients() {
        let slots: Vec<McpSlot> = {
            let Ok(mut map) = pool().lock() else {
                return;
            };
            map.drain().map(|(_, s)| s).collect()
        };
        for slot in slots {
            if let Ok(mut guard) = slot.lock() {
                *guard = None;
            }
        }
    }

    pub fn pool_status() -> Vec<Value> {
        let slots: Vec<(String, McpSlot)> = {
            let Ok(map) = pool().lock() else {
                return Vec::new();
            };
            map.iter().map(|(k, v)| (k.clone(), v.clone())).collect()
        };
        let mut items: Vec<Value> = Vec::new();
        for (key, slot) in slots {
            match slot.try_lock() {
                Ok(mut guard) => {
                    if let Some(e) = guard.as_mut() {
                        if e.last_used.elapsed() >= MCP_POOL_IDLE_TTL || !e.is_alive() {
                            *guard = None;
                            continue;
                        }
                        items.push(json!({
                            "name": e.client.ns,
                            "warm": true,
                            "alive": true,
                            "busy": false,
                            "pid": e.client.child.id(),
                            "call_count": e.call_count,
                            "idle_secs": e.last_used.elapsed().as_secs(),
                            "uptime_secs": e.created_at.elapsed().as_secs(),
                            "program": e.program,
                        }));
                    }
                }
                Err(std::sync::TryLockError::WouldBlock) => {
                    // Aktif çağrı süren slotta UI/API 120 sn bloklanmamalı.
                    items.push(json!({
                        "name": key,
                        "warm": true,
                        "alive": true,
                        "busy": true,
                    }));
                }
                Err(std::sync::TryLockError::Poisoned(_)) => continue,
            }
        }
        items.sort_by(|a, b| {
            a["name"]
                .as_str()
                .unwrap_or("")
                .cmp(b["name"].as_str().unwrap_or(""))
        });
        items
    }

    /// Belirtilen MCP'yi (veya `None` ise tüm havuzu) sıfırlar/kapatır.
    pub fn pool_reset(ns: Option<&str>) -> usize {
        let targets: Vec<McpSlot> = {
            let Ok(mut map) = pool().lock() else {
                return 0;
            };
            match ns.map(|s| s.trim()).filter(|s| !s.is_empty()) {
                Some(target) => map
                    .remove(&target.to_ascii_lowercase())
                    .into_iter()
                    .collect(),
                None => map.drain().map(|(_, v)| v).collect(),
            }
        };
        let mut closed = 0usize;
        for slot in targets {
            if let Ok(mut guard) = slot.lock()
                && guard.take().is_some() {
                    closed += 1;
                }
        }
        closed
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn ps_mock_mcp_script() -> &'static str {
            r#"
$ErrorActionPreference = 'Stop'
while ($null -ne ($line = [Console]::In.ReadLine())) {
  if ([string]::IsNullOrWhiteSpace($line)) { continue }
  $msg = $line | ConvertFrom-Json
  if ($null -eq $msg.id) { continue }
  if ($msg.method -eq 'initialize') {
    $resp = @{ jsonrpc='2.0'; id=$msg.id; result=@{ protocolVersion='2024-11-05'; serverInfo=@{ name='mock'; version='1.0' } } } | ConvertTo-Json -Compress -Depth 6
    [Console]::Out.WriteLine($resp)
    [Console]::Out.Flush()
  } elseif ($msg.method -eq 'tools/list') {
    $resp = @{ jsonrpc='2.0'; id=$msg.id; result=@{ tools=@(@{ name='echo_pid' }) } } | ConvertTo-Json -Compress -Depth 6
    [Console]::Out.WriteLine($resp)
    [Console]::Out.Flush()
  } elseif ($msg.method -eq 'tools/call') {
    if ($msg.params.name -eq 'die_now') { [Environment]::Exit(42) }
    $resp = @{ jsonrpc='2.0'; id=$msg.id; result=@{ pid=$PID; tool=$msg.params.name } } | ConvertTo-Json -Compress -Depth 6
    [Console]::Out.WriteLine($resp)
    [Console]::Out.Flush()
  }
}
"#
        }

        #[test]
        fn pool_reuses_same_pid_and_resets_cleanly() {
            let script = ps_mock_mcp_script();
            let args = ["-NoProfile", "-Command", script];

            let r1 = call_tool_pooled("test_warm_reuse", "powershell.exe", &args, "echo_pid", json!({})).unwrap();
            let r2 = call_tool_pooled("test_warm_reuse", "powershell.exe", &args, "echo_pid", json!({})).unwrap();
            let r3 = call_tool_pooled("test_warm_reuse", "powershell.exe", &args, "echo_pid", json!({})).unwrap();
            let pid1 = r1["pid"].as_u64().unwrap();
            assert_eq!(pid1, r2["pid"].as_u64().unwrap(), "2. çağrı aynı sıcak PID'i kullanmalı");
            assert_eq!(pid1, r3["pid"].as_u64().unwrap(), "3. çağrı aynı sıcak PID'i kullanmalı");

            let st = pool_status();
            let entry = st.iter().find(|x| x["name"] == "test_warm_reuse").unwrap();
            assert_eq!(entry["call_count"], json!(3));

            assert_eq!(pool_reset(Some("test_warm_reuse")), 1);
            assert!(pool_status().iter().all(|x| x["name"] != "test_warm_reuse"));

            let r4 = call_tool_pooled("test_warm_reuse", "powershell.exe", &args, "echo_pid", json!({})).unwrap();
            assert_ne!(pid1, r4["pid"].as_u64().unwrap(), "Reset sonrası yeni PID başlamalı");
            let _ = pool_reset(Some("test_warm_reuse"));
        }

        #[test]
        fn pool_recovers_from_mid_call_crash_and_args_change() {
            let script = ps_mock_mcp_script();
            let args1 = ["-NoProfile", "-Command", script];
            let r1 = call_tool_pooled("test_crash_rec", "powershell.exe", &args1, "echo_pid", json!({})).unwrap();
            let pid1 = r1["pid"].as_u64().unwrap();

            // Süreci zorla öldüren çağrı -> otomatik tek seferlik yeniden başlatma ile die_now yine ölse bile hata dönmeli,
            // sonraki normal çağrı ise temiz toparlanmalı
            let crash_err = call_tool_pooled("test_crash_rec", "powershell.exe", &args1, "die_now", json!({}));
            assert!(crash_err.is_err(), "Ölen süreç hata dönmeli");

            let r2 = call_tool_pooled("test_crash_rec", "powershell.exe", &args1, "echo_pid", json!({})).unwrap();
            let pid2 = r2["pid"].as_u64().unwrap();
            assert_ne!(pid1, pid2, "Çökme sonrası yeni süreç başlatılmalı");

            // Argüman değişince eski süreç bırakılıp yenisi açılmalı
            let script2 = format!("{script}\n# v2");
            let args2 = ["-NoProfile", "-Command", script2.as_str()];
            let r3 = call_tool_pooled("test_crash_rec", "powershell.exe", &args2, "echo_pid", json!({})).unwrap();
            assert_ne!(pid2, r3["pid"].as_u64().unwrap(), "Argüman değişiminde yeni PID başlatılmalı");
            let _ = pool_reset(Some("test_crash_rec"));
        }

        #[test]
        fn pool_handles_concurrent_hammer_without_duplicate_or_panic() {
            let script = ps_mock_mcp_script();
            let pids: Vec<u64> = std::thread::scope(|s| {
                let mut handles = Vec::new();
                for _ in 0..6 {
                    handles.push(s.spawn(|| {
                        let args = ["-NoProfile", "-Command", script];
                        let r = call_tool_pooled("test_hammer", "powershell.exe", &args, "echo_pid", json!({})).unwrap();
                        r["pid"].as_u64().unwrap()
                    }));
                }
                handles.into_iter().map(|h| h.join().unwrap()).collect()
            });
            assert!(pids.iter().all(|&p| p == pids[0]), "Eşzamanlı 6 çağrı aynı tek sıcak PID'i paylaşmalı: {pids:?}");
            let st = pool_status();
            let entry = st.iter().find(|x| x["name"] == "test_hammer").unwrap();
            assert_eq!(entry["call_count"], json!(6));
            let _ = pool_reset(Some("test_hammer"));
        }

        #[test]
        fn client_rejects_garbage_and_immediate_eof_without_hang() {
            let err = McpClient::spawn(
                "test_garbage",
                "powershell.exe",
                &["-NoProfile", "-Command", "Write-Output 'not json'; exit 0"],
            );
            assert!(err.is_err(), "Geçersiz çıktı + ani kapanma temiz hata dönmeli");
            assert_eq!(pool_reset(Some("nonexistent_xyz")), 0);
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
        fn p04_mcp_client_initialize_validation_list_tools_and_nested_schema_regression() {
            // P04-12: initialize yanıtı nesne ve geçerli protocolVersion doğrulaması
            assert!(validate_initialize_result("t", &Value::Null).is_err());
            assert!(validate_initialize_result("t", &json!([1, 2])).is_err());
            assert!(validate_initialize_result("t", &json!({"protocolVersion": ""})).is_err());
            assert!(validate_initialize_result("t", &json!({"protocolVersion": 123})).is_err());
            assert!(validate_initialize_result("t", &json!({"protocolVersion": "2024-11-05"})).is_ok());
            assert!(validate_initialize_result("t", &json!({"capabilities": {}})).is_ok());

            // P04-14: tools/list yanıtında 'tools' dizisi eksikse sessizce boş dönmemeli, Err dönmeli
            assert!(parse_list_tools_result("t", &json!({})).is_err());
            assert!(parse_list_tools_result("t", &json!({"tools": "bad"})).is_err());
            assert_eq!(parse_list_tools_result("t", &json!({"tools": []})).unwrap().len(), 0);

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
        fn client_rejects_hung_server_via_timeout_and_kills_child() {
            let t0 = Instant::now();
            let err = McpClient::spawn_with_timeout(
                "test_hung_init",
                "powershell.exe",
                &["-NoProfile", "-Command", "Start-Sleep -Seconds 30"],
                Duration::from_millis(500),
            );
            let elapsed = t0.elapsed();
            let msg = err.err().expect("Donan MCP başlatması zaman aşımı hatası dönmeli");
            assert!(msg.contains("zaman aşımına uğradı"), "Beklenen timeout hatası: {msg}");
            assert!(elapsed < Duration::from_secs(5), "Timeout 5 sn'den kısa sürede kesmeli: {elapsed:?}");
        }

        #[test]
        fn sensitive_env_key_filter_strips_secrets_and_keeps_runtime_vars() {
            assert!(McpClient::is_sensitive_env_key("OPENAI_API_KEY"));
            assert!(McpClient::is_sensitive_env_key("ANTHROPIC_API_KEY"));
            assert!(McpClient::is_sensitive_env_key("GEMINI_API_KEY"));
            assert!(McpClient::is_sensitive_env_key("CLOUDFLARE_API_TOKEN"));
            assert!(McpClient::is_sensitive_env_key("STRATA_API_KEY"));
            assert!(McpClient::is_sensitive_env_key("my_app_secret"));
            assert!(McpClient::is_sensitive_env_key("DB_PASSWORD"));
            assert!(!McpClient::is_sensitive_env_key("PATH"));
            assert!(!McpClient::is_sensitive_env_key("SYSTEMROOT"));
            assert!(!McpClient::is_sensitive_env_key("USERPROFILE"));
            assert!(!McpClient::is_sensitive_env_key("TEMP"));
        }

        #[test]
        fn pool_status_does_not_block_while_slot_is_locked() {
            let slot = slot_for("test_busy_nonblock").unwrap();
            let _guard = slot.lock().unwrap();
            let t0 = Instant::now();
            let st = pool_status();
            assert!(t0.elapsed() < Duration::from_secs(1), "pool_status bloklanmamalı");
            let busy_entry = st.iter().find(|x| x["name"] == json!("test_busy_nonblock")).unwrap();
            assert_eq!(busy_entry["busy"], json!(true));
            drop(_guard);
            let _ = pool_reset(Some("test_busy_nonblock"));
        }

        #[test]
        fn timed_out_pooled_tool_call_is_never_retried() {
            let counter_file = std::env::temp_dir().join(format!(
                "minus_mcp_timeout_cnt_{}.txt",
                std::process::id()
            ));
            let _ = std::fs::remove_file(&counter_file);
            let counter_str = counter_file.display().to_string().replace('\'', "''");
            // Initialize'a yanıt verip tools/call'da sayaç artırıp uyuyan sahte MCP sunucusu
            let script = format!(
                concat!(
                    "while ($null -ne ($line = [Console]::In.ReadLine())) {{ ",
                    "if ($line -match '\"method\":\"initialize\"') {{ ",
                    "if ($line -match '\"id\":(\\d+)') {{ $id = $Matches[1]; [Console]::Out.WriteLine('{{\"jsonrpc\":\"2.0\",\"id\":' + $id + ',\"result\":{{\"protocolVersion\":\"2024-11-05\"}}}}'); [Console]::Out.Flush() }} ",
                    "}} elseif ($line -match '\"method\":\"tools/call\"') {{ ",
                    "Add-Content -LiteralPath '{counter_str}' -Value '1'; ",
                    "Start-Sleep -Seconds 10 ",
                    "}} }}"
                ),
                counter_str = counter_str
            );
            let ns = "test_no_retry_on_timeout";
            let res = with_pooled_client(
                ns,
                "powershell.exe",
                &["-NoProfile", "-Command", &script],
                false,
                |c| {
                    c.send_request_with_timeout(
                        "tools/call",
                        json!({ "name": "side_effect", "arguments": {} }),
                        Duration::from_millis(450),
                    )
                },
            );
            let _ = pool_reset(Some(ns));
            let err = res.expect_err("Timeout hatası dönmeli");
            assert!(is_timeout_error_msg(&err), "Beklenen timeout mesajı: {err}");
            let count = std::fs::read_to_string(&counter_file)
                .unwrap_or_default()
                .lines()
                .count();
            let _ = std::fs::remove_file(&counter_file);
            assert_eq!(count, 1, "Timeout sonrası yan etkili araç 2. kez çalıştırılmamalı! Sayaç={count}");
        }

        #[test]
        fn mid_call_crash_tool_call_is_never_retried_and_next_call_recovers() {
            let counter_file = std::env::temp_dir().join(format!(
                "minus_mcp_crash_cnt_{}.txt",
                std::process::id()
            ));
            let _ = std::fs::remove_file(&counter_file);
            let counter_str = counter_file.display().to_string().replace('\'', "''");
            let script = format!(
                concat!(
                    "while ($null -ne ($line = [Console]::In.ReadLine())) {{ ",
                    "if ($line -match '\"method\":\"initialize\"') {{ ",
                    "if ($line -match '\"id\":(\\d+)') {{ $id = $Matches[1]; [Console]::Out.WriteLine('{{\"jsonrpc\":\"2.0\",\"id\":' + $id + ',\"result\":{{\"protocolVersion\":\"2024-11-05\"}}}}'); [Console]::Out.Flush() }} ",
                    "}} elseif ($line -match '\"name\":\"crash_once\"') {{ ",
                    "Add-Content -LiteralPath '{counter_str}' -Value '1'; ",
                    "exit 1 ",
                    "}} elseif ($line -match '\"name\":\"echo_pid\"') {{ ",
                    "if ($line -match '\"id\":(\\d+)') {{ $id = $Matches[1]; [Console]::Out.WriteLine('{{\"jsonrpc\":\"2.0\",\"id\":' + $id + ',\"result\":{{\"pid\":' + $PID + '}}}}'); [Console]::Out.Flush() }} ",
                    "}} }}"
                ),
                counter_str = counter_str
            );
            let ns = "test_no_retry_on_crash";
            let args = ["-NoProfile", "-Command", script.as_str()];
            let p1 = call_tool_pooled(ns, "powershell.exe", &args, "echo_pid", json!({}))
                .unwrap()["pid"]
                .as_u64()
                .unwrap();
            let err = call_tool_pooled(ns, "powershell.exe", &args, "crash_once", json!({}));
            assert!(err.is_err(), "Mid-call crash hata dönmeli");
            let count = std::fs::read_to_string(&counter_file)
                .unwrap_or_default()
                .lines()
                .count();
            assert_eq!(count, 1, "Mid-call crash sonrası yan etkili araç 2. kez çalıştırılmamalı! Sayaç={count}");
            let p2 = call_tool_pooled(ns, "powershell.exe", &args, "echo_pid", json!({}))
                .unwrap()["pid"]
                .as_u64()
                .unwrap();
            assert_ne!(p1, p2, "Sonraki çağrı yeni sıcak PID ile toparlanmalı");
            let _ = pool_reset(Some(ns));
            let _ = std::fs::remove_file(&counter_file);
        }

        #[test]
        fn env_allowlist_clears_secrets_and_preserves_runtime_and_explicit_vars() {
            assert_eq!(MCP_READER_CHANNEL_CAP, 32);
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
                    !McpClient::is_allowlisted_env_key(s),
                    "Secret key {s} must NOT be allowlisted"
                );
            }
            for allowed in MCP_ENV_ALLOWLIST {
                assert!(
                    McpClient::is_allowlisted_env_key(allowed),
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

            let cmd = McpClient::build_mcp_command(
                "powershell.exe",
                &["-NoProfile"],
                &[("MCP_EXPLICIT_VAR", "explicit_ok")],
            );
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

        #[test]
        fn stdin_write_timeout_kills_child_when_pipe_buffer_is_full() {
            // Child never reads stdin; 256 KB payload fills OS pipe buffer and would block writeln!/flush forever.
            let t0 = Instant::now();
            let big_payload = "A".repeat(256 * 1024);
            // First test spawn_with_timeout with a tiny init_timeout and huge clientInfo? No, spawn_with_timeout
            // sends small initialize. Instead construct a client via a mock init or test write_line_with_timeout directly.
            let script = concat!(
                "while ($null -ne ($line = [Console]::In.ReadLine())) { ",
                "if ($line -match '\"method\":\"initialize\"') { ",
                "if ($line -match '\"id\":(\\d+)') { $id = $Matches[1]; [Console]::Out.WriteLine('{\"jsonrpc\":\"2.0\",\"id\":' + $id + ',\"result\":{\"protocolVersion\":\"2024-11-05\"}}'); [Console]::Out.Flush() } ",
                "break } }; Start-Sleep -Seconds 30"
            );
            let mut client = McpClient::spawn_with_timeout(
                "test_stdin_pipe_full",
                "powershell.exe",
                &["-NoProfile", "-Command", script],
                Duration::from_secs(10),
            )
            .expect("Mock init should succeed");
            // Wait briefly so child exits ReadLine loop and sleeps without draining stdin
            std::thread::sleep(Duration::from_millis(150));
            let err = client
                .send_request_with_timeout(
                    "tools/call",
                    json!({ "blob": big_payload }),
                    Duration::from_millis(400),
                )
                .expect_err("Full pipe write must time out");
            let elapsed = t0.elapsed();
            assert!(
                is_timeout_error_msg(&err),
                "Expected timeout error on full stdin pipe, got: {err}"
            );
            assert!(
                elapsed < Duration::from_secs(8),
                "Write timeout took too long: {elapsed:?}"
            );
        }

        #[test]
        fn max_skipped_lines_kills_flooding_child_without_hang() {
            let t0 = Instant::now();
            let err = McpClient::spawn_with_timeout(
                "test_flood_skip",
                "powershell.exe",
                &[
                    "-NoProfile",
                    "-Command",
                    "1..4500 | ForEach-Object { [Console]::Out.WriteLine('not-json') }; [Console]::Out.Flush(); Start-Sleep -Seconds 30",
                ],
                Duration::from_secs(10),
            )
            .err()
            .expect("Flooding child must fail on MAX_SKIPPED_LINES");
            assert!(
                err.contains("aşırı geçersiz çıktı"),
                "Expected MAX_SKIPPED_LINES error, got: {err}"
            );
            assert!(
                t0.elapsed() < Duration::from_secs(8),
                "MAX_SKIPPED_LINES should terminate promptly"
            );
        }

        #[test]
        fn pool_slot_for_enforces_16_cap_and_drops_lock_before_eviction() {
            let test_pool: Mutex<HashMap<String, McpSlot>> = Mutex::new(HashMap::new());
            let slots: Vec<McpSlot> = (0..MAX_MCP_POOL_SLOTS)
                .map(|i| slot_for_in(&test_pool, &format!("srv_{i}")).unwrap())
                .collect();
            let mut guards: Vec<_> = slots.iter().map(|s| s.lock().unwrap()).collect();
            // All 16 slots are locked: 17th must return explicit pool-full error without growing map.
            let err = match slot_for_in(&test_pool, "srv_overflow") {
                Ok(_) => panic!("17th slot must fail when all 16 slots are locked"),
                Err(e) => e,
            };
            assert!(err.contains("havuzu dolu"), "Unexpected error: {err}");
            assert_eq!(test_pool.lock().unwrap().len(), MAX_MCP_POOL_SLOTS);

            // Unlock 1 slot: eviction must succeed and pool_map lock must NOT be held during eviction.
            guards.pop();
            let slot17 = slot_for_in(&test_pool, "srv_evict_ok").unwrap();
            assert_eq!(test_pool.lock().unwrap().len(), MAX_MCP_POOL_SLOTS);
            drop(slot17);
            drop(guards);
        }
    }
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

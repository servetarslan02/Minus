use crate::{AppState, StreamJob};
use axum::{
    body::Body,
    http::{header, StatusCode},
    response::{IntoResponse, Response},
};
use bytes::Bytes;
use minus_core::port_open;
use serde_json::{json, Value};
use std::{
    convert::Infallible,
    env, fs,
    path::Path,
    process::{Command, Stdio},
    sync::{Arc, Mutex, OnceLock},
    time::Duration,
};
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use tokio::sync::mpsc;

static LLAMA_LIFECYCLE_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
static AGENT_LIFECYCLE_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

fn rotate_and_create_log(path: &Path) -> std::io::Result<fs::File> {
    if let Ok(meta) = fs::metadata(path)
        && meta.len() > 0
    {
        let mut prev_os = path.as_os_str().to_os_string();
        prev_os.push(".prev");
        let prev = std::path::PathBuf::from(prev_os);
        let _ = fs::remove_file(&prev);
        let _ = fs::rename(path, &prev);
    }
    fs::File::create(path)
}

fn is_sse_stream_stopped_event(chunk: &[u8]) -> bool {
    let text = String::from_utf8_lossy(chunk);
    for line in text.lines() {
        let Some(data) = line.trim().strip_prefix("data:") else {
            continue;
        };
        let payload = data.trim();
        if payload.is_empty() || payload == "[DONE]" {
            continue;
        }
        if let Ok(val) = serde_json::from_str::<Value>(payload)
            && val.get("type").and_then(|v| v.as_str()) == Some("stream_stopped")
        {
            return true;
        }
    }
    false
}

pub fn start_llama_server(state: &AppState) -> Value {
    let _lifecycle_guard = LLAMA_LIFECYCLE_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if port_open(state.paths.llama_port) {
        return json!({ "ok": true, "already_running": true, "running": true });
    }
    if !state.paths.llama_server_exe.exists() {
        return json!({
            "ok": false,
            "running": false,
            "error": format!("llama-server.exe bulunamadı: {}", state.paths.llama_server_exe.display())
        });
    }
    let _ = fs::create_dir_all(&state.paths.slot_kv_dir);
    let _ = fs::create_dir_all(&state.paths.logs_dir);

    let out_log = rotate_and_create_log(&state.paths.logs_dir.join("llama-server.out.log"))
        .map(Stdio::from)
        .unwrap_or_else(|_| Stdio::null());
    let err_log = rotate_and_create_log(&state.paths.logs_dir.join("llama-server.log"))
        .map(Stdio::from)
        .unwrap_or_else(|_| Stdio::null());

    let mut cmd = Command::new(&state.paths.llama_server_exe);
    cmd.args([
        "--models-preset",
        &state.paths.modeller_ini.to_string_lossy(),
        "--models-max",
        "1",
        "--host",
        "127.0.0.1",
        "--port",
        &state.paths.llama_port.to_string(),
        "--metrics",
        "--no-webui",
        "--slot-save-path",
        &state.paths.slot_kv_dir.to_string_lossy(),
    ])
    .current_dir(&state.paths.root)
    .stdout(out_log)
    .stderr(err_log);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);

    let mut path_parts: Vec<String> = Vec::new();
    if let Some(llama_dir) = state.paths.llama_server_exe.parent()
        && llama_dir.is_dir() {
            path_parts.push(llama_dir.to_string_lossy().to_string());
        }
    if state.paths.cuda_lib_dir.is_dir() {
        path_parts.push(state.paths.cuda_lib_dir.to_string_lossy().to_string());
    }
    if !path_parts.is_empty() {
        let cur_path = env::var("PATH").unwrap_or_default();
        path_parts.push(cur_path);
        #[cfg(windows)]
        let sep = ";";
        #[cfg(not(windows))]
        let sep = ":";
        cmd.env("PATH", path_parts.join(sep));
    }

    match cmd.spawn() {
        Ok(child) => {
            let keep_warm = env::var("JARVIS_KEEP_LLAMA_WARM").unwrap_or_default() == "1";
            state
                .supervisor
                .register_child("llama-server", child, !keep_warm);
            crate::io_guard::ensure_io_guard_for_state(state);
            for _ in 0..30 {
                if port_open(state.paths.llama_port) {
                    return json!({ "ok": true, "started": true, "running": true });
                }
                std::thread::sleep(Duration::from_millis(500));
            }
            let running = port_open(state.paths.llama_port);
            if !running {
                let _ = state.supervisor.stop_child("llama-server");
            }
            json!({
                "ok": running,
                "started": running,
                "running": running,
                "error": if running { Value::Null } else { json!("llama-server portu zaman aşımına uğradı; logs\\llama-server.log dosyasını kontrol et.") },
                "output": if running { "llama-server başlatıldı (model yüklenmesi sürüyor olabilir)." } else { "llama-server portu açılmadı." }
            })
        }
        Err(e) => json!({ "ok": false, "running": false, "error": e.to_string() }),
    }
}

/// `llama-server.exe` sürecini doğrudan durdurur — PowerShell gerektirmez (Aşama 3.3).
pub fn stop_llama_server(state: &AppState) -> Value {
    let _lifecycle_guard = LLAMA_LIFECYCLE_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let _ = state.supervisor.stop_child("llama-server");
    if let Some(mut c) = state.llama_proc.lock().unwrap_or_else(|e| e.into_inner()).take() {
        let _ = c.kill();
        let _ = c.wait();
    }
    let running = port_open(state.paths.llama_port);
    json!({ "ok": !running, "running": running })
}

pub fn start_agent_api(state: &AppState) -> Value {
    let _lifecycle_guard = AGENT_LIFECYCLE_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if port_open(state.paths.agent_api_port) {
        return json!({ "ok": true, "already_running": true });
    }
    if !state.paths.docker_agent_exe.exists() {
        return json!({ "ok": false, "error": format!("Bulunamadı: {}", state.paths.docker_agent_exe.display()) });
    }
    let _ = fs::create_dir_all(&state.paths.logs_dir);
    let (agent_out, agent_err) = match rotate_and_create_log(&state.paths.logs_dir.join("agent-api-web.log")) {
        Ok(f) => {
            let err = f.try_clone().map(Stdio::from).unwrap_or_else(|_| Stdio::null());
            (Stdio::from(f), err)
        }
        Err(_) => (Stdio::null(), Stdio::null()),
    };
    let agent_cwd = state.paths.qwen_yaml.parent().unwrap_or(&state.paths.root);

    let mut cmd = Command::new(&state.paths.docker_agent_exe);
    cmd.args([
        "serve",
        "api",
        &state.paths.qwen_yaml.to_string_lossy(),
        "--listen",
        &format!("127.0.0.1:{}", state.paths.agent_api_port),
        "--session-db",
        &state.paths.session_db.to_string_lossy(),
    ])
    .current_dir(agent_cwd)
    .env("DOCKER_AGENT_CONFIG_DIR", state.paths.root.join("ajan-ayar"))
    .env(
        "DOCKER_AGENT_DATA_DIR",
        state
            .paths
            .session_db
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| state.paths.root.join("data").join("sohbet")),
    )
    .env("DOCKER_AGENT_SKILLS_DIR", &state.paths.skills_dir)
    .env("TELEMETRY_ENABLED", "false")
    .env("ANONYMIZED_TELEMETRY", "false")
    .env("DOCKER_AGENT_STREAM_IDLE_TIMEOUT", "30m")
    .env("DOCKER_AGENT_TOOL_LIST_TIMEOUT", "60s")
    .env("DOCKER_AGENT_TOOL_START_TIMEOUT", "120s")
    .stdout(agent_out)
    .stderr(agent_err);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);

    match cmd.spawn() {
        Ok(child) => {
            state.supervisor.register_child("docker-agent", child, true);
            for _ in 0..40 {
                if port_open(state.paths.agent_api_port) {
                    return json!({ "ok": true, "started": true });
                }
                std::thread::sleep(Duration::from_millis(200));
            }
            let _ = state.supervisor.stop_child("docker-agent");
            json!({ "ok": false, "error": "docker-agent portu zaman aşımına uğradı" })
        }
        Err(e) => json!({ "ok": false, "error": e.to_string() }),
    }
}

pub fn stop_agent_api(state: &AppState) -> Value {
    let _lifecycle_guard = AGENT_LIFECYCLE_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let _ = state.supervisor.stop_child("docker-agent");
    if let Some(mut c) = state.agent_proc.lock().unwrap_or_else(|e| e.into_inner()).take() {
        let _ = c.kill();
        let _ = c.wait();
    }
    let running = port_open(state.paths.agent_api_port);
    json!({ "ok": !running, "running": running })
}

pub fn pipe_job_response(job: Arc<StreamJob>) -> Response {
    let (tx, rx) = mpsc::channel::<Result<Bytes, Infallible>>(128);
    tokio::spawn(async move {
        let mut idx = 0usize;
        let mut stopped_emitted = false;
        let mut last_emit = std::time::Instant::now();
        loop {
            // Kilitten önce Notify kaydını etkinleştir: notify_waiters() çağrısı
            // kilit bırakma ile await arasında asla kaybolmaz (1 sn takılmayı önler).
            let notified = job.notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            let (chunk, is_done, is_cancelled) = {
                let g = job.inner.lock().unwrap_or_else(|e| e.into_inner());
                let c = if idx < g.events.len() {
                    g.events[idx..].to_vec()
                } else {
                    Vec::new()
                };
                idx += c.len();
                (c, (g.done || g.cancelled) && idx >= g.events.len(), g.cancelled)
            };
            let had_chunk = !chunk.is_empty();
            for bytes in chunk {
                if is_sse_stream_stopped_event(&bytes) {
                    stopped_emitted = true;
                }
                if tx.send(Ok(bytes)).await.is_err() {
                    return;
                }
                last_emit = std::time::Instant::now();
            }
            if is_done {
                // İptal yarışı koruması: arka plan görevi henüz stream_stopped yazmadan
                // cancelled=true ile kapanıyorsak istemciye kesin user_cancelled + [DONE] ilet.
                if is_cancelled && !stopped_emitted {
                    stopped_emitted = true;
                    let _ = tx
                        .send(Ok(Bytes::from_static(
                            b"data: {\"type\":\"stream_stopped\",\"reason\":\"user_cancelled\"}\n\n",
                        )))
                        .await;
                    let _ = tx.send(Ok(Bytes::from_static(b"data: [DONE]\n\n"))).await;
                }
                let _ = stopped_emitted;
                break;
            }
            if !had_chunk {
                let _ = tokio::time::timeout(Duration::from_millis(500), notified).await;
                if last_emit.elapsed() >= Duration::from_secs(15) {
                    if tx.send(Ok(Bytes::from_static(b": keep-alive\n\n"))).await.is_err() {
                        return;
                    }
                    last_emit = std::time::Instant::now();
                }
            }
        }
    });

    let stream = futures_util::stream::unfold(rx, |mut rx| async {
        rx.recv().await.map(|item| (item, rx))
    });
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "text/event-stream; charset=utf-8")
        .header(header::CACHE_CONTROL, "no-cache")
        .header(header::CONNECTION, "close")
        .header("X-Accel-Buffering", "no")
        .body(Body::from_stream(stream))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::*;
    use std::sync::Mutex;

    #[test]
    fn estimate_tokens_and_compaction_threshold() {
        assert_eq!(estimate_tokens(""), 0);
        assert_eq!(estimate_tokens("abcd"), 1);
        assert_eq!(estimate_tokens("abcde"), 2);
        assert!(!needs_compaction(94, 100));
        assert!(needs_compaction(95, 100));
        assert!(!needs_compaction(10, 0));
    }

    #[test]
    fn split_thinking_extracts_block() {
        let (th, ans) = split_thinking("<think>step 1</think>Final answer");
        assert_eq!(th, "step 1");
        assert_eq!(ans, "Final answer");
        let (th2, ans2) = split_thinking("Plain reply");
        assert!(th2.is_empty());
        assert_eq!(ans2, "Plain reply");
        // Boş <think></think> bloğu yanıtta ham etiket olarak kalmamalı
        let (th3, ans3) = split_thinking("<think>   </think>Temiz yanıt");
        assert!(th3.is_empty());
        assert_eq!(ans3, "Temiz yanıt");
        // Prompt prefill sonrası açılışsız </think> bloğu doğru ayrılmalı
        let (th4, ans4) = split_thinking("ön düşünce</think>Nihai cevap");
        assert_eq!(th4, "ön düşünce");
        assert_eq!(ans4, "Nihai cevap");
    }

    #[test]
    fn repair_and_parse_tool_calls() {
        let raw = "```json\n{\"name\": \"note_read\", \"arguments\": {\"ad\": \"plan.md\" , }, \"note\": \"a,}\"}\n```";
        let repaired = repair_relaxed_json(raw).expect("should repair json");
        assert_eq!(repaired["name"], json!("note_read"));
        assert_eq!(repaired["note"], json!("a,}"));

        let text = "Kontrol ediyorum <tool_call>{\"name\":\"find_tool\",\"arguments\":{\"query\":\"ekran\"}}</tool_call> tamam.";
        let calls = extract_healed_tool_calls(text);
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].name, "find_tool");
    }

    #[test]
    fn compaction_summary_respects_budget() {
        let msgs = vec![
            json!({ "role": "user", "content": "Merhaba, Rust gecisini kontrol et." }),
            json!({ "role": "assistant", "content": "Tamam, tum crate'ler 0 hata ile derlendi." }),
        ];
        let s = build_compaction_summary(&msgs, 120);
        assert!(s.contains("[OTOMATIK OZET]"));
        assert!(s.chars().count() <= 125);
    }

    #[test]
    fn trim_head_tail_preserves_edges() {
        let s = format!("BAS_{}_SON", "x".repeat(100));
        let t = trim_head_tail(&s, 30);
        assert!(t.starts_with("BAS_"));
        assert!(t.ends_with("_SON"));
        assert!(t.contains("[kırpıldı]"));
    }

    #[tokio::test]
    async fn stream_notify_latency_benchmark() {
        use std::time::Instant;

        async fn run_case(use_enable_before_lock: bool, count: usize) -> (f64, f64, f64, usize) {
            let job = Arc::new(StreamJob {
                inner: Mutex::new(StreamJobInner {
                    events: Vec::new(),
                    done: false,
                    cancelled: false,
                    start_ts: 0,
                    user_text: String::new(),
                }),
                notify: tokio::sync::Notify::new(),
            });

            let job_prod = job.clone();
            let sent_times = Arc::new(Mutex::new(Vec::<Instant>::with_capacity(count)));
            let sent_prod = sent_times.clone();

            let prod = tokio::spawn(async move {
                for i in 0..count {
                    tokio::time::sleep(Duration::from_millis(2)).await;
                    let ts = Instant::now();
                    sent_prod.lock().unwrap().push(ts);
                    {
                        let mut g = job_prod.inner.lock().unwrap();
                        g.events.push(Bytes::from(format!("{i}")));
                    }
                    job_prod.notify.notify_waiters();
                }
                {
                    let mut g = job_prod.inner.lock().unwrap();
                    g.done = true;
                }
                job_prod.notify.notify_waiters();
            });

            let mut idx = 0usize;
            let mut latencies_ms = Vec::<f64>::with_capacity(count);
            loop {
                if use_enable_before_lock {
                    let notified = job.notify.notified();
                    tokio::pin!(notified);
                    notified.as_mut().enable();
                    let (chunk, is_done) = {
                        let g = job.inner.lock().unwrap_or_else(|e| e.into_inner());
                        let c = if idx < g.events.len() {
                            g.events[idx..].to_vec()
                        } else {
                            Vec::new()
                        };
                        idx += c.len();
                        (c, g.done && idx >= g.events.len())
                    };
                    let now = Instant::now();
                    let had_chunk = !chunk.is_empty();
                    if had_chunk {
                        let st = sent_times.lock().unwrap();
                        for b in &chunk {
                            let i: usize = std::str::from_utf8(b).unwrap().parse().unwrap();
                            latencies_ms.push(now.duration_since(st[i]).as_secs_f64() * 1000.0);
                        }
                    }
                    if is_done {
                        break;
                    }
                    if !had_chunk {
                        let _ = tokio::time::timeout(Duration::from_millis(500), notified).await;
                    }
                } else {
                    let (chunk, is_done) = {
                        let g = job.inner.lock().unwrap_or_else(|e| e.into_inner());
                        let c = if idx < g.events.len() {
                            g.events[idx..].to_vec()
                        } else {
                            Vec::new()
                        };
                        idx += c.len();
                        (c, g.done && idx >= g.events.len())
                    };
                    let now = Instant::now();
                    if !chunk.is_empty() {
                        let st = sent_times.lock().unwrap();
                        for b in &chunk {
                            let i: usize = std::str::from_utf8(b).unwrap().parse().unwrap();
                            latencies_ms.push(now.duration_since(st[i]).as_secs_f64() * 1000.0);
                        }
                    }
                    if is_done {
                        break;
                    }
                    let _ = tokio::time::timeout(Duration::from_secs(1), job.notify.notified()).await;
                }
            }
            prod.await.unwrap();
            latencies_ms.sort_by(|a, b| a.partial_cmp(b).unwrap());
            let avg = latencies_ms.iter().sum::<f64>() / latencies_ms.len() as f64;
            let p95 = latencies_ms[(latencies_ms.len() as f64 * 0.95) as usize];
            let max = *latencies_ms.last().unwrap();
            let stalls = latencies_ms.iter().filter(|&&v| v > 50.0).count();
            (avg, p95, max, stalls)
        }

        let (old_avg, old_p95, old_max, old_stalls) = run_case(false, 120).await;
        let (new_avg, new_p95, new_max, new_stalls) = run_case(true, 120).await;
        println!(
            "OLD (post-lock notified): avg={old_avg:.2}ms p95={old_p95:.2}ms max={old_max:.2}ms >50ms={old_stalls}"
        );
        println!(
            "NEW (enable before lock): avg={new_avg:.2}ms p95={new_p95:.2}ms max={new_max:.2}ms >50ms={new_stalls}"
        );
        assert!(new_max < 250.0, "new max latency too high: {new_max:.2}ms");
    }

    #[tokio::test]
    async fn pipe_job_response_streams_events_in_order_and_closes_on_done() {
        let job = Arc::new(StreamJob {
            inner: Mutex::new(StreamJobInner {
                events: vec![Bytes::from("data: first\n\n")],
                done: false,
                cancelled: false,
                start_ts: 0,
                user_text: "test".into(),
            }),
            notify: tokio::sync::Notify::new(),
        });

        let resp = pipe_job_response(job.clone());
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(
            resp.headers()
                .get(header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok()),
            Some("text/event-stream; charset=utf-8")
        );

        let prod_job = job.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(15)).await;
            {
                let mut g = prod_job.inner.lock().unwrap();
                g.events.push(Bytes::from("data: second\n\n"));
                g.done = true;
            }
            prod_job.notify.notify_waiters();
        });

        let body = axum::body::to_bytes(resp.into_body(), 1024 * 64)
            .await
            .expect("SSE body okunmalı");
        assert_eq!(
            std::str::from_utf8(&body).unwrap(),
            "data: first\n\ndata: second\n\n"
        );
    }

    #[tokio::test]
    async fn generate_summary_via_llm_uses_http_and_falls_back_on_http_500() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        let server = tokio::spawn(async move {
            for req_idx in 0..2 {
                let (mut sock, _) = listener.accept().await.unwrap();
                let mut buf = vec![0u8; 4096];
                let _ = sock.read(&mut buf).await;
                let resp = if req_idx == 0 {
                    let body = r#"{"choices":[{"message":{"content":"LLM özeti başarılı."}}]}"#;
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    )
                } else {
                    let body = r#"{"error":"boom"}"#;
                    format!(
                        "HTTP/1.1 500 Internal Server Error\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    )
                };
                let _ = sock.write_all(resp.as_bytes()).await;
            }
        });

        let http = reqwest::Client::new();
        let msgs = vec![json!({"role": "user", "content": "Rust agent test mesajı."})];
        // Sonda `/` ile bile çift slash olmadan çalışmalı
        let base = format!("http://{addr}/");

        let (summary_ok, src_ok) =
            generate_summary_via_llm(&http, &base, Some("qwen4"), &msgs, 200).await;
        assert_eq!(src_ok, "llm");
        assert_eq!(summary_ok, "LLM özeti başarılı.");

        let (summary_fb, src_fb) =
            generate_summary_via_llm(&http, &base, None, &msgs, 200).await;
        assert_eq!(src_fb, "local_fallback");
        assert!(summary_fb.contains("[OTOMATIK OZET]"));

        server.await.unwrap();
    }

    #[test]
    fn rotate_and_create_log_preserves_previous_log() {
        let dir = std::env::temp_dir().join(format!("minus_rot_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let log_path = dir.join("llama-server.log");
        fs::write(&log_path, "first run\n").unwrap();
        {
            use std::io::Write;
            let mut f = rotate_and_create_log(&log_path).unwrap();
            writeln!(f, "second run").unwrap();
        }
        let prev = dir.join("llama-server.log.prev");
        assert_eq!(fs::read_to_string(&prev).unwrap(), "first run\n");
        assert!(fs::read_to_string(&log_path).unwrap().contains("second run"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn pipe_job_response_does_not_skip_cancel_when_content_mentions_stream_stopped() {
        use axum::body::to_bytes;
        let job = Arc::new(StreamJob {
            inner: Mutex::new(StreamJobInner {
                events: vec![Bytes::from_static(
                    b"data: {\"choices\":[{\"delta\":{\"content\":\"stream_stopped\"}}]}\n\n",
                )],
                done: false,
                cancelled: true,
                start_ts: 0,
                user_text: "test".into(),
            }),
            notify: tokio::sync::Notify::new(),
        });
        let resp = pipe_job_response(job);
        let body = to_bytes(resp.into_body(), 1024 * 1024).await.unwrap();
        let text = String::from_utf8_lossy(&body);
        assert!(text.contains("\"type\":\"stream_stopped\""));
        assert!(text.contains("data: [DONE]"));
    }
}

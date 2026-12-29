use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) async fn run_round_tools(
    state_bg: &Arc<AppState>,
    job_bg: &Arc<StreamJob>,
    session_id: &str,
    backend_base: &str,
    request_model: &str,
    use_strata: bool,
    cloud_provider: Option<&minus_agent::cloud::CloudProviderConfig>,
    ctx_usage_pct: u64,
    calls_to_run: Vec<(String, String, Value, Option<String>)>,
    round_text: &str,
    messages: &mut Vec<Value>,
    db_tool_history: &mut Vec<Value>,
) {
    let push = |b: Bytes| push_sse_event(job_bg, b);
    let is_cancelled = || job_bg.inner.lock().unwrap_or_else(|e| e.into_inner()).cancelled;
    if is_cancelled() {
        return;
    }
                let mut assistant_tcs: Vec<Value> = Vec::new();
                let mut tool_msgs: Vec<Value> = Vec::new();
                // Aynı turda birden fazla salt-okunur araç varsa `JoinSet` ile paralel ön-çalıştır.
                let mut parallel_results: HashMap<usize, ToolExecResult> = HashMap::new();
                if calls_to_run.len() > 1
                    && calls_to_run.iter().all(|(_, nm, _, err)| {
                        let c = minus_tools::canonical_tool_name(nm);
                        err.is_none()
                            && is_read_only_tool(c)
                            && !matches!(c, "unity_tools" | "list_mcp" | "web_fetch_content")
                    })
                {
                    let mut js = tokio::task::JoinSet::new();
                    for (idx, (_, nm, parsed_args, _)) in calls_to_run.iter().enumerate() {
                        let st_p = state_bg.clone();
                        let sid_p = session_id.to_string();
                        let nm_p = nm.clone();
                        let args_p = parsed_args.clone();
                        js.spawn(async move {
                            let t0 = std::time::Instant::now();
                            let cache_spec = agent_tool_cache_spec(&st_p, &nm_p, &args_p);
                            let cache_db = tool_cache_db_path(&st_p);
                            if let Some((_, ref c_key, ttl_secs, ref sem_q)) = cache_spec {
                                let hit = tool_cache::get_cached(&cache_db, c_key, &nm_p, ttl_secs)
                                    .or_else(|| {
                                        sem_q.as_deref().and_then(|q| {
                                            tool_cache::get_semantic_cached(&cache_db, &nm_p, q, ttl_secs)
                                        })
                                    });
                                if let Some(cached_txt) = hit {
                                    return (idx, ToolExecResult::from_cached_text(cached_txt, t0.elapsed().as_millis() as u64));
                                }
                            }
                            let res = if nm_p == "rag_search" {
                                let q = args_p.get("query").and_then(|v| v.as_str()).unwrap_or("");
                                let lim = args_p.get("limit").and_then(|v| v.as_u64()).unwrap_or(5) as usize;
                                let (mut q_vecs, _mode) = if !q.trim().is_empty() {
                                    fetch_embeddings_smart(&st_p.http, &st_p.paths.data_dir, &[q.to_string()]).await
                                } else {
                                    (None, "fts5_hash")
                                };
                                let q_emb = q_vecs.as_mut().and_then(|v| v.pop());
                                let rag = RagStore::new(&st_p.paths.data_dir);
                                let hits = rag.search_hybrid(q, q_emb.as_deref(), lim);
                                let out = truncate_utf8_chars(&serde_json::to_string_pretty(&hits).unwrap_or_default(), 10000);
                                ToolExecResult::from_text(out, t0.elapsed().as_millis() as u64)
                            } else {
                                let st_exec = st_p.clone();
                                let sid_exec = sid_p.clone();
                                let nm_exec = nm_p.clone();
                                let args_exec = args_p.clone();
                                tokio::task::spawn_blocking(move || {
                                    execute_agent_tool_with_ctx(&st_exec, Some(&sid_exec), &nm_exec, &args_exec)
                                })
                                    .await
                                    .unwrap_or_else(|e| ToolExecResult::error_only(format!("Paralel araç hatası: {e}"), 0))
                            };
                            if !res.is_error && !res.cached {
                                if let Some((ref c_ns, ref c_key, _, ref sem_q)) = cache_spec {
                                    let _ = tool_cache::put_cached(
                                        &cache_db,
                                        c_key,
                                        &nm_p,
                                        c_ns,
                                        sem_q.as_deref().unwrap_or(""),
                                        &res.combined,
                                    );
                                }
                            }
                            (idx, res)
                        });
                    }
                    loop {
                        if is_cancelled() {
                            js.abort_all();
                            return;
                        }
                        let next_join = tokio::select! {
                            biased;
                            _ = async {
                                loop {
                                    if is_cancelled() {
                                        break;
                                    }
                                    job_bg.notify.notified().await;
                                }
                            } => {
                                js.abort_all();
                                return;
                            }
                            res = js.join_next() => res,
                        };
                        match next_join {
                            Some(Ok((idx, res))) => {
                                parallel_results.insert(idx, res);
                            }
                            Some(Err(_)) => {}
                            None => break,
                        }
                    }
                }
                let mut turn_dedup: HashMap<String, ToolExecResult> = HashMap::new();
                for (call_idx, (call_id, nm, parsed_args, parse_err)) in calls_to_run.into_iter().enumerate() {
                    if is_cancelled() {
                        break;
                    }
                    let arg_json_str = serde_json::to_string(&parsed_args).unwrap_or_else(|_| "{}".to_string());
                    let ev_call = json!({
                        "type": "tool_call",
                        "tool_call": {
                            "id": call_id,
                            "type": "function",
                            "function": {
                                "name": nm,
                                "arguments": parsed_args
                            }
                        }
                    });
                    push(Bytes::from(format!("data: {ev_call}\n\n")));
                    assistant_tcs.push(json!({
                        "id": call_id,
                        "type": "function",
                        "function": {
                            "name": nm,
                            "arguments": arg_json_str
                        }
                    }));

                    let tool_start = std::time::Instant::now();
                    crate::v4::system::global_tool_tasks().start_task(&call_id, &nm);
                    let dedup_key = if parse_err.is_none() && is_read_only_tool(&nm) {
                        Some(format!("{nm}::{arg_json_str}"))
                    } else {
                        None
                    };
                    let pre_res = parallel_results.remove(&call_idx);
                    let dedup_hit = dedup_key.as_ref().and_then(|k| turn_dedup.get(k).cloned());
                    let cache_spec = if pre_res.is_none() && dedup_hit.is_none() && parse_err.is_none() {
                        agent_tool_cache_spec(&state_bg, &nm, &parsed_args)
                    } else {
                        None
                    };
                    let cache_db = tool_cache_db_path(&state_bg);
                    let cached_hit = if let Some((_, ref c_key, ttl_secs, ref sem_q)) = cache_spec {
                        tool_cache::get_cached(&cache_db, c_key, &nm, ttl_secs).or_else(|| {
                            sem_q.as_deref().and_then(|q| {
                                tool_cache::get_semantic_cached(&cache_db, &nm, q, ttl_secs)
                            })
                        })
                    } else {
                        None
                    };
                    let exec_res = if let Some(pre) = pre_res {
                        pre
                    } else if let Some(prev) = dedup_hit {
                        ToolExecResult::from_cached_text(prev.combined, tool_start.elapsed().as_millis() as u64)
                    } else if let Some(err_msg) = parse_err {
                        ToolExecResult::error_only(err_msg, tool_start.elapsed().as_millis() as u64)
                    } else if let Some(hit_txt) = cached_hit {
                        ToolExecResult::from_cached_text(hit_txt, tool_start.elapsed().as_millis() as u64)
                    } else {
                        let raw_res = match nm.as_str() {
                        "rag_search" => {
                            let q = parsed_args.get("query").and_then(|v| v.as_str()).unwrap_or("");
                            let lim = parsed_args.get("limit").and_then(|v| v.as_u64()).unwrap_or(5) as usize;
                            let (mut q_vecs, _mode) = if !q.trim().is_empty() {
                                fetch_embeddings_smart(&state_bg.http, &state_bg.paths.data_dir, &[q.to_string()]).await
                            } else {
                                (None, "fts5_hash")
                            };
                            let q_emb = q_vecs.as_mut().and_then(|v| v.pop());
                            let rag = RagStore::new(&state_bg.paths.data_dir);
                            let hits = rag.search_hybrid(q, q_emb.as_deref(), lim);
                            let out = truncate_utf8_chars(&serde_json::to_string_pretty(&hits).unwrap_or_default(), 10000);
                            ToolExecResult::from_text(out, tool_start.elapsed().as_millis() as u64)
                        }
                        "rag_ingest" => {
                            let path = parsed_args.get("path").and_then(|v| v.as_str()).unwrap_or("note.md");
                            let text = parsed_args.get("text").and_then(|v| v.as_str()).unwrap_or("");
                            let chunks = chunk_text_smart(text, 900, 120);
                            let (vecs, _mode) = fetch_embeddings_smart(&state_bg.http, &state_bg.paths.data_dir, &chunks).await;
                            let rag = RagStore::new(&state_bg.paths.data_dir);
                            let out = match rag.ingest_text(path, "agent", text, now_ms(), vecs.as_deref()) {
                                Ok(n) => format!("RAG'a eklendi: {path} ({n} parça)"),
                                Err(e) => format!("RAG hatası: {e}"),
                            };
                            ToolExecResult::from_text(out, tool_start.elapsed().as_millis() as u64)
                        }
                        "spawn_subagent" => {
                            let task = parsed_args.get("task").and_then(|v| v.as_str()).unwrap_or("");
                            let sub_payload = json!({
                                "model": request_model,
                                "stream": false,
                                "temperature": 0.3,
                                "messages": [
                                    { "role": "system", "content": "Sen izole bir Minus alt-ajanısın. Yalnızca istenen analizi kısa, net ve yapılandırılmış olarak döndür." },
                                    { "role": "user", "content": task }
                                ]
                            });
                            let out = if let Some(cfg) = cloud_provider {
                                match minus_agent::cloud::send_cloud_chat_once(&state_bg.http, cfg, &sub_payload).await {
                                    Ok(v) => v
                                        .pointer("/choices/0/message/content")
                                        .and_then(|c| c.as_str())
                                        .map(String::from)
                                        .unwrap_or_else(|| "Alt-ajan boş yanıt döndü.".into()),
                                    Err(e) => format!("Alt-ajan hatası: {e}"),
                                }
                            } else {
                                let mut sub_req = state_bg
                                    .http
                                    .post(format!("{}/v1/chat/completions", backend_base.trim_end_matches('/')))
                                    .json(&sub_payload)
                                    .timeout(Duration::from_secs(600));
                                if use_strata {
                                    if let Some(k) = minus_agent::get_strata_api_key() {
                                        sub_req = sub_req.bearer_auth(k);
                                    }
                                }
                                match sub_req.send().await {
                                    Ok(r) if r.status().is_success() => r
                                        .json::<Value>()
                                        .await
                                        .ok()
                                        .and_then(|v| v.pointer("/choices/0/message/content").and_then(|c| c.as_str()).map(String::from))
                                        .unwrap_or_else(|| "Alt-ajan boş yanıt döndü.".into()),
                                    Ok(r) => format!("Alt-ajan HTTP {}", r.status()),
                                    Err(e) => format!("Alt-ajan hatası: {e}"),
                                }
                            };
                            ToolExecResult::from_text(out, tool_start.elapsed().as_millis() as u64)
                        }
                        "unity_tools" | "unity_araclar" => {
                            let tools = unity_bridge::list_unity_tools_live_or_cached(
                                &state_bg.http,
                                &state_bg.paths.root,
                                &state_bg.paths.data_dir,
                            )
                            .await;
                            let out = truncate_utf8_chars(&serde_json::to_string_pretty(&tools).unwrap_or_default(), 10000);
                            ToolExecResult::from_text(out, tool_start.elapsed().as_millis() as u64)
                        }
                        "call_unity" | "unity_cagir" => {
                            let tool_name = parsed_args
                                .get("tool")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .trim();
                            let out = if tool_name.is_empty() {
                                "Hata: tool gerekli".to_string()
                            } else {
                                let t_args = parsed_args.get("args").cloned().unwrap_or_else(|| json!({}));
                                match unity_bridge::call_unity_mcp(&state_bg.http, tool_name, &t_args).await {
                                    Ok(v) => truncate_utf8_chars(&serde_json::to_string_pretty(&v).unwrap_or_default(), 10000),
                                    Err(e) => format!("Unity MCP hatası: {e}"),
                                }
                            };
                            ToolExecResult::from_text(out, tool_start.elapsed().as_millis() as u64)
                        }
                        "list_mcp" | "mcp_listele" => {
                            let server = parsed_args
                                .get("server")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .trim()
                                .to_string();
                            let out = list_mcp_server_tools(&state_bg, &server).await;
                            ToolExecResult::from_text(out, tool_start.elapsed().as_millis() as u64)
                        }
                        "call_tool" | "arac_cagri" => {
                            let full_name = parsed_args
                                .get("tool")
                                .or_else(|| parsed_args.get("arac"))
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .trim();
                            let t_args = parsed_args
                                .get("args")
                                .or_else(|| parsed_args.get("argumanlar"))
                                .cloned()
                                .unwrap_or_else(|| json!({}));
                            let out = if full_name.is_empty() {
                                "Error: tool name is required (e.g. 'shadcn.search_items_in_registries').".to_string()
                            } else {
                                let (ns, tool_name) = if let Some((a, b)) = full_name.split_once('.') {
                                    (a.trim().to_string(), b.trim().to_string())
                                } else {
                                    let resolved_ns = lookup_tool_ns(&state_bg.paths.arac_index_db, full_name)
                                        .unwrap_or_else(|| "core".to_string());
                                    (resolved_ns, full_name.to_string())
                                };
                                match dispatch_universal_tool(&state_bg, &ns, &tool_name, &t_args).await {
                                    Ok(v) => truncate_utf8_chars(&serde_json::to_string_pretty(&v).unwrap_or_default(), 12000),
                                    Err(e) => format!("Tool call error ({ns}.{tool_name}): {e}"),
                                }
                            };
                            ToolExecResult::from_text(out, tool_start.elapsed().as_millis() as u64)
                        }
                        "call_mcp" | "mcp_cagir" => {
                            let server = parsed_args
                                .get("server")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .trim();
                            let tool_name = parsed_args
                                .get("tool")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .trim();
                            let out = if server.is_empty() || tool_name.is_empty() {
                                "Hata: server ve tool gerekli".to_string()
                            } else {
                                let t_args = parsed_args.get("args").cloned().unwrap_or_else(|| json!({}));
                                match dispatch_universal_tool(&state_bg, server, tool_name, &t_args).await {
                                    Ok(v) => truncate_utf8_chars(&serde_json::to_string_pretty(&v).unwrap_or_default(), 12000),
                                    Err(e) => format!("MCP hatası ({server}.{tool_name}): {e}"),
                                }
                            };
                            ToolExecResult::from_text(out, tool_start.elapsed().as_millis() as u64)
                        }
                        "tarayici_kontrol" => {
                            let tool_name = parsed_args
                                .get("tool")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .trim()
                                .to_string();
                            let t_args = parsed_args.get("args").cloned().unwrap_or_else(|| json!({}));
                            let out = if tool_name.is_empty() {
                                "Hata: tool adı gerekli (browser_navigate, browser_snapshot, browser_click, browser_type, browser_scroll, browser_eval, browser_new_tab, browser_tabs, browser_home).".to_string()
                            } else if tool_name == "parallel_fetch" {
                                let urls: Vec<String> = t_args
                                    .get("urls")
                                    .and_then(|v| v.as_array())
                                    .map(|arr| arr.iter().filter_map(|x| x.as_str().map(String::from)).collect())
                                    .unwrap_or_default();
                                if urls.is_empty() {
                                    "Hata: parallel_fetch için 'urls' dizisi gerekli.".to_string()
                                } else {
                                    let pages = crate::v4::extras::parallel_fetch_pages(&state_bg.http, &urls).await;
                                    truncate_utf8_chars(
                                        &serde_json::to_string_pretty(&json!({ "ok": true, "pages": pages })).unwrap_or_default(),
                                        12000,
                                    )
                                }
                            } else {
                                // Sağdaki 60 FPS yerel WebView2 panelini canlı izleme için aç (idempotent)
                                let ev_open = json!({
                                    "type": "browser_event",
                                    "tool": "tarayici_kontrol",
                                    "args": t_args,
                                    "summary": format!("Canlı tarayıcı: {tool_name}")
                                });
                                push(Bytes::from(format!("data: {ev_open}\n\n")));
                                let (_, tabs_now) = crate::window::native_browser_tabs_json();
                                if tabs_now.is_empty() {
                                    for _ in 0..20 {
                                        if minus_browser::cdp_ensure_page_target(&state_bg.http, 9222).await.is_ok() {
                                            break;
                                        }
                                        tokio::time::sleep(Duration::from_millis(150)).await;
                                    }
                                }
                                crate::v4::extras::record_live_browser_action(&tool_name, &t_args);
                                match tool_name.as_str() {
                                    "browser_tabs" | "tabs" => {
                                        let (active_id, tabs) = crate::window::native_browser_tabs_json();
                                        serde_json::to_string_pretty(&json!({ "active_id": active_id, "tabs": tabs })).unwrap_or_default()
                                    }
                                    "browser_new_tab" | "new_tab" => {
                                        let raw_url = t_args.get("url").and_then(|v| v.as_str()).unwrap_or(crate::window::DEFAULT_HOME_URL).trim();
                                        if !(raw_url.starts_with("http://") || raw_url.starts_with("https://")) {
                                            "Hata: new_tab için geçerli bir http:// veya https:// URL gerekli.".to_string()
                                        } else {
                                            let url = raw_url.to_string();
                                            crate::window::send_window_cmd(crate::window::WindowCmd::BrowserNewTab(url.clone()));
                                            tokio::time::sleep(Duration::from_millis(250)).await;
                                            json!({ "ok": true, "action": "new_tab", "url": url }).to_string()
                                        }
                                    }
                                    "browser_switch_tab" | "switch_tab" => {
                                        let id = t_args.get("id").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                                        crate::window::send_window_cmd(crate::window::WindowCmd::BrowserSwitchTab(id));
                                        json!({ "ok": true, "action": "switch_tab", "id": id }).to_string()
                                    }
                                    "browser_close_tab" | "close_tab" => {
                                        let id = t_args.get("id").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                                        crate::window::send_window_cmd(crate::window::WindowCmd::BrowserCloseTab(id));
                                        json!({ "ok": true, "action": "close_tab", "id": id }).to_string()
                                    }
                                    "browser_home" | "home" => {
                                        crate::window::send_window_cmd(crate::window::WindowCmd::BrowserHome);
                                        json!({ "ok": true, "action": "home", "url": "https://duckduckgo.com" }).to_string()
                                    }
                                    _ => match minus_browser::cdp_ensure_page_target(&state_bg.http, 9222).await {
                                        Ok(target) => {
                                            let ws_url = target
                                                .get("webSocketDebuggerUrl")
                                                .and_then(|v| v.as_str())
                                                .unwrap_or("")
                                                .to_string();
                                            if ws_url.is_empty() {
                                                "Hata: Canlı tarayıcı WebSocket adresi bulunamadı.".to_string()
                                            } else {
                                                let tn = tool_name.clone();
                                                let ta = t_args.clone();
                                                match tokio::task::spawn_blocking(move || {
                                                    minus_browser::cdp_run_agent_tool(&ws_url, &tn, &ta)
                                                })
                                                .await
                                                {
                                                    Ok(Ok(val)) => truncate_utf8_chars(
                                                        &serde_json::to_string_pretty(&val).unwrap_or_default(),
                                                        12000,
                                                    ),
                                                    Ok(Err(e)) => format!("Tarayıcı araç hatası ({tool_name}): {e}"),
                                                    Err(e) => format!("Tarayıcı görev hatası: {e}"),
                                                }
                                            }
                                        }
                                        Err(e) => format!("Canlı tarayıcı sekmesi hazır değil: {e}"),
                                    },
                                }
                            };
                            ToolExecResult::from_text(out, tool_start.elapsed().as_millis() as u64)
                        }
                        "web_fetch_content" => {
                            let url = parsed_args
                                .get("url")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .trim();
                            let out = if !(url.starts_with("http://") || url.starts_with("https://")) {
                                "Hata: Geçerli bir http:// veya https:// URL gerekli.".to_string()
                            } else {
                                match state_bg
                                    .http
                                    .get(url)
                                    .header("User-Agent", "Mozilla/5.0 Minus")
                                    .timeout(Duration::from_secs(20))
                                    .send()
                                    .await
                                {
                                    Ok(resp) => {
                                        let status = resp.status();
                                        match resp.text().await {
                                            Ok(body) => {
                                                let text = strip_html_to_text(&body);
                                                if text.is_empty() {
                                                    format!("HTTP {status} (boş içerik)")
                                                } else {
                                                    truncate_utf8_chars(&format!("HTTP {status}\n{text}"), 14000)
                                                }
                                            }
                                            Err(e) => format!("Sayfa okuma hatası: {e}"),
                                        }
                                    }
                                    Err(e) => format!("Bağlantı hatası ({url}): {e}"),
                                }
                            };
                            ToolExecResult::from_text(out, tool_start.elapsed().as_millis() as u64)
                        }
                        _ => {
                            let st_exec = state_bg.clone();
                            let nm_exec = nm.clone();
                            let mut args_exec = parsed_args.clone();
                            if matches!(
                                nm_exec.as_str(),
                                "manage_todos" | "todo_yonet" | "todo" | "todo_listele" | "todo_ekle" | "todo_guncelle" | "todo_sil" | "todo_temizle" | "create_todos" | "update_todos"
                            ) {
                                if let Some(obj) = args_exec.as_object_mut() {
                                    obj.insert("_session_id".to_string(), json!(session_id));
                                }
                            }
                            let sid_exec = session_id.to_string();
                            let handle = tokio::task::spawn_blocking(move || {
                                execute_agent_tool_with_ctx(&st_exec, Some(&sid_exec), &nm_exec, &args_exec)
                            });
                            let res_opt = tokio::select! {
                                biased;
                                _ = async {
                                    loop {
                                        if is_cancelled() {
                                            break;
                                        }
                                        job_bg.notify.notified().await;
                                    }
                                } => None,
                                r = handle => Some(r.unwrap_or_else(|e| ToolExecResult::error_only(format!("Araç çalıştırma hatası: {e}"), 0))),
                            };
                            match res_opt {
                                Some(r) => r,
                                None => break,
                            }
                        }
                    };
                        if !raw_res.is_error && !raw_res.cached {
                            if let Some((ref c_ns, ref c_key, _, ref sem_q)) = cache_spec {
                                let _ = tool_cache::put_cached(
                                    &cache_db,
                                    c_key,
                                    &nm,
                                    c_ns,
                                    sem_q.as_deref().unwrap_or(""),
                                    &raw_res.combined,
                                );
                            }
                            invalidate_agent_tool_cache_on_write(&state_bg, &nm, &parsed_args);
                        }
                        raw_res
                    };
                    if let Some(dk) = dedup_key {
                        if !exec_res.is_error {
                            turn_dedup.entry(dk).or_insert_with(|| exec_res.clone());
                        }
                    }
                    let result_txt = exec_res.combined.clone();
                    let (offload_thresh, offload_preview) = dynamic_offload_limits(ctx_usage_pct);
                    let (ctx_result_txt, offloaded_path) =
                        offload_large_tool_output(&nm, &call_id, &result_txt, offload_thresh, offload_preview);
                    let offloaded_str = offloaded_path.map(|p| p.to_string_lossy().to_string());
                    let tq = crate::v4::system::global_tool_tasks();
                    tq.append_output(&call_id, &truncate_utf8_chars(&result_txt, 500));
                    tq.finish(&call_id, !exec_res.is_error);
                    let tool_meta = json!({
                        "stdout": exec_res.stdout,
                        "stderr": exec_res.stderr,
                        "exit_code": exec_res.exit_code,
                        "is_error": exec_res.is_error,
                        "duration_ms": exec_res.duration_ms,
                        "cached": exec_res.cached,
                        "offloaded_path": offloaded_str
                    });

                    let ev_res = json!({
                        "type": "tool_call_response",
                        "tool_call_id": call_id,
                        "name": nm,
                        "response": result_txt,
                        "stdout": exec_res.stdout,
                        "stderr": exec_res.stderr,
                        "exit_code": exec_res.exit_code,
                        "is_error": exec_res.is_error,
                        "duration_ms": exec_res.duration_ms,
                        "cached": exec_res.cached,
                        "offloaded_path": offloaded_str
                    });
                    push(Bytes::from(format!("data: {ev_res}\n\n")));
                    if nm == "tarayici_kontrol" || nm == "tarayici_ac" {
                        let ev_browser = json!({
                            "type": "browser_event",
                            "tool": nm,
                            "args": parsed_args,
                            "summary": truncate_utf8_chars(&result_txt, 240)
                        });
                        push(Bytes::from(format!("data: {ev_browser}\n\n")));
                    }
                    if matches!(
                        nm.as_str(),
                        "manage_todos" | "todo_yonet" | "todo" | "todo_ekle" | "todo_guncelle" | "todo_sil" | "todo_temizle" | "create_todos" | "update_todos"
                    ) {
                        let todos_path = session_todos_path(state_bg, Some(session_id));
                        let latest_todos = todos::load_todos(&todos_path);
                        let ev_todos = json!({
                            "type": "todos_updated",
                            "session_id": session_id,
                            "todos": latest_todos
                        });
                        push(Bytes::from(format!("data: {ev_todos}\n\n")));
                    }
                    tool_msgs.push(json!({
                        "role": "tool",
                        "tool_call_id": call_id,
                        "name": nm,
                        "content": ctx_result_txt,
                        "tool_meta": tool_meta
                    }));
                }

                let a_msg = json!({
                    "role": "assistant",
                    "content": if round_text.is_empty() { Value::Null } else { json!(round_text) },
                    "tool_calls": assistant_tcs
                });
                db_tool_history.push(a_msg.clone());
                messages.push(a_msg);
                let mut tool_image_paths: Vec<PathBuf> = Vec::new();
                for tm in tool_msgs {
                    if let Some(txt) = tm.get("content").and_then(|v| v.as_str()) {
                        collect_markdown_image_paths(txt, &mut tool_image_paths);
                    }
                    db_tool_history.push(tm.clone());
                    messages.push(json!({
                        "role": "tool",
                        "tool_call_id": tm.get("tool_call_id").cloned().unwrap_or(Value::Null),
                        "content": tm.get("content").cloned().unwrap_or(json!(""))
                    }));
                }
                if !tool_image_paths.is_empty() {
                    if let Some(vision_msg) = build_tool_images_user_message(&tool_image_paths) {
                        messages.push(vision_msg);
                    }
                }
}

fn collect_markdown_image_paths(text: &str, out: &mut Vec<PathBuf>) {
    let mut rest = text;
    while let Some(start) = rest.find("![") {
        rest = &rest[start + 2..];
        let Some(mid) = rest.find("](") else { break; };
        rest = &rest[mid + 2..];
        let Some(end) = rest.find(')') else { break; };
        let raw_path = rest[..end].trim();
        rest = &rest[end + 1..];
        if raw_path.is_empty()
            || raw_path.starts_with("http://")
            || raw_path.starts_with("https://")
            || raw_path.starts_with("data:")
        {
            continue;
        }
        let pb = PathBuf::from(raw_path);
        let ext = pb
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        if matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp" | "gif")
            && pb.is_file()
            && !out.contains(&pb)
        {
            out.push(pb);
            if out.len() >= 2 {
                break;
            }
        }
    }
}

fn build_tool_images_user_message(paths: &[PathBuf]) -> Option<Value> {
    use base64::{engine::general_purpose::STANDARD as B64_STD, Engine as _};
    const MAX_IMAGE_BYTES: usize = 8 * 1024 * 1024;
    let mut parts: Vec<Value> = Vec::new();
    let mut attached: Vec<String> = Vec::new();
    for pb in paths {
        let Ok(bytes) = std::fs::read(pb) else { continue; };
        if bytes.is_empty() || bytes.len() > MAX_IMAGE_BYTES {
            continue;
        }
        let ext = pb
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        let mime = match ext.as_str() {
            "jpg" | "jpeg" => "image/jpeg",
            "webp" => "image/webp",
            "gif" => "image/gif",
            _ => "image/png",
        };
        let b64 = B64_STD.encode(&bytes);
        let data_url = format!("data:{mime};base64,{b64}");
        attached.push(pb.display().to_string());
        parts.push(json!({
            "type": "image_url",
            "image_url": { "url": data_url }
        }));
    }
    if parts.is_empty() {
        return None;
    }
    let mut content = vec![json!({
        "type": "text",
        "text": format!(
            "[Sistem: Araç çıktısındaki görsel doğrudan eklendi ({}). Görseli doğrudan inceleyebilirsin.]",
            attached.join(", ")
        )
    })];
    content.extend(parts);
    Some(json!({
        "role": "user",
        "content": content
    }))
}

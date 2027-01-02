//! Salt okunur araçların paralel ön çalıştırması.

use super::*;

/// Birden çok salt okunur aracı aynı anda çalıştırır; tur durdurulduysa `None`.
pub(super) async fn run_parallel_reads(state_bg: &Arc<AppState>, job_bg: &Arc<StreamJob>, session_id: &str, web_enabled: bool, calls_to_run: &[(String, String, Value, Option<String>)]) -> Option<HashMap<usize, ToolExecResult>> {
    let is_cancelled = || job_bg.inner.locked().cancelled;
    let mut parallel_results: HashMap<usize, ToolExecResult> = HashMap::new();
    if calls_to_run.len() > 1
        && calls_to_run.iter().all(|(_, nm, _, err)| {
            let c = nm.as_str();
            err.is_none()
                && is_read_only_tool(c)
                && (web_enabled || !is_network_tool(c))
                && c != "list_mcp"
        })
    {
        let sem = StdArc::new(tokio::sync::Semaphore::new(PARALLEL_TOOL_MAX_CONCURRENCY));
        let mut js = tokio::task::JoinSet::new();
        let mut seen_parallel_keys: std::collections::HashSet<String> = std::collections::HashSet::new();
        for (idx, (_, nm, parsed_args, _)) in calls_to_run.iter().enumerate() {
            let canon_p = nm.as_str();
            let arg_p_str = serde_json::to_string(parsed_args).unwrap_or_else(|_| "{}".to_string());
            if !seen_parallel_keys.insert(format!("{canon_p}::{arg_p_str}")) {
                continue;
            }
            let st_p = state_bg.clone();
            let sid_p = session_id.to_string();
            let nm_p = nm.clone();
            let args_p = parsed_args.clone();
            let sem_p = sem.clone();
            js.spawn(async move {
                let _permit = sem_p.acquire_owned().await.ok();
                run_one_read(st_p, sid_p, nm_p, args_p, idx).await
            });
        }
        loop {
            if is_cancelled() {
                js.abort_all();
                return None;
            }
            let next_join = tokio::select! {
                biased;
                _ = wait_job_cancelled(job_bg) => {
                    js.abort_all();
                    return None;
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
    Some(parallel_results)
}

/// Salt okunur tek bir araç; önbellekten ya da çalıştırarak, 60 sn sınırıyla.
async fn run_one_read(st_p: Arc<AppState>, sid_p: String, nm_p: String, args_p: Value, idx: usize) -> (usize, ToolExecResult) {
    let t0 = std::time::Instant::now();
    let fut = async {
    let cache_spec = agent_tool_cache_spec(&nm_p, &args_p);
    let cache_db = tool_cache_db_path(&st_p);
    let hit = if let Some((_, ref c_key, ttl_secs)) = cache_spec {
        tool_cache::get_cached(&cache_db, c_key, &nm_p, ttl_secs)
    } else {
        None
    };
    if let Some(cached_txt) = hit {
            ToolExecResult::from_cached_text(cached_txt, t0.elapsed().as_millis() as u64)
        } else {
            let res = if nm_p == tool::RAG_SEARCH {
                run_rag_search_tool(&st_p, &args_p, t0).await
            } else if nm_p == tool::WEB_FETCH_CONTENT {
                let page = fetch_web_page(&args_p).await;
                let ms = t0.elapsed().as_millis() as u64;
                page.map_or_else(|e| ToolExecResult::error_only(e, ms), |text| ToolExecResult::success(text, ms))
            } else {
        if nm_p == tool::FIND_TOOL {
            mcp_call::discover_missing(&st_p).await;
        }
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
    if !res.is_error && !res.cached
        && let Some((c_ns, ref c_key, _)) = cache_spec {
            let _ = tool_cache::put_cached(
                &cache_db,
                c_key,
                &nm_p,
                c_ns,
                "",
                &res.combined,
            );
        }
            res
        }
    };
    match tokio::time::timeout(Duration::from_secs(60), fut).await {
        Ok(res) => (idx, res),
        Err(_) => (
            idx,
            ToolExecResult::error_only(
                format!("Paralel araç zaman aşımı (60s): {nm_p}"),
                t0.elapsed().as_millis() as u64,
            ),
        ),
    }
}

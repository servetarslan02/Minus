//! Tek bir araç çağrısının çalıştırılması.

use super::*;

/// Tek bir araç çağrısını çalıştırır.
#[allow(clippy::too_many_arguments)]
pub(super) async fn run_tool(state_bg: &Arc<AppState>, session_id: &str, backend_base: &str, request_model: &str, use_strata: bool, cloud_provider: Option<&minus_agent::cloud::CloudProviderConfig>, ctx_size: u64, web_enabled: bool, nm: &str, parsed_args: &Value, tool_task_guard: &ToolTaskGuard, tool_start: std::time::Instant) -> ToolExecResult {
                match nm {
        tool::RAG_SEARCH => {
            run_rag_search_tool(state_bg, parsed_args, tool_start).await
        }
        "rag_ingest" => {
            let text_of = |key: &str| parsed_args.get(key).and_then(|v| v.as_str()).unwrap_or("");
            let saved = RagStore::new(&state_bg.paths.data_dir).ingest(text_of("path"), "agent", text_of("text"), now_ms()).await;
            let out = match saved {
                Ok(done) => format!("RAG'a eklendi: {} ({} parça)", done.path, done.chunks),
                Err(e) => format!("RAG hatası: {e}"),
            };
            ToolExecResult::from_text(out, tool_start.elapsed().as_millis() as u64)
        }
        "spawn_subagent" => {
            let task = parsed_args.get("task").and_then(|v| v.as_str()).unwrap_or("").trim();
            let task_id = tool_task_guard.id.clone();
            let progress = move |line: &str| crate::v4::system::global_tool_tasks().append_output(&task_id, line);
            let sub = super::super::subagent::Subagent {
                state: state_bg,
                session_id,
                backend_base,
                model: request_model,
                use_strata,
                cloud: cloud_provider,
                ctx_size,
                web_enabled,
                progress: &progress,
            };
            let answer = sub.run(task).await;
            let ms = tool_start.elapsed().as_millis() as u64;
            answer.map_or_else(|e| ToolExecResult::error_only(e, ms), |text| ToolExecResult::success(text, ms))
        }
        "call_mcp" => {
            let field = |k: &str| parsed_args.get(k).and_then(|v| v.as_str()).unwrap_or("").trim();
            let server = field("server");
            let tool_name = field("tool");
            if server.is_empty() || tool_name.is_empty() {
                ToolExecResult::error_only("Hata: server ve tool gerekli. Biçim: call_expert_tool(server=\"<sunucu>\", tool=\"<araç>\", args={...})".to_string(), 0)
            } else {
                let t_args = parsed_args.get("args").cloned().unwrap_or_else(|| json!({}));
                let res = mcp_call::call(state_bg, Some(session_id), server, tool_name, &t_args).await;
                let ms = tool_start.elapsed().as_millis() as u64;
                match res {
                    Ok(v) => ToolExecResult::success(mcp_call::result_text(&v), ms),
                    Err(e) => ToolExecResult::error_only(format!("MCP hatası ({server}.{tool_name}): {e}"), ms),
                }
            }
        }
        "list_mcp" => {
            let server = parsed_args.get("server").and_then(|v| v.as_str()).unwrap_or("").trim();
            let res = mcp_call::list(state_bg, server).await;
            let ms = tool_start.elapsed().as_millis() as u64;
            match res {
                Ok(t) => ToolExecResult::success(t, ms),
                Err(e) => ToolExecResult::error_only(e, ms),
            }
        }
        tool::WEB_FETCH_CONTENT => {
            let res = fetch_web_page(parsed_args).await;
            let ms = tool_start.elapsed().as_millis() as u64;
            match res {
                Ok(text) => ToolExecResult::success(text, ms),
                Err(e) => ToolExecResult::error_only(e, ms),
            }
        }
        _ => {
            let st_exec = state_bg.clone();
            let nm_exec = nm.to_string();
            let mut args_exec = parsed_args.clone();
            if let Some(obj) = args_exec.as_object_mut() {
                match nm_exec.as_str() {
                    tool::MANAGE_TODOS => drop(obj.insert("_session_id".to_string(), json!(session_id))),
                    tool::POWERSHELL | "shell" => drop(obj.insert("_task_id".to_string(), json!(tool_task_guard.id))),
                    tool::DESKTOP_CONTROL | tool::BROWSER_CONTROL => {
                        obj.insert("_task_id".to_string(), json!(tool_task_guard.id));
                        obj.insert("_model".to_string(), json!(request_model));
                    }
                    _ => {}
                }
            }
            let sid_exec = session_id.to_string();
            if nm == tool::FIND_TOOL {
                mcp_call::discover_missing(state_bg).await;
            }
            tokio::task::spawn_blocking(move || {
                let watch = file_changes::Watch::start(&st_exec, Some(&sid_exec), &nm_exec, &args_exec);
                let mut res = execute_agent_tool_with_ctx(&st_exec, Some(&sid_exec), &nm_exec, &args_exec);
                res.file_changes.extend(watch.finish());
                res
            })
            .await
            .unwrap_or_else(|e| ToolExecResult::error_only(format!("Araç çalıştırma hatası: {e}"), 0))
        }
    }
}

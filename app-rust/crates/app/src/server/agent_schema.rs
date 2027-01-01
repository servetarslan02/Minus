use super::*;
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(super) fn save_direct_turn_to_session_db(
    session_db: &std::path::Path,
    sid: &str,
    agent_name: &str,
    model: &str,
    user_text: &str,
    tool_history: &[Value],
    assistant_text: &str,
    reasoning_text: &str,
    input_tokens: i64,
    output_tokens: i64,
) {
    save_direct_turn_to_session_db_with_llm_user(
        session_db,
        sid,
        agent_name,
        model,
        user_text,
        user_text,
        tool_history,
        assistant_text,
        reasoning_text,
        input_tokens,
        output_tokens,
    );
}

#[allow(clippy::too_many_arguments)]
pub(super) fn save_direct_turn_to_session_db_with_llm_user(
    session_db: &std::path::Path,
    sid: &str,
    agent_name: &str,
    model: &str,
    user_text: &str,
    llm_user_text: &str,
    tool_history: &[Value],
    assistant_text: &str,
    reasoning_text: &str,
    input_tokens: i64,
    output_tokens: i64,
) {
    if let Err(e) = with_db_write(session_db, |conn| {
        let tx = conn.transaction()?;
        let title_snippet: String = user_text
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(64)
            .collect();
        tx.execute(
            "INSERT OR IGNORE INTO sessions (id, created_at, title, working_dir) VALUES (?1, strftime('%Y-%m-%dT%H:%M:%SZ', 'now'), ?2, '')",
            params![sid, title_snippet],
        )?;
        let mut next_pos: i64 = tx
            .query_row(
                "SELECT COALESCE(MAX(position), -1) + 1 FROM session_items WHERE session_id = ?1",
                params![sid],
                |r| r.get(0),
            )
            .unwrap_or(0);

        if !title_snippet.is_empty() {
            tx.execute(
                "UPDATE sessions SET title = ?1 WHERE id = ?2 AND (title IS NULL OR TRIM(title) = '')",
                params![title_snippet, sid],
            )?;
        }

        let user_msg = if !llm_user_text.is_empty() && llm_user_text != user_text {
            json!({ "role": "user", "content": user_text, "llm_content": llm_user_text })
        } else {
            json!({ "role": "user", "content": user_text })
        };
        tx.execute(
            "INSERT INTO session_items (session_id, position, item_type, agent_name, message_json, summary_text, model, usage_json) VALUES (?1, ?2, 'message', '', ?3, '', '', '')",
            params![sid, next_pos, user_msg.to_string()],
        )?;
        next_pos += 1;

        for th in tool_history {
            tx.execute(
                "INSERT INTO session_items (session_id, position, item_type, agent_name, message_json, summary_text, model, usage_json) VALUES (?1, ?2, 'message', ?3, ?4, '', ?5, '')",
                params![sid, next_pos, agent_name, th.to_string(), model],
            )?;
            next_pos += 1;
        }

        let assistant_msg = if reasoning_text.is_empty() {
            json!({ "role": "assistant", "content": assistant_text })
        } else {
            json!({
                "role": "assistant",
                "content": assistant_text,
                "reasoning_content": reasoning_text
            })
        };
        let usage_json = json!({
            "input_tokens": input_tokens,
            "output_tokens": output_tokens,
            "context_length": input_tokens + output_tokens,
            "updated_at_ms": now_ms()
        });
        tx.execute(
            "INSERT INTO session_items (session_id, position, item_type, agent_name, message_json, summary_text, model, usage_json) VALUES (?1, ?2, 'message', ?3, ?4, '', ?5, ?6)",
            params![
                sid,
                next_pos,
                agent_name,
                assistant_msg.to_string(),
                model,
                usage_json.to_string()
            ],
        )?;

        tx.execute(
            "UPDATE sessions SET input_tokens = COALESCE(input_tokens, 0) + ?1, output_tokens = COALESCE(output_tokens, 0) + ?2 WHERE id = ?3",
            params![input_tokens, output_tokens, sid],
        )?;
        tx.commit()
    }) {
        eprintln!("[minus] save_direct_turn_to_session_db hatası (sid={sid}): {e}");
    }
}

pub(super) fn persist_turn_user_message(
    session_db: &std::path::Path,
    sid: &str,
    user_text: &str,
    llm_user_text: &str,
    image: Option<&Path>,
) -> bool {
    match with_db_write(session_db, |conn| {
        let tx = conn.transaction()?;
        let title_snippet: String = user_text
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(64)
            .collect();
        tx.execute(
            "INSERT OR IGNORE INTO sessions (id, created_at, title, working_dir) VALUES (?1, strftime('%Y-%m-%dT%H:%M:%SZ', 'now'), ?2, '')",
            params![sid, title_snippet],
        )?;
        if !title_snippet.is_empty() {
            tx.execute(
                "UPDATE sessions SET title = ?1 WHERE id = ?2 AND (title IS NULL OR TRIM(title) = '')",
                params![title_snippet, sid],
            )?;
        }
        let next_pos: i64 = tx
            .query_row(
                "SELECT COALESCE(MAX(position), -1) + 1 FROM session_items WHERE session_id = ?1",
                params![sid],
                |r| r.get(0),
            )
            .unwrap_or(0);
        let mut user_msg = if !llm_user_text.is_empty() && llm_user_text != user_text {
            json!({ "role": "user", "content": user_text, "llm_content": llm_user_text })
        } else {
            json!({ "role": "user", "content": user_text })
        };
        if let Some(image) = image {
            let mut parts = vec![json!({ "type": "image", "path": image.to_string_lossy() })];
            if !user_text.is_empty() {
                parts.insert(0, json!({ "type": "text", "text": user_text }));
            }
            user_msg["multi_content"] = json!(parts);
        }
        tx.execute(
            "INSERT INTO session_items (session_id, position, item_type, agent_name, message_json, summary_text, model, usage_json) VALUES (?1, ?2, 'message', '', ?3, '', '', '')",
            params![sid, next_pos, user_msg.to_string()],
        )?;
        tx.commit()
    }) {
        Ok(()) => true,
        Err(e) => {
            eprintln!("[minus] persist_turn_user_message hatası (sid={sid}): {e}");
            false
        }
    }
}

/// Sohbetin son satırı yanıtlanmamış bu kullanıcı mesajıysa siler: model beklenirken güvenceye alınan mesaj, bağlamı
/// hazır olunca yeniden yazılır.
pub(super) fn take_back_user_message(session_db: &Path, sid: &str, user_text: &str) {
    let removed = with_db_write(session_db, |conn| {
        conn.execute(
            "DELETE FROM session_items WHERE id = (SELECT id FROM session_items WHERE session_id = ?1 ORDER BY position DESC LIMIT 1)
             AND json_extract(message_json, '$.role') = 'user' AND json_extract(message_json, '$.content') = ?2",
            params![sid, user_text],
        )
    });
    if let Err(e) = removed {
        eprintln!("[minus] bekleyen mesaj geri alınamadı (sid={sid}): {e}");
    }
}

pub(super) fn append_turn_tool_items(
    session_db: &std::path::Path,
    sid: &str,
    agent_name: &str,
    model: &str,
    items: &[Value],
) -> bool {
    if items.is_empty() {
        return true;
    }
    match with_db_write(session_db, |conn| {
        let tx = conn.transaction()?;
        let exists: i64 = tx
            .query_row(
                "SELECT COUNT(1) FROM sessions WHERE id = ?1",
                params![sid],
                |r| r.get(0),
            )
            .unwrap_or(0);
        if exists == 0 {
            return Ok(());
        }
        let first_pos: i64 = tx
            .query_row(
                "SELECT COALESCE(MAX(position), -1) + 1 FROM session_items WHERE session_id = ?1",
                params![sid],
                |r| r.get(0),
            )
            .unwrap_or(0);
        for (pos, th) in (first_pos..).zip(items) {
            tx.execute(
                "INSERT INTO session_items (session_id, position, item_type, agent_name, message_json, summary_text, model, usage_json) VALUES (?1, ?2, 'message', ?3, ?4, '', ?5, '')",
                params![sid, pos, agent_name, th.to_string(), model],
            )?;
        }
        tx.commit()
    }) {
        Ok(()) => true,
        Err(e) => {
            eprintln!("[minus] append_turn_tool_items hatası (sid={sid}): {e}");
            false
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn finalize_turn_assistant_message(
    session_db: &std::path::Path,
    sid: &str,
    agent_name: &str,
    model: &str,
    assistant_text: &str,
    reasoning_text: &str,
    input_tokens: i64,
    output_tokens: i64,
) -> bool {
    match with_db_write(session_db, |conn| {
        let tx = conn.transaction()?;
        let exists: i64 = tx
            .query_row(
                "SELECT COUNT(1) FROM sessions WHERE id = ?1",
                params![sid],
                |r| r.get(0),
            )
            .unwrap_or(0);
        if exists == 0 {
            return Ok(());
        }
        let next_pos: i64 = tx
            .query_row(
                "SELECT COALESCE(MAX(position), -1) + 1 FROM session_items WHERE session_id = ?1",
                params![sid],
                |r| r.get(0),
            )
            .unwrap_or(0);
        let assistant_msg = if reasoning_text.is_empty() {
            json!({ "role": "assistant", "content": assistant_text })
        } else {
            json!({
                "role": "assistant",
                "content": assistant_text,
                "reasoning_content": reasoning_text
            })
        };
        let usage_json = json!({
            "input_tokens": input_tokens,
            "output_tokens": output_tokens,
            "context_length": input_tokens + output_tokens,
            "updated_at_ms": now_ms()
        });
        tx.execute(
            "INSERT INTO session_items (session_id, position, item_type, agent_name, message_json, summary_text, model, usage_json) VALUES (?1, ?2, 'message', ?3, ?4, '', ?5, ?6)",
            params![
                sid,
                next_pos,
                agent_name,
                assistant_msg.to_string(),
                model,
                usage_json.to_string()
            ],
        )?;
        tx.execute(
            "UPDATE sessions SET input_tokens = COALESCE(input_tokens, 0) + ?1, output_tokens = COALESCE(output_tokens, 0) + ?2 WHERE id = ?3",
            params![input_tokens, output_tokens, sid],
        )?;
        tx.commit()
    }) {
        Ok(()) => true,
        Err(e) => {
            eprintln!("[minus] finalize_turn_assistant_message hatası (sid={sid}): {e}");
            false
        }
    }
}

pub(super) fn extract_message_content_text(v: &Value) -> String {
    if let Some(s) = v.get("content").and_then(|x| x.as_str())
        && !s.is_empty() {
            return s.to_string();
        }
    let arr = v
        .get("content")
        .and_then(|x| x.as_array())
        .or_else(|| v.get("multi_content").and_then(|x| x.as_array()));
    if let Some(parts) = arr {
        let mut texts = Vec::new();
        for p in parts {
            if let Some(t) = p.get("text").and_then(|x| x.as_str())
                && !t.trim().is_empty() {
                    texts.push(t);
                }
        }
        return texts.join("\n");
    }
    String::new()
}

pub(super) enum HistoryRange {
    /// Bütün kayıt, budanmadan.
    #[cfg(test)]
    All,
    /// Modele gidecek bölüm: `position` değeri `from` ve sonrası, `pruned_before` öncesindeki araç çıktıları budanmış.
    Model { from: i64, pruned_before: i64 },
    /// Son N kayıt.
    Last(i64),
}

/// Kayıtlı mesajları modele giden biçimiyle yükler. `summary` verilirse daha eski mesajların yerine en başa konur.
pub(super) fn load_session_messages(session_db: &Path, sid: &str, summary: Option<&str>, range: HistoryRange) -> Vec<Value> {
    let (from, pruned_before, limit) = match range {
        #[cfg(test)]
        HistoryRange::All => (i64::MIN, i64::MIN, -1),
        HistoryRange::Model { from, pruned_before } => (from, pruned_before, -1),
        HistoryRange::Last(count) => (i64::MIN, i64::MIN, count),
    };
    let read = || -> rusqlite::Result<Vec<Value>> {
        let conn = open_sqlite_ro(session_db)?;
        let mut stmt = conn.prepare(
            "SELECT message_json, position FROM session_items WHERE session_id = ?1 AND item_type = 'message' AND position >= ?2 ORDER BY position DESC LIMIT ?3",
        )?;
        let rows = stmt.query_map(params![sid, from, limit], |r| Ok((r.get::<_, Option<String>>(0)?, r.get::<_, i64>(1)?)))?;
        let parse = |(raw, position): (Option<String>, i64)| {
            let mut message = serde_json::from_str(&raw?).ok()?;
            minus_tools::legacy::upgrade_stored_message(&mut message);
            if position < pruned_before {
                clear_tool_result(&mut message, PRUNE_MIN_CHARS);
            }
            Some(message)
        };
        Ok(rows.flatten().filter_map(parse).collect())
    };
    let mut raw_msgs = read().unwrap_or_default();
    raw_msgs.extend(summary.map(|text| json!({ "role": "user", "content": text })));
    raw_msgs.reverse();

    // Tam bağlam + KV prefix cache koruması: user, assistant, assistant(tool_calls) ve tool sonuçlarını
    // tool_runner.rs'nin canlı turda gönderdiği birebir formatta koru; yetim tool veya karşılıksız tool_calls'u temizle.
    let mut out: Vec<Value> = Vec::with_capacity(raw_msgs.len());
    let mut expected_tool_ids: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut active_tc_start_idx: Option<usize> = None;
    // Denetim notu, ancak ardından modelin bir sözü geldiyse geçmişte yer alır (canlı turla aynı).
    let mut review_note: Option<String> = None;

    let flush_incomplete_tc = |out: &mut Vec<Value>,
                               expected: &mut std::collections::HashSet<String>,
                               start_idx: &mut Option<usize>| {
        if !expected.is_empty() {
            if let Some(idx) = start_idx.take() {
                out.truncate(idx);
            }
            expected.clear();
        } else {
            *start_idx = None;
        }
    };

    for v in raw_msgs {
        let role = v.get("role").and_then(|x| x.as_str()).unwrap_or("");
        match role {
            "user" => {
                flush_incomplete_tc(&mut out, &mut expected_tool_ids, &mut active_tc_start_idx);
                review_note = None;
                let content = v
                    .get("llm_content")
                    .and_then(|x| x.as_str())
                    .filter(|s| !s.is_empty())
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| extract_message_content_text(&v));
                let images = v.get("multi_content").and_then(|x| x.as_array()).into_iter().flatten().filter_map(|p| p["path"].as_str());
                let content = images.fold(content, |text, path| format!("{text}\n\n[Attached image: `{path}`. Open it with read_file if you need to see it again.]"));
                if !content.is_empty() {
                    out.push(json!({ "role": "user", "content": content.trim_start() }));
                }
            }
            "assistant" => {
                flush_incomplete_tc(&mut out, &mut expected_tool_ids, &mut active_tc_start_idx);
                if let Some(note) = review_note.take() {
                    out.push(json!({ "role": "user", "content": note }));
                }
                let content = extract_message_content_text(&v);
                if let Some((answer, note, criticism)) = chat::self_review::split_saved_row(&content, &v["self_review"]) {
                    out.push(json!({ "role": "assistant", "content": answer }));
                    match criticism {
                        Some(criticism) => out.extend([json!({ "role": "user", "content": note }), json!({ "role": "assistant", "content": criticism })]),
                        None => review_note = Some(note),
                    }
                    continue;
                }
                let valid_tcs: Vec<Value> = v
                    .get("tool_calls")
                    .and_then(|x| x.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter(|tc| {
                                tc.get("id")
                                    .and_then(|x| x.as_str())
                                    .is_some_and(|id| !id.trim().is_empty())
                            })
                            .cloned()
                            .collect()
                    })
                    .unwrap_or_default();
                if !valid_tcs.is_empty() {
                    active_tc_start_idx = Some(out.len());
                    for tc in &valid_tcs {
                        if let Some(id) = tc.get("id").and_then(|x| x.as_str()) {
                            expected_tool_ids.insert(id.to_string());
                        }
                    }
                    out.push(json!({
                        "role": "assistant",
                        "content": if content.is_empty() { Value::Null } else { json!(content) },
                        "tool_calls": valid_tcs
                    }));
                } else if !content.is_empty() {
                    out.push(json!({ "role": "assistant", "content": content }));
                }
            }
            "tool" => {
                let call_id = v
                    .get("tool_call_id")
                    .and_then(|x| x.as_str())
                    .unwrap_or("");
                if !call_id.is_empty() && expected_tool_ids.remove(call_id) {
                    let content = v
                        .get("content")
                        .cloned()
                        .unwrap_or_else(|| json!(""));
                    let mut tool_msg = json!({
                        "role": "tool",
                        "tool_call_id": call_id,
                        "content": content
                    });
                    if let Some(name) = v.get("name").and_then(|x| x.as_str()).filter(|s| !s.is_empty()) {
                        tool_msg["name"] = json!(name);
                    }
                    out.push(tool_msg);
                    if expected_tool_ids.is_empty() {
                        active_tc_start_idx = None;
                    }
                }
            }
            _ => {}
        }
    }

    flush_incomplete_tc(&mut out, &mut expected_tool_ids, &mut active_tc_start_idx);

    // Katı rol-dönüşümlü Jinja şablonları (Qwen/Gemma/Anthropic/OpenAI) için:
    // herhangi bir konumda `assistant` sıkıştırma özeti varsa (ilk mesaj veya PreserveUser sonrası)
    // LLM bağlamında `user` olarak hizala ve ardışık `user/user` ile ardışık düz `assistant/assistant`
    // mesajlarını birleştir.
    let mut normalized: Vec<Value> = Vec::with_capacity(out.len());
    for mut msg in out {
        let role = msg.get("role").and_then(|v| v.as_str()).unwrap_or("");
        let is_summary_asst = role == "assistant"
            && msg.get("tool_calls").is_none()
            && msg
                .get("content")
                .and_then(|v| v.as_str())
                .map(is_compaction_summary_text)
                .unwrap_or(false);
        if is_summary_asst {
            msg["role"] = json!("user");
        }
        // Araç çağrısından önce ayrı satıra yazılmış metin, çağrıyı yapan mesajın metnidir.
        if msg["role"] == "assistant"
            && msg.get("tool_calls").is_some()
            && let Some(prev) = normalized.pop_if(|m| m["role"] == "assistant" && m.get("tool_calls").is_none() && m["content"].is_string())
        {
            let before = prev["content"].as_str().unwrap_or("");
            msg["content"] = json!(msg["content"].as_str().filter(|t| !t.is_empty()).map_or_else(|| before.to_string(), |own| format!("{before}\n\n{own}")));
        }
        let cur_role = msg.get("role").and_then(|v| v.as_str()).unwrap_or("");
        if cur_role == "user"
            && normalized
                .last()
                .and_then(|m| m.get("role"))
                .and_then(|v| v.as_str())
                == Some("user")
            && let Some(new_txt) = msg.get("content").and_then(|v| v.as_str()).map(|s| s.to_string())
            && let Some(last) = normalized.last_mut()
        {
            if let Some(prev_txt) = last.get("content").and_then(|v| v.as_str()).map(|s| s.to_string()) {
                last["content"] = json!(format!("{prev_txt}\n\n{new_txt}"));
                continue;
            } else if let Some(arr) = last.get_mut("content").and_then(|v| v.as_array_mut()) {
                arr.push(json!({ "type": "text", "text": format!("\n\n{new_txt}") }));
                continue;
            }
        }
        if cur_role == "assistant"
            && msg.get("tool_calls").is_none()
            && normalized
                .last()
                .map(|m| {
                    m.get("role").and_then(|v| v.as_str()) == Some("assistant")
                        && m.get("tool_calls").is_none()
                })
                .unwrap_or(false)
            && let Some(new_txt) = msg.get("content").and_then(|v| v.as_str()).map(|s| s.to_string())
            && let Some(last) = normalized.last_mut()
            && let Some(prev_txt) = last.get("content").and_then(|v| v.as_str()).map(|s| s.to_string())
        {
            last["content"] = json!(format!("{prev_txt}\n\n{new_txt}"));
            continue;
        }
        normalized.push(msg);
    }
    normalized
}

pub(super) fn builtin_agent_tools_schema() -> Value {
    // KV-Cache-Safe Fixed Core Tool Schema (21 core + 1 call_expert_tool gateway):
    // Remains 100% byte-identical across turns; expert tools run via gateway without schema bloat.
    json!([
        {
            "type": "function",
            "function": {
                "name": "powershell",
                "description": "Runs a PowerShell command for shell work: builds, tests, git, package managers, system commands. Not for reading, searching, listing or editing files; use read_file, search_files, find_files, list_directory, edit_file, write_file. The real exit code is reported. Commands longer than 60 s become a background job automatically and you are notified when they finish.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "command": { "type": "string", "description": "PowerShell command to execute" },
                        "cwd": { "type": "string", "description": "Working directory" },
                        "timeout_secs": { "type": "integer", "description": "Auto-background promotion threshold in seconds (default 60)" }
                    },
                    "required": ["command"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "run_background_job",
                "description": "Starts a long-running PowerShell command (dev server, build, download, etc.) in the background and returns a job_id. Recall is enabled automatically on completion.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "command": { "type": "string", "description": "PowerShell command to run in background" },
                        "cwd": { "type": "string", "description": "Working directory" }
                    },
                    "required": ["command"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "view_background_job",
                "description": "Reads status, exit code and output of a background job. Do not poll: you are notified when a job finishes.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "job_id": { "type": "string", "description": "Job ID (e.g. job_1)" },
                        "wait_ms": { "type": "integer", "description": "Optional wait duration in ms (max 10000)" },
                        "tail_chars": { "type": "integer", "description": "Number of trailing output characters to return (default 8000)" }
                    },
                    "required": ["job_id"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "list_background_jobs",
                "description": "Lists all running and completed background jobs.",
                "parameters": {
                    "type": "object",
                    "properties": {}
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "stop_background_job",
                "description": "Terminates a running background job and its child processes.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "job_id": { "type": "string", "description": "Job ID to stop (e.g. job_1)" }
                    },
                    "required": ["job_id"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "read_file",
                "description": "Reads a text file or PDF. Long files are returned in pages ending with the start_line to continue from. Read whole files instead of many small ranges, and read several files in parallel in one turn.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": { "type": "string" },
                        "start_line": { "type": "integer" },
                        "end_line": { "type": "integer" }
                    },
                    "required": ["path"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "edit_file",
                "description": "Replaces old_text with new_text in an existing file and returns the diff, so re-reading afterwards is unnecessary. old_text must be unique in the file unless replace_all is true.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": { "type": "string" },
                        "old_text": { "type": "string" },
                        "new_text": { "type": "string" },
                        "replace_all": { "type": "boolean" }
                    },
                    "required": ["path", "old_text", "new_text"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "write_file",
                "description": "Creates a new file or overwrites an existing file. A note the user wants kept in Minus is not a file: use note_write via call_expert_tool.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": { "type": "string" },
                        "content": { "type": "string" }
                    },
                    "required": ["path", "content"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "search_files",
                "description": "Searches file contents with the ripgrep engine (case-insensitive, respects .gitignore). Results are grouped by file with line numbers. path may be a directory or a single file, including PDF.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "query": { "type": "string", "description": "Text or regex pattern (supports '|' alternation, .*, \\d, \\w, \\s, [], ^, $, \\b)" },
                        "path": { "type": "string", "description": "Directory or single file path (including .pdf)" },
                        "ext": { "type": "string", "description": "Only this extension, e.g. rs" },
                        "glob": { "type": "string", "description": "Only matching files, e.g. src/**/*.tsx" },
                        "files_only": { "type": "boolean", "description": "Return only file paths" },
                        "regex": { "type": "boolean", "description": "Force regex mode (true) or literal mode (false). Auto-detected if omitted." },
                        "context_lines": { "type": "integer", "description": "Optional number of context lines (0-10) before and after each match." },
                        "max_results": { "type": "integer" }
                    },
                    "required": ["query"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "find_files",
                "description": "Finds files and folders by name or glob anywhere under path, newest first. Use this instead of listing directories one by one.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "pattern": { "type": "string", "description": "Name part or glob, e.g. config, *.rs, src/**/*.tsx" },
                        "path": { "type": "string" },
                        "max_results": { "type": "integer" }
                    },
                    "required": ["pattern"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "list_directory",
                "description": "Lists one directory. To locate files by name use find_files.",
                "parameters": {
                    "type": "object",
                    "properties": { "path": { "type": "string" } },
                    "required": ["path"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "web_search",
                "description": "Searches the web via DuckDuckGo.",
                "parameters": {
                    "type": "object",
                    "properties": { "query": { "type": "string" } },
                    "required": ["query"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "web_fetch_content",
                "description": "Fetches clean text content from an HTTP/HTTPS web page.",
                "parameters": {
                    "type": "object",
                    "properties": { "url": { "type": "string" } },
                    "required": ["url"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "browser_control",
                "description": "Controls the persistent headless Chrome browser via Playwright MCP (CDP :9222). Workflow: 1) browser_navigate({url}), 2) browser_snapshot({}) to read the inline YAML tree with [ref=e12] ids, 3) act by passing target='e12'. Real tools: browser_navigate({url}), browser_navigate_back({}), browser_snapshot({depth?}), browser_find({text?, regex?}), browser_click({target, element?}), browser_type({target, text, submit?, element?}), browser_fill_form({fields: [{target, name, type, value}]}), browser_select_option({target, values: [...], element?}), browser_hover({target, element?}), browser_press_key({key}), browser_wait_for({text? | textGone? | time?}), browser_take_screenshot({scale: 'css', filename?, fullPage?}), browser_evaluate({function: '() => ...'}), browser_console_messages({level: 'warning'|'info'|'error'}), browser_network_requests({static: false, filter?}), browser_tabs({action: 'list'|'new'|'select'|'close', index?, url?}), browser_resize({width, height}), browser_handle_dialog({accept, promptText?}), browser_mouse_wheel({deltaX, deltaY}), browser_mouse_click_xy({x, y}), browser_close({}). Prefer browser_snapshot over screenshots unless visual verification is needed.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "tool": { "type": "string", "description": "Playwright MCP tool name (e.g. browser_navigate, browser_snapshot, browser_click, browser_type, browser_take_screenshot, browser_evaluate, browser_tabs)" },
                        "args": { "type": "object", "description": "JSON arguments matching the tool (e.g. {url}, {target: 'e12'}, {target: 'e5', text: 'hello', submit: true}, {action: 'list'})" }
                    },
                    "required": ["tool"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "desktop_control",
                "description": "Controls Windows desktop applications and UI elements via Terminator MCP + native Windows UI Automation bridges. Full-screen screenshot: tool='capture_screenshot', args={} (saves PNG with exact WxH resolution and passes it directly to vision). Region crop/zoom screenshot (no PowerShell needed!): tool='capture_screenshot', args={x, y, width, height} (or args={region: {x, y, width, height}}). Inspect UI elements: tool='get_window_tree' with args={process: 'explorer'} (targets real File Explorer CabinetWClass window, not Taskbar) or args={title: 'Window Title'} — returns interactive elements with both control types/names and exact center=(x, y) pixel coordinates. Open File Explorer: tool='open_application', args={app_name: 'explorer', path?: 'C:\\...'} (opens and focuses a real window). Focus any window: tool='activate_element', args={title: 'Window Title'} (or selector 'Window|...' / 'Pane|...'). OS-level shortcuts: tool='press_key_global', args={key: 'Win+E' | 'Alt+D' | 'Ctrl+L' | 'Enter'}. Click by selector ({process, selector}) or exact screen pixels ({x, y}). Also supports get_applications_and_windows_list, type_into_element, invoke_element, set_value, select_option, scroll_element, press_key, mouse_drag, and execute_sequence.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "tool": { "type": "string", "description": "Tool name (e.g. capture_screenshot, get_applications_and_windows_list, get_window_tree, open_application, activate_element, click_element, type_into_element, press_key_global)" },
                        "args": { "type": "object", "description": "Tool arguments (capture_screenshot: {} or {x, y, width, height}; get_window_tree: {process} or {title}; activate_element: {title}; press_key_global: {key}; coordinate click: {x, y}; selector click: {process, selector})" }
                    },
                    "required": ["tool"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "rag_search",
                "description": "Searches the hybrid vector + FTS5 RAG knowledge store.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "query": { "type": "string" },
                        "limit": { "type": "integer" }
                    },
                    "required": ["query"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "memory_search",
                "description": "Searches persistent memory records. To forget or correct a found record: call_expert_tool with tool=memory_delete args={id} or tool=memory_update args={id, content}.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "query": { "type": "string" },
                        "category": { "type": "string" }
                    },
                    "required": ["query"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "memory_add",
                "description": "Saves a deduplicated entry to persistent memory.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "content": { "type": "string" },
                        "category": { "type": "string" }
                    },
                    "required": ["content"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "find_tool",
                "description": "Finds expert and MCP tools for a task and returns ready-to-use call_expert_tool calls with their parameters.",
                "parameters": {
                    "type": "object",
                    "properties": { "query": { "type": "string" } },
                    "required": ["query"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "read_skill",
                "description": "Reads a 3-tier skill (SKILL.md or references/scripts sub-file).",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "name": { "type": "string" },
                        "file": { "type": "string" }
                    },
                    "required": ["name"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "manage_todos",
                "description": "Manages this session's live on-screen task checklist (Ajan Planı). For work with 3+ real steps, create all steps once with batch_create; the first step starts by itself. When a step is finished, mark it 'done' in the same turn as the next step's first call; the next step then starts by itself, so do not send 'in_progress'. A fully finished plan needs no 'clear'; use action='clear' only to drop a plan that is no longer valid (only_done=true removes only completed tasks).",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "action": { "type": "string", "enum": ["list", "add", "batch_create", "update", "delete", "clear"] },
                        "id": { "type": "string", "description": "Task ID (e.g. todo_1)" },
                        "description": { "type": "string", "description": "Task description" },
                        "status": { "type": "string", "enum": ["pending", "in_progress", "done"] },
                        "tasks": { "type": "array", "items": { "type": "string" }, "description": "List of task descriptions for batch_create" },
                        "replace": { "type": "boolean", "description": "Reset existing list on batch_create" },
                        "only_done": { "type": "boolean", "description": "For action='clear': true clears only completed tasks; false (default) clears the entire session plan" }
                    },
                    "required": ["action"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "call_expert_tool",
                "description": tool_catalog::gateway_description(),
                "parameters": {
                    "type": "object",
                    "properties": {
                        "server": { "type": "string", "description": "MCP server name; omit for expert tools" },
                        "tool": { "type": "string", "description": "Tool name on that server, or expert tool name" },
                        "args": { "type": "object", "description": "Tool arguments" }
                    },
                    "required": ["tool"]
                }
            }
        }
    ])
}
pub(super) fn suggest_matching_skill(skills_dir: &Path, user_text: &str) -> Option<String> {
    let low = minus_memory::normalize_tr_lower(user_text);
    if low.starts_with('/') || low.chars().count() < 15 {
        return None;
    }
    const STOP: &[&str] = &[
        "bir", "ve", "bu", "icin", "ile", "olan", "var", "nasil", "nedir", "daha", "cok",
        "gibi", "ama", "the", "and", "for", "with", "that", "this", "use", "skill",
    ];
    let q_tokens: std::collections::HashSet<String> = low
        .split(|c: char| !c.is_alphanumeric() && c != '-')
        .filter(|w| w.chars().count() >= 3 && !STOP.contains(w))
        .map(ToString::to_string)
        .collect();
    if q_tokens.len() < 2 {
        return None;
    }
    let entries = minus_memory::list_skill_catalog_entries(skills_dir);
    let mut best: Option<(usize, String)> = None;
    for (name, desc) in entries {
        let hay = minus_memory::normalize_tr_lower(&format!("{name} {desc}"));
        let hay_tokens: Vec<&str> = hay
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .collect();
        let mut hits = 0usize;
        for t in &q_tokens {
            let t_chars = t.chars().count();
            let matched = hay_tokens.iter().any(|h| {
                if *h == t.as_str() {
                    return true;
                }
                if t_chars >= 4 && h.chars().count() >= 4 {
                    h.starts_with(t.as_str()) || t.starts_with(*h)
                } else {
                    false
                }
            });
            if matched {
                hits += 1;
            }
        }
        if hits >= 2 && best.as_ref().map(|b| hits > b.0).unwrap_or(true) {
            best = Some((hits, name));
        }
    }
    best.map(|(_, n)| n)
}

pub(super) fn truncate_utf8_chars(s: &str, max_chars: usize) -> String {
    let mut chars = s.chars();
    let out: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{out}\n...[kırpıldı]")
    } else {
        out
    }
}

pub(super) fn strip_html_to_text(html: &str) -> String {
    let lower = html.to_ascii_lowercase();
    let mut out = String::with_capacity(html.len().min(32768));
    let mut in_tag = false;
    let mut skip_end: Option<&str> = None;
    let mut i = 0usize;
    let len = html.len();
    while i < len {
        if !html.is_char_boundary(i) {
            i += 1;
            continue;
        }
        if let Some(end_tag) = skip_end {
            if lower[i..].starts_with(end_tag) {
                i += end_tag.len();
                skip_end = None;
                continue;
            }
            let ch = html[i..].chars().next().unwrap_or(' ');
            i += ch.len_utf8();
            continue;
        }
        if lower[i..].starts_with("<script") {
            skip_end = Some("</script>");
            i += 7;
            continue;
        }
        if lower[i..].starts_with("<style") {
            skip_end = Some("</style>");
            i += 6;
            continue;
        }
        let ch = html[i..].chars().next().unwrap_or(' ');
        if ch == '<' {
            in_tag = true;
            out.push(' ');
        } else if ch == '>' {
            in_tag = false;
        } else if !in_tag {
            out.push(ch);
        }
        i += ch.len_utf8();
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod skills_module13_tests {
    use super::*;

    #[test]
    fn suggest_matching_skill_deduplicates_and_avoids_substring_false_positives() {
        let tmp = std::env::temp_dir().join(format!("minus_m13_suggest_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(tmp.join("rust-gelistirme")).unwrap();
        fs::write(
            tmp.join("rust-gelistirme").join("SKILL.md"),
            "---\nname: rust-gelistirme\ndescription: \"Rust cargo derleme, clippy ve test rehberi\"\n---\n# Rust\n",
        )
        .unwrap();
        fs::create_dir_all(tmp.join("varlik-bulma")).unwrap();
        fs::write(
            tmp.join("varlik-bulma").join("SKILL.md"),
            "---\nname: varlik-bulma\ndescription: \"Oyun var ve ara medya paketi\"\n---\n# Varlik\n",
        )
        .unwrap();

        // Tek kelimenin tekrarı hits>=2 eşiğini geçmemeli
        assert_eq!(
            suggest_matching_skill(&tmp, "rust rust rust rust lütfen kontrol et"),
            None
        );

        // Kısa 3 harfli tokenlar alakasız kelimeler içinde alt-dize olarak eşleşmemeli
        assert_eq!(
            suggest_matching_skill(&tmp, "karakterler kararli sekilde calisiyor mu"),
            None
        );

        // İki farklı gerçek eşleşme doğru beceriyi önermeli
        assert_eq!(
            suggest_matching_skill(&tmp, "Rust cargo derleme hatasini nasil cozerim"),
            Some("rust-gelistirme".to_string())
        );

        let _ = fs::remove_dir_all(&tmp);
    }
}


//! Turun iletilerini ve araç adımlarını kaydeder.

use super::*;

/// Sohbetin ilk başlığı: isteğin kendisi. Ekli belgelerin metni isteğin önünde gelir, başlığa girmez.
pub(super) fn title_of(user_text: &str) -> String {
    let request = if user_text.starts_with("[Ekli Belge: ") { user_text.rsplit("\n\n").next().unwrap_or(user_text) } else { user_text };
    request.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(64).collect()
}

#[cfg(test)]
#[test]
pub(super) fn a_title_is_the_request_not_the_attached_text() {
    assert_eq!(title_of("[Ekli Belge: a.txt]\nuzun metin\n\n[Ekli Belge: b.txt]\nbaşka\n\nBunları  karşılaştır"), "Bunları karşılaştır");
    assert_eq!(title_of("İlk paragraf\n\nikinci"), "İlk paragraf ikinci");
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(in super::super) fn save_direct_turn_to_session_db(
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
pub(in super::super) fn save_direct_turn_to_session_db_with_llm_user(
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
) -> bool {
    let saved = with_db_write(session_db, |conn| {
        let tx = conn.transaction()?;
        let title_snippet = title_of(user_text);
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
    });
    if let Err(e) = &saved {

        eprintln!("[minus] save_direct_turn_to_session_db hatası (sid={sid}): {e}");
    }
    saved.is_ok()
}

pub(in super::super) fn persist_turn_user_message(
    session_db: &std::path::Path,
    sid: &str,
    user_text: &str,
    llm_user_text: &str,
    image: Option<&Path>,
) -> bool {
    match with_db_write(session_db, |conn| {
        let tx = conn.transaction()?;
        let title_snippet = title_of(user_text);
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
pub(in super::super) fn take_back_user_message(session_db: &Path, sid: &str, user_text: &str) {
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

pub(in super::super) fn append_turn_tool_items(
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
pub(in super::super) fn finalize_turn_assistant_message(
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

pub(in super::super) fn truncate_utf8_chars(s: &str, max_chars: usize) -> String {
    let mut chars = s.chars();
    let out: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{out}\n...[kırpıldı]")
    } else {
        out
    }
}

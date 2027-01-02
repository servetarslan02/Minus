//! Sohbet geçmişini veritabanından okur.

use super::*;

pub(in super::super) fn extract_message_content_text(v: &Value) -> String {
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

pub(in super::super) enum HistoryRange {
    /// Bütün kayıt, budanmadan.
    #[cfg(test)]
    All,
    /// Modele gidecek bölüm: `position` değeri `from` ve sonrası, `pruned_before` öncesindeki araç çıktıları budanmış.
    Model { from: i64, pruned_before: i64 },
    /// Son N kayıt.
    Last(i64),
}

/// Kayıtlı mesajları modele giden biçimiyle yükler. `summary` verilirse daha eski mesajların yerine en başa konur.
pub(in super::super) fn load_session_messages(session_db: &Path, sid: &str, summary: Option<&str>, range: HistoryRange) -> Vec<Value> {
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
                clear_old_message(&mut message, PRUNE_MIN_CHARS);
            }
            Some(message)
        };
        Ok(rows.flatten().filter_map(parse).collect())
    };
    let mut raw_msgs = read().unwrap_or_default();
    raw_msgs.extend(summary.map(|text| json!({ "role": "user", "content": text })));
    raw_msgs.reverse();

    let out = pair_tool_calls(raw_msgs);

    normalize_turns(out)
}

/// Kayıtlı mesajları yeniden oynatırken bekleyen araç çağrılarını izler.
#[derive(Default)]
struct Replay {
    out: Vec<Value>,
    expected: std::collections::HashSet<String>,
    open_at: Option<usize>,
    /// Denetim notu, ancak ardından modelin bir sözü geldiyse geçmişte yer alır (canlı turla aynı).
    review_note: Option<String>,
}

impl Replay {
    /// Sonucu gelmemiş araç çağrısı ve sonrası geçmişten atılır.
    fn drop_incomplete(&mut self) {
        if !self.expected.is_empty() {
            if let Some(idx) = self.open_at {
                self.out.truncate(idx);
            }
            self.expected.clear();
        }
        self.open_at = None;
    }

    fn user(&mut self, v: &Value) {
        self.drop_incomplete();
        self.review_note = None;
        let content = v
            .get("llm_content")
            .and_then(|x| x.as_str())
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .unwrap_or_else(|| extract_message_content_text(v));
        let images = v.get("multi_content").and_then(|x| x.as_array()).into_iter().flatten().filter_map(|p| p["path"].as_str());
        let content = images.fold(content, |text, path| format!("{text}\n\n[Attached image: `{path}`. Open it with read_file if you need to see it again.]"));
        if !content.is_empty() {
            self.out.push(json!({ "role": "user", "content": content.trim_start() }));
        }
    }

    fn assistant(&mut self, v: &Value) {
        self.drop_incomplete();
        if let Some(note) = self.review_note.take() {
            self.out.push(json!({ "role": "user", "content": note }));
        }
        let (content, note) = chat::self_review::stored_parts(extract_message_content_text(v), &v["self_review"]);
        self.review_note = note;
        let has_id = |tc: &&Value| tc.get("id").and_then(|x| x.as_str()).is_some_and(|id| !id.trim().is_empty());
        let calls: Vec<Value> = v.get("tool_calls").and_then(|x| x.as_array()).into_iter().flatten().filter(has_id).cloned().collect();
        if !calls.is_empty() {
            self.open_at = Some(self.out.len());
            self.expected.extend(calls.iter().filter_map(|tc| tc.get("id").and_then(|x| x.as_str())).map(str::to_string));
            self.out.push(json!({
                "role": "assistant",
                "content": if content.is_empty() { Value::Null } else { json!(content) },
                "tool_calls": calls
            }));
        } else if !content.is_empty() {
            self.out.push(json!({ "role": "assistant", "content": content }));
        }
    }

    fn tool_result(&mut self, v: &Value) {
        let call_id = v.get("tool_call_id").and_then(|x| x.as_str()).unwrap_or("");
        if call_id.is_empty() || !self.expected.remove(call_id) {
            return;
        }
        let content = v.get("content").cloned().unwrap_or_else(|| json!(""));
        let mut tool_msg = json!({ "role": "tool", "tool_call_id": call_id, "content": content });
        if let Some(name) = v.get("name").and_then(|x| x.as_str()).filter(|s| !s.is_empty()) {
            tool_msg["name"] = json!(name);
        }
        self.out.push(tool_msg);
        if self.expected.is_empty() {
            self.open_at = None;
        }
    }
}

/// Tam bağlam ve önek önbelleği koruması: kullanıcı, model, araç çağrısı ve sonuçları canlı turdaki
/// biçimiyle korunur; yetim araç sonucu ya da karşılıksız çağrı atılır.
fn pair_tool_calls(messages: Vec<Value>) -> Vec<Value> {
    let mut replay = Replay { out: Vec::with_capacity(messages.len()), ..Default::default() };
    for v in messages {
        match v.get("role").and_then(|x| x.as_str()).unwrap_or("") {
            "user" => replay.user(&v),
            "assistant" => replay.assistant(&v),
            "tool" => replay.tool_result(&v),
            _ => {}
        }
    }
    replay.drop_incomplete();
    replay.out
}

/// Katı rol-dönüşümlü Jinja şablonları (Qwen/Gemma/Anthropic/OpenAI) için:
/// herhangi bir konumda `assistant` sıkıştırma özeti varsa (ilk mesaj veya PreserveUser sonrası)
/// LLM bağlamında `user` olarak hizala ve ardışık `user/user` ile ardışık düz `assistant/assistant`
/// mesajlarını birleştir.
fn normalize_turns(out: Vec<Value>) -> Vec<Value> {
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
        if !merge_into_previous(&mut normalized, &msg) {
            normalized.push(msg);
        }
    }
    normalized
}

/// Art arda gelen aynı roldeki düz mesajları birleştirir; birleştirdiyse `true`.
fn merge_into_previous(normalized: &mut [Value], msg: &Value) -> bool {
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
                return true;
            } else if let Some(arr) = last.get_mut("content").and_then(|v| v.as_array_mut()) {
                arr.push(json!({ "type": "text", "text": format!("\n\n{new_txt}") }));
                return true;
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
            return true;
        }
    false
}

//! Modele giden uyarı notları ve yarım kalan iş hatırlatması.

use super::*;

/// Mesaj listesinde `idx` konumundaki mesaj zaten `role: "user"` ise (metin veya multimodal dizi)
/// bildirim metnini o mesajın başına birleştirir; aksi halde `idx` konumuna yeni `user` mesajı ekler.
/// Katı rol-dönüşümlü Jinja/Anthropic/Gemma şablonlarında ardışık `user/user` HTTP 400 hatasını önler.
pub fn prepend_notice_to_or_insert_user(messages: &mut Vec<Value>, idx: usize, notice: &str) {
    if messages
        .get(idx)
        .and_then(|m| m.get("role"))
        .and_then(|v| v.as_str())
        == Some("user")
    {
        if let Some(existing) = messages[idx]
            .get("content")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
        {
            messages[idx]["content"] = json!(format!("{notice}\n\n{existing}"));
            return;
        }
        if let Some(arr) = messages[idx]
            .get_mut("content")
            .and_then(|v| v.as_array_mut())
        {
            arr.insert(0, json!({ "type": "text", "text": format!("{notice}\n\n") }));
            return;
        }
        messages[idx]["content"] = json!(notice);
        return;
    }
    let pos = idx.min(messages.len());
    messages.insert(pos, json!({ "role": "user", "content": notice }));
}

/// Yeni bir iş istemeyen, yalnız "sürdür" diyen kısa mesaj.
pub fn asks_to_continue(text: &str) -> bool {
    let text = minus_core::fold_tr_lower(&own_user_text(text));
    let words: Vec<&str> = text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    (1..=6).contains(&words.len()) && words.iter().any(|w| matches!(*w, "devam" | "surdur" | "sürdür" | "continue"))
}

/// Turun isteği, tek satırda. "Devam et" denmişse yarım kalan turunki sürer.
pub fn run_request(user_text: &str, previous: Option<&Value>) -> String {
    let carried = previous.filter(|_| asks_to_continue(user_text)).and_then(|run| run["state"]["request"].as_str()).filter(|r| !r.is_empty());
    carried.map_or_else(|| single_line(&own_user_text(user_text), 220), String::from)
}

pub(super) fn single_line(raw: &str, max_chars: usize) -> String {
    let line = raw.split(|c: char| c.is_control() || c.is_whitespace()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(max_chars) {
        Some((end, _)) => format!("{}…", line[..end].trim_end()),
        None => line,
    }
}

/// Önceki tur bitmeden kesildiyse modele bunu söyleyen not: istek neydi, nerede kaldı.
pub fn unfinished_run_note(run: &Value) -> Option<String> {
    if !matches!(run["status"].as_str()?, "running" | "interrupted" | "error") {
        return None;
    }
    let state = &run["state"];
    let text = |key: &str| state[key].as_str().map(str::trim).filter(|s| !s.is_empty());
    let request = text("request")?;
    let mut lines = vec![format!("Your previous run in this chat was cut off before it finished. It was working on: {request}")];
    if let Some(tool) = text("last_tool") {
        lines.push(format!("Last tool it used: {tool}"));
    }
    let files: Vec<&str> = state["mutated_paths"].as_array().into_iter().flatten().filter_map(Value::as_str).take(12).collect();
    if !files.is_empty() {
        lines.push(format!("Files it changed: {}", files.join(", ")));
    }
    lines.push("If the user asks to continue, go on from that point without repeating finished steps. Otherwise do what the new message asks.".into());
    Some(lines.join("\n"))
}

pub(super) fn is_barrier_notice_msg(m: &Value) -> bool {
    let check = |s: &str| s.starts_with("[ACİL BAĞLAM BARİYERİ") || s.starts_with(crate::SUMMARY_HEADER);
    match m.get("content") {
        Some(Value::String(s)) => check(s),
        Some(Value::Array(arr)) => arr
            .iter()
            .any(|p| p.get("text").and_then(|v| v.as_str()).is_some_and(check)),
        _ => false,
    }
}

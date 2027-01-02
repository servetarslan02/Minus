//! Eski araç sonuçlarını kısaltıp bağlamda yer açar.

use minus_core::tool_names as tool;
use super::*;

/// Read-only, side-effect-free tools that can safely run in parallel via `tokio::JoinSet`.
pub fn is_read_only_tool(name: &str) -> bool {
    matches!(
        name,
        // Canonical English tool names
        tool::READ_FILE
            | tool::SEARCH_FILES
            | tool::FIND_FILES
            | tool::LIST_DIRECTORY
            | "directory_tree"
            | tool::WEB_SEARCH
            | tool::WEB_FETCH_CONTENT
            | tool::FIND_TOOL
            | "search_skills"
            | tool::READ_SKILL
            | tool::MEMORY_SEARCH
            | "memory_context"
            | "memory_status"
            | "memory_graph_query"
            | "note_read"
            | "notes_list"
            | "note_search"
            | tool::LIST_BACKGROUND_JOBS
            | "list_mcp"
            | "analyze_project"
            | "ast_search"
            | "file_outline"
            | "find_symbol"
            | "find_references"
            | "list_sessions"
            | "read_session"
            | "session_search"
            | tool::RAG_SEARCH
            | "doc_query"
            | "view_image"
            | "search_images"
            | "git_status"
            | "git_diff"
            | "git_log"
    )
}

/// Anthropic tarzı Tool Result Clearing & Thinking Clearing (Kademe 0.5):
/// Eski (son `keep_recent` mesajdan önceki) büyük araç çıktılarını tek satırlık mezar taşına indirger,
/// varsa `[TAM ÇIKTI DOSYAYA KAYDEDİLDİ: ...]` referansını korur ve eski `assistant` mesajlarındaki
/// `reasoning_content` alanını temizler.
pub(super) fn clear_old_tool_results(
    messages: &mut [Value],
    keep_recent: usize,
    min_chars: usize,
) -> usize {
    let cutoff = messages.len().saturating_sub(keep_recent);
    let mut cleared = 0usize;
    for msg in messages.iter_mut().take(cutoff) {
        let had_thinking = msg["role"] == "assistant" && msg.as_object_mut().is_some_and(|obj| obj.remove("reasoning_content").is_some());
        cleared += usize::from(had_thinking || clear_tool_result(msg, min_chars));
    }
    cleared
}

/// Bundan kısa araç çıktısı budanmaz.
pub const PRUNE_MIN_CHARS: usize = 600;

/// `min_chars` karakterden uzun araç çıktısının yerine ne olduğunu söyleyen tek satır bırakır. Aynı girdi hep aynı
/// metni verir; canlı sohbet ile kayıttan yüklenen sohbet bu sayede birebir aynı kalır.
pub fn clear_tool_result(msg: &mut Value, min_chars: usize) -> bool {
    if msg["role"] != "tool" {
        return false;
    }
    let Some(content) = msg.get("content").and_then(|v| v.as_str()) else {
        return false;
    };
    let char_count = content.chars().count();
    if content.starts_with("[Temizlendi:") || char_count <= min_chars {
        return false;
    }
    let tool_name = msg.get("name").and_then(|v| v.as_str()).filter(|s| !s.is_empty()).unwrap_or("arac");
    let offloaded_line = content.lines().rev().find(|l| l.contains("[TAM ÇIKTI DOSYAYA KAYDEDİLDİ:"));
    // Hangi satırların okunduğu bilgisi kalsın ki model dosyayı baştan taramasın.
    let range = content.lines().next().filter(|l| l.starts_with("[Satır ")).map(|l| format!(" {l}")).unwrap_or_default();
    let mut tombstone = format!(
        "[Temizlendi: {tool_name} çıktısı{range} ({char_count} krk) yer açmak için kaldırıldı; belirli bir ayrıntı gerekirse search_files ya da dar satır aralığıyla al]"
    );
    if let Some(line) = offloaded_line {
        tombstone.push('\n');
        tombstone.push_str(line);
    }
    msg["content"] = json!(tombstone);
    true
}

/// Yer açarken eski bir mesajdan neler atılır: uzun araç çıktısı ve araca gönderilmiş uzun metin.
pub fn clear_old_message(msg: &mut Value, min_chars: usize) -> bool {
    clear_tool_result(msg, min_chars) || clear_sent_text(msg, min_chars)
}

/// Eski araç çağrılarındaki uzun metnin (yazılan dosya, komut, not, alt ajan görevi…) yerine ne olduğunu söyleyen tek
/// satır bırakır. Yollar, adlar ve kimlikler çağrıda aynen kalır.
pub(super) fn clear_sent_text(msg: &mut Value, min_chars: usize) -> bool {
    let Some(calls) = msg.get_mut("tool_calls").and_then(Value::as_array_mut) else { return false };
    let mut cleared = false;
    for call in calls {
        let Some(mut args) = call["function"]["arguments"].as_str().and_then(|raw| serde_json::from_str::<Value>(raw).ok()) else { continue };
        let on_disk = matches!(call["function"]["name"].as_str(), Some(tool::WRITE_FILE | tool::EDIT_FILE));
        if shorten_texts("", &mut args, on_disk, min_chars) {
            call["function"]["arguments"] = json!(args.to_string());
            cleared = true;
        }
    }
    cleared
}

pub(super) fn shorten_texts(key: &str, value: &mut Value, on_disk: bool, min_chars: usize) -> bool {
    match value {
        Value::Object(map) => map.iter_mut().fold(false, |done, (k, v)| shorten_texts(k, v, on_disk, min_chars) | done),
        Value::Array(items) => items.iter_mut().fold(false, |done, v| shorten_texts(key, v, on_disk, min_chars) | done),
        Value::String(text) => {
            let key = key.to_ascii_lowercase();
            let chars = text.chars().count();
            if chars <= min_chars || is_cleared_text(text) || ["path", "name", "id", "url", "uri", "cwd", "query", "pattern"].iter().any(|k| key.ends_with(k)) {
                return false;
            }
            // Model iç çağrının parametrelerini metin olarak yazmış olabilir; içindeki ad ve yol kaybolmasın.
            if let Ok(mut inner @ Value::Object(_)) = serde_json::from_str::<Value>(text) {
                let done = shorten_texts("", &mut inner, on_disk, min_chars);
                if done {
                    *text = inner.to_string();
                }
                return done;
            }
            let lines = text.lines().count();
            let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
            let head = |n: usize| words.chars().take(n).collect::<String>();
            let tail = |n: usize| words.chars().skip(words.chars().count().saturating_sub(n)).collect::<String>();
            *text = if on_disk {
                let first: String = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim().chars().take(80).collect();
                format!("{MARK}dosyaya yazılan metin, {lines} satır, {chars} krk, ilk satırı: {first} … Dosyanın şimdiki hâlini read_file verir]")
            } else if ["command", "cmd", "script", "code"].contains(&key.as_str()) {
                format!("{MARK}komut, {lines} satır, {chars} krk, başı: {} … sonu: {}]", head(200), tail(120))
            } else {
                format!("{MARK}uzun metin, {lines} satır, {chars} krk, başı: {} … sonu: {}]", head(120), tail(80))
            };
            true
        }
        _ => false,
    }
}

pub(super) const MARK: &str = "[Temizlendi: ";

pub(super) fn is_cleared_text(text: &str) -> bool {
    text.trim_start_matches(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '`')).starts_with(MARK) && text.contains(" krk")
}

/// Model, geçmişte gördüğü kısaltılmış satırı asıl metin sanıp geri gönderebilir: dosya silinir, satır komut diye
/// çalışırdı. Böyle bir çağrı hiçbir araca ulaşmaz.
pub fn copied_mark_error(args: &Value) -> Option<String> {
    fn copied(value: &Value) -> bool {
        match value {
            Value::String(text) => is_cleared_text(text),
            Value::Array(items) => items.iter().any(copied),
            Value::Object(map) => map.values().any(copied),
            _ => false,
        }
    }
    copied(args).then(|| "Hata: bu, geçmişte yer açmak için kısaltılmış bir metnin yer tutucusu; araç çalıştırılmadı. Dosyaysa önce read_file ile oku, komut ya da metinse tamamını yeniden yaz.".to_string())
}

/// Kademe 1 Micro-Compaction: LLM çağrısı yapmadan, eski (son `keep_recent` mesajdan önceki)
/// büyük `tool` sonuçlarını baş+son korumalı kırpar. Önek (system) bozulmaz.
pub(super) fn micro_compact_tool_results(
    messages: &mut [Value],
    keep_recent: usize,
    max_old_tool_chars: usize,
) -> usize {
    let cutoff = messages.len().saturating_sub(keep_recent);
    let mut compacted = 0usize;
    for msg in messages.iter_mut().take(cutoff) {
        if msg.get("role").and_then(|v| v.as_str()) != Some("tool") {
            continue;
        }
        let Some(content) = msg.get("content").and_then(|v| v.as_str()) else {
            continue;
        };
        if content.starts_with("[Temizlendi:") {
            continue;
        }
        if content.chars().count() > max_old_tool_chars {
            let offloaded_line = content
                .lines()
                .rev()
                .find(|l| l.contains("[TAM ÇIKTI DOSYAYA KAYDEDİLDİ:"))
                .map(|s| s.to_string());
            let mut trimmed = trim_head_tail(content, max_old_tool_chars);
            if let Some(line) = offloaded_line
                && !trimmed.contains("[TAM ÇIKTI DOSYAYA KAYDEDİLDİ:")
            {
                trimmed.push('\n');
                trimmed.push_str(&line);
            }
            msg["content"] = json!(trimmed);
            compacted += 1;
        }
    }
    compacted
}

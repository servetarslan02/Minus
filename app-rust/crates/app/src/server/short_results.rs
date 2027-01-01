//! Hafıza, not, sohbet, belge ve proje araçlarının modele giden metni. Aynı bilgi girintili JSON yerine
//! kayıt başına bir satırla yazılır; sığmayan kayıtlar ortasından kesilmez, sayısı söylenir.

use super::*;

fn text<'a>(row: &'a Value, key: &str) -> &'a str {
    row[key].as_str().unwrap_or("").trim()
}

/// `2027-01-01T08:53:05.530Z` → `2027-01-01 08:53`
fn minute(stamp: &str) -> String {
    stamp.chars().take(16).collect::<String>().replace('T', " ")
}

fn day(stamp: &str) -> &str {
    stamp.get(..10).unwrap_or(stamp)
}

/// Unix milisaniyesinden UTC günü (Howard Hinnant'ın `civil_from_days` hesabı).
fn date_of(ms: i64) -> String {
    let z = ms.div_euclid(86_400_000) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    format!("{}-{month:02}-{:02}", yoe + era * 400 + i64::from(month <= 2), doy - (153 * mp + 2) / 5 + 1)
}

/// Satırları `max` harfe sığdırır; ilk satır tek başına sığmıyorsa o kesilir.
fn join(lines: Vec<String>, max: usize, empty: &str) -> String {
    if lines.is_empty() {
        return empty.to_string();
    }
    let total = lines.len();
    let (mut out, mut used, mut shown) = (String::new(), 0, 0);
    for line in lines {
        let size = line.chars().count() + 1;
        if shown > 0 && used + size > max {
            break;
        }
        if shown > 0 {
            out.push('\n');
        }
        out.push_str(&if size > max { truncate_utf8_chars(&line, max) } else { line });
        used += size;
        shown += 1;
    }
    if shown < total {
        out.push_str(&format!("\n(+{} more; narrow the query or lower the limit)", total - shown));
    }
    out
}

pub(super) fn memories(rows: &[Value]) -> String {
    let lines = rows
        .iter()
        .map(|m| {
            let about: Vec<&str> = [text(m, "category"), day(text(m, "updated_at"))].into_iter().filter(|s| !s.is_empty()).collect();
            format!("[id {}] {} ({})", m["id"], text(m, "content"), about.join(", "))
        })
        .collect();
    join(lines, 8000, "No matching memory.")
}

pub(super) fn edges<T: serde::Serialize>(rows: &[T]) -> String {
    let lines = rows
        .iter()
        .filter_map(|row| serde_json::to_value(row).ok())
        .map(|e| {
            let mut line = format!("[id {}] {} --{}--> {}", e["id"], text(&e, "subject"), text(&e, "predicate"), text(&e, "object"));
            let (from, until) = (day(text(&e, "valid_from")), day(text(&e, "valid_until")));
            match (from.is_empty(), until.is_empty()) {
                (_, false) => line.push_str(&format!(" ({from} to {until})")),
                (false, true) => line.push_str(&format!(" (since {from})")),
                _ => {}
            }
            if !matches!(text(&e, "status"), "" | "active") {
                line.push_str(&format!(" [{}]", text(&e, "status")));
            }
            if let Some(sure) = e["confidence"].as_f64().filter(|c| *c < 0.7) {
                line.push_str(&format!(" [confidence {sure:.2}]"));
            }
            if !text(&e, "workspace").is_empty() {
                line.push_str(&format!(" [{}]", text(&e, "workspace")));
            }
            line
        })
        .collect();
    join(lines, 8000, "No matching relation.")
}

pub(super) fn notes(rows: &[Value]) -> String {
    let lines = rows
        .iter()
        .map(|n| {
            let when = n["modified_ms"].as_i64().map(|ms| format!(", {}", date_of(ms))).unwrap_or_default();
            format!("{} ({} bytes{when})", text(n, "name"), n["size"])
        })
        .collect();
    join(lines, 8000, "No notes.")
}

pub(super) fn note_hits(rows: &[Value]) -> String {
    join(rows.iter().map(|n| format!("{}:{}: {}", text(n, "name"), n["line"], text(n, "snippet"))).collect(), 8000, "No matching note.")
}

pub(super) fn sessions(rows: &[Value]) -> String {
    join(rows.iter().map(|s| format!("{} | {} | {}", text(s, "id"), minute(text(s, "created_at")), text(s, "title"))).collect(), 8000, "No past sessions.")
}

pub(super) fn session_hits(rows: &[Value]) -> String {
    let lines = rows
        .iter()
        .map(|s| {
            let head = format!("{} | {} | {}", text(s, "session_id"), day(text(s, "created_at")), text(s, "title"));
            if text(s, "snippet").is_empty() || text(s, "snippet") == text(s, "title") { head } else { format!("{head}\n  {}", text(s, "snippet")) }
        })
        .collect();
    join(lines, 8000, "No matching session.")
}

pub(super) fn documents<T: serde::Serialize>(hits: &[T]) -> String {
    let lines = hits
        .iter()
        .filter_map(|hit| serde_json::to_value(hit).ok())
        .map(|h| {
            let heading = if text(&h, "heading").is_empty() { String::new() } else { format!(" · {}", text(&h, "heading")) };
            format!("[{} #{}{heading}]\n{}\n", text(&h, "doc_path"), h["chunk_index"], text(&h, "content"))
        })
        .collect();
    join(lines, 10_000, "No matching document.").trim_end().to_string()
}

pub(super) fn skills(found: &Value) -> String {
    let lines = found["skills"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|s| {
            let line = format!("{}: {}", text(s, "name"), text(s, "description"));
            if text(s, "snippet").is_empty() || text(s, "description").contains(text(s, "snippet")) { line } else { format!("{line}\n  {}", text(s, "snippet")) }
        })
        .collect::<Vec<_>>();
    let found_any = !lines.is_empty();
    let out = join(lines, 8000, "No matching skill.");
    if found_any { format!("{out}\nOpen one with read_skill(name).") } else { out }
}

pub(super) fn code_matches(found: &Value) -> String {
    let rows = found["matches"].as_array().map(Vec::as_slice).unwrap_or_default();
    let total = found["total_matches"].as_u64().unwrap_or(0);
    let mut out = if total > rows.len() as u64 { format!("{} of {total} matches\n", rows.len()) } else { String::new() };
    if !text(found, "note").is_empty() {
        out.push_str(&format!("({})\n", text(found, "note")));
    }
    out + &join(rows.iter().map(|m| format!("{}:{}: {}", text(m, "file"), m["line"], text(m, "text"))).collect(), 10_000, "No match. A pattern has to be a whole construct: a function needs its body, as in fn $NAME($$$) { $$$ }. Use search_files for plain text.")
}

fn rel_display(path: &Path, base: &Path) -> String {
    path.strip_prefix(base)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

pub(super) fn symbol_outline(base: &Path, file: &Path, syms: &[minus_tools::symbols::Symbol]) -> String {
    if syms.is_empty() {
        return format!("No symbols found in {}.", rel_display(file, base));
    }
    let total = syms.len();
    let cap = 50usize;
    let mut lines: Vec<String> = syms
        .iter()
        .take(cap)
        .map(|s| {
            let rel = rel_display(&s.file, base);
            let kind = match &s.parent {
                Some(p) => format!("{}({p})", s.kind.as_str()),
                None => s.kind.as_str().to_string(),
            };
            format!("{rel}:{}  {kind}  {}", s.line, s.signature)
        })
        .collect();
    if total > cap {
        lines.push(format!(
            "(+{} more symbols; use find_symbol(name, path=\"{}\") to narrow the search)",
            total - cap,
            rel_display(file, base)
        ));
    }
    lines.join("\n")
}

pub(super) fn symbol_matches(
    base: &Path,
    query: &str,
    syms: &[minus_tools::symbols::Symbol],
    limit: usize,
    suggestions: &[String],
) -> String {
    if syms.is_empty() {
        return if suggestions.is_empty() {
            format!("No symbol matching '{query}'.")
        } else {
            format!("No symbol matching '{query}'. Closest: {}", suggestions.join(", "))
        };
    }
    let cap = limit.clamp(1, 50);
    let total = syms.len();
    let mut lines: Vec<String> = syms
        .iter()
        .take(cap)
        .map(|s| {
            let rel = rel_display(&s.file, base);
            let kind = match &s.parent {
                Some(p) => format!("{}({p})", s.kind.as_str()),
                None => s.kind.as_str().to_string(),
            };
            format!("{rel}:{}  {kind}  {}", s.line, s.signature)
        })
        .collect();
    if total > cap {
        lines.push(format!(
            "(+{} more matches; pass a narrower path or a more specific name)",
            total - cap
        ));
    }
    lines.join("\n")
}

pub(super) fn symbol_references(
    base: &Path,
    query: &str,
    refs: &[minus_tools::symbols::Reference],
    limit: usize,
    suggestions: &[String],
) -> String {
    if refs.is_empty() {
        return if suggestions.is_empty() {
            format!("No references to '{query}'.")
        } else {
            format!("No references to '{query}'. Closest: {}", suggestions.join(", "))
        };
    }
    let cap = limit.clamp(1, 50);
    let total = refs.len();
    let mut lines: Vec<String> = refs
        .iter()
        .take(cap)
        .map(|r| {
            let rel = rel_display(&r.file, base);
            let kind = if r.is_definition { "def" } else { "ref" };
            format!("{rel}:{}  {kind}  {}", r.line, r.text)
        })
        .collect();
    if total > cap {
        lines.push(format!(
            "(+{} more references; pass a narrower path to limit results)",
            total - cap
        ));
    }
    lines.join("\n")
}

pub(super) fn project(found: &Value) -> String {
    if found["ok"] != true {
        return format!("Error: {}", text(found, "error"));
    }
    let root = text(found, "root");
    let words = |key: &str| found[key].as_array().into_iter().flatten().filter_map(Value::as_str).collect::<Vec<_>>();
    let manifests: Vec<&str> = words("manifests").into_iter().map(|m| m.strip_prefix(root).unwrap_or(m).trim_start_matches(['\\', '/'])).collect();
    let extensions: Vec<String> = found["extensions"].as_array().into_iter().flatten().map(|e| format!("{} {}", text(e, "ext"), e["count"])).collect();
    let more = |key: &str| if found[key] == true { " (list cut short)" } else { "" };
    let mut out = format!(
        "{root}\nStack: {}\nFiles: {}{}, {} skipped by .gitignore\nFile types: {}\nTop folders: {}\nManifests: {}{}",
        words("tech_stack").join(", "),
        found["total_files_scanned"],
        more("truncated"),
        found["skipped_by_gitignore"],
        extensions.join(", "),
        words("top_directories").join(", "),
        manifests.join(", "),
        more("manifests_truncated"),
    );
    if out.chars().count() > 10_000 {
        out = truncate_utf8_chars(&out, 10_000);
    }
    out
}

const SESSION_BUDGET: usize = 10_000;
const SESSION_TOOL_CHARS: usize = 300;
const SESSION_TEXT_CHARS: usize = 4_000;

/// Geçmiş sohbetin en yeni iletileri. Araç çıktıları kısaltılır; yoksa tek bir dosya okuması bütün yeri
/// doldurup konuşmayı dışarıda bırakırdı. `skip`, sondan kaç iletinin geçileceğidir.
pub(super) fn session(id: &str, messages: &[Value], skip: usize, older_exist: bool) -> String {
    let clip = |s: &str, max: usize| {
        let s = s.trim();
        let extra = s.chars().count().saturating_sub(max);
        if extra == 0 { s.to_string() } else { format!("{} … (+{extra} characters)", s.chars().take(max).collect::<String>()) }
    };
    let end = messages.len().saturating_sub(skip);
    let (mut shown, mut used) = (Vec::new(), 0);
    for m in messages[..end].iter().rev() {
        let role = text(m, "role");
        let body = match &m["content"] {
            Value::String(s) => s.clone(),
            Value::Array(parts) => parts.iter().filter_map(|p| p["text"].as_str()).collect::<Vec<_>>().join("\n"),
            _ => String::new(),
        };
        let mut block = format!("## {role}\n{}", clip(&body, if role == "tool" { SESSION_TOOL_CHARS } else { SESSION_TEXT_CHARS }));
        for call in m["tool_calls"].as_array().into_iter().flatten() {
            let f = &call["function"];
            block.push_str(&format!("\n→ {} {}", text(f, "name"), clip(f["arguments"].as_str().unwrap_or(""), SESSION_TOOL_CHARS)));
        }
        let size = block.chars().count();
        if !shown.is_empty() && used + size > SESSION_BUDGET {
            break;
        }
        used += size;
        shown.push(block);
    }
    if shown.is_empty() {
        return format!("Session {id}: no messages{}.", if skip > 0 { " before that point" } else { "" });
    }
    let count = shown.len();
    let more = if count < end || older_exist { format!("\nOlder messages: read_session(id=\"{id}\", skip={})", skip + count) } else { String::new() };
    shown.reverse();
    format!("Session {id}, {count} messages{more}\n{}", shown.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_list_is_cut_between_records() {
        let rows: Vec<Value> = (0..400).map(|i| json!({ "name": format!("ığdır-{i}.md"), "size": 10, "modified_ms": 1_798_793_585_798i64 })).collect();
        let out = notes(&rows);
        let (last, before) = out.rsplit_once('\n').map(|(a, b)| (b, a)).unwrap();
        assert!(before.lines().all(|l| l.starts_with("ığdır-") && l.ends_with(')')));
        assert!(last.starts_with("(+") && before.lines().count() > 150, "{last}");
        let pretty = serde_json::to_string_pretty(&rows[..50]).unwrap();
        assert!(notes(&rows[..50]).len() * 2 < pretty.len());
        assert_eq!(notes(&[]), "No notes.");
        assert_eq!([0, 1_798_793_585_798, 1_709_164_800_000].map(date_of), ["1970-01-01", "2027-01-01", "2024-02-29"]);
    }

    #[test]
    fn nothing_the_model_needs_is_lost() {
        let out = memories(&[json!({ "id": 7, "content": "Kahveyi şekersiz içer", "category": "tercih", "updated_at": "2027-01-01 08:53:03" })]);
        assert_eq!(out, "[id 7] Kahveyi şekersiz içer (tercih, 2027-01-01)");
        let edge = json!({ "id": 3, "subject": "Ali", "predicate": "oturur", "object": "İzmir", "status": "superseded", "valid_from": "2025-01-01T00:00:00Z", "valid_until": "2026-02-01T00:00:00Z", "confidence": 0.4 });
        assert_eq!(edges(&[edge]), "[id 3] Ali --oturur--> İzmir (2025-01-01 to 2026-02-01) [superseded] [confidence 0.40]");
        let hit = json!({ "doc_path": "a.pdf", "chunk_index": 2, "heading": "Giriş", "content": "metin", "score": 1.0 });
        assert_eq!(documents(&[hit]), "[a.pdf #2 · Giriş]\nmetin");
        let found = json!({ "matches": [{ "file": "a.rs", "line": 3, "text": "fn a()" }], "total_matches": 9, "note": "başka dil" });
        assert_eq!(code_matches(&found), "1 of 9 matches\n(başka dil)\na.rs:3: fn a()");
    }

    #[test]
    fn one_big_tool_output_does_not_hide_the_conversation() {
        let mut messages = Vec::new();
        for i in 0..30 {
            messages.push(json!({ "role": "user", "content": format!("soru {i}") }));
            messages.push(json!({ "role": "assistant", "content": null, "tool_calls": [{ "id": "c", "function": { "name": "read_file", "arguments": "{\"path\":\"a.rs\"}" } }] }));
            messages.push(json!({ "role": "tool", "content": "satır\n".repeat(3000) }));
            messages.push(json!({ "role": "assistant", "content": "ş".repeat(200) }));
        }
        let first = session("s", &messages, 0, false);
        assert!(first.contains("soru 29") && first.contains("→ read_file") && first.contains("characters)"));
        assert!(first.chars().count() < SESSION_BUDGET + 200);
        // Önerilen çağrılarla bütün sorulara, yinelemeden ve atlamadan ulaşılır.
        let (mut skip, mut asked) = (0, Vec::new());
        loop {
            let page = session("s", &messages, skip, false);
            asked.extend(page.lines().filter_map(|l| l.strip_prefix("soru ")?.parse::<usize>().ok()));
            match page.split("skip=").nth(1).and_then(|r| r.split(')').next()?.parse().ok()) {
                Some(next) => skip = next,
                None => break,
            }
        }
        asked.sort_unstable();
        assert_eq!(asked, (0..30).collect::<Vec<_>>());
    }
}

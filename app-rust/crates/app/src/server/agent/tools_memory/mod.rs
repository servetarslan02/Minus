mod recall;
mod facts;
mod note_tools;
mod chat_history;
mod plan_tool;
use recall::*;
use facts::*;
use note_tools::*;
use chat_history::*;
use plan_tool::*;
use minus_core::tool_names as tool;
use super::*;
use crate::memory::{remember_blocking, NewFact, Remembered};

pub(super) fn try_exec_memory_tool(state: &AppState, name: &str, args: &Value) -> Option<String> {
    let out = match name {
        tool::MEMORY_SEARCH | "memory_context" => return memory_search_tool(state, args),
        "memory_status" => return memory_status_tool(state, name),
        "memory_consolidate" => return memory_consolidate_tool(state, args),
        "memory_archive" => return memory_archive_tool(state),
        tool::MEMORY_ADD => return memory_add_tool(state, args),
        "memory_add_temp" => return memory_add_temp_tool(state, args),
        "memory_update" => return memory_update_tool(state, args),
        "memory_delete" => return memory_delete_tool(state, args),
        "memory_graph_add" => return memory_graph_add_tool(state, args),
        "memory_graph_query" => return memory_graph_query_tool(state, args),
        tool::READ_SKILL => return read_skill_tool(state, name, args),
        "notes_list" => return notes_list_tool(state),
        "note_read" => read_note_page(&state.paths.notes_dir, args),
        "note_write" => return note_write_tool(state, name, args),
        "note_delete" => return note_delete_tool(state, name, args),
        "note_search" => return note_search_tool(state, args),
        "session_search" => return session_search_tool(state, args),
        "list_sessions" => return list_sessions_tool(state, args),
        "read_session" => return read_session_tool(state, args),
        tool::MANAGE_TODOS => return manage_todos_tool(state, args),
        _ => return None,
    };
    Some(out)
}

/// `note_read`: uzun notu satır satır sayfalar, `version` verilirse önceki hâlini okur.
/// Model adımı yeniden listelemesin diye geçerli adımlar hatanın içinde verilir.
fn no_such_step(todos_path: &Path, id: &str) -> String {
    let items = todos::load_todos(todos_path);
    format!("Error: no step with id={id}. {}", if items.is_empty() { "The plan is empty.".to_string() } else { format!("Current steps:\n{}", todos::render_for_model(&items)) })
}

fn read_note_page(notes_dir: &Path, args: &Value) -> String {
    const PAGE_CHARS: usize = 32_000;
    let name = args.get("name").or_else(|| args.get("file")).and_then(|v| v.as_str()).unwrap_or("");
    let number = |key: &str| args.get(key).and_then(|v| v.as_u64().or_else(|| v.as_str()?.trim().parse().ok()));
    let back = number("version").unwrap_or(0) as usize;
    let text = if back > 0 { minus_memory::read_note_version(notes_dir, name, back) } else { read_note(notes_dir, name) };
    let text = match text {
        Ok(text) => text,
        Err(e) => {
            let mut out = format!("Error: {e}");
            if back == 0 && !minus_memory::note_versions(notes_dir, name).unwrap_or_default().is_empty() {
                out.push_str("\nA deleted copy is kept: call note_read with version=1.");
            }
            let close = minus_memory::similar_notes(notes_dir, name, 5);
            if !close.is_empty() {
                out.push_str(&format!("\nSimilar notes: {}", close.join(", ")));
            }
            return out;
        }
    };
    let total = text.lines().count();
    let start = number("start_line").unwrap_or(1).max(1) as usize;
    if start == 1 && text.chars().count() <= PAGE_CHARS {
        return text;
    }
    if start > total {
        return format!("Error: the note has {total} lines.");
    }
    let (mut page, mut last, mut room) = (String::new(), start - 1, PAGE_CHARS);
    for line in text.lines().skip(start - 1) {
        let length = line.chars().count() + 1;
        if length > room && last >= start {
            break;
        }
        page.extend(line.chars().take(room));
        page.push('\n');
        room = room.saturating_sub(length);
        last += 1;
    }
    // Başlık biçimi, çıktıyı bağlama sığdıran `fit_tool_output` ile ortaktır.
    let more = if last < total { format!("\n[DEVAMI VAR: kalan için start_line={} ver.]", last + 1) } else { String::new() };
    format!("[Satır {start}..{last} / Toplam {total}]\n{}{more}", page.trim_end_matches('\n'))
}

#[cfg(test)]
mod note_tests {
    use super::super::tests::make_test_state;
    use super::*;

    #[test]
    fn long_notes_can_be_read_to_the_end_and_back_in_time() {
        let (state, dir) = make_test_state("note_pages");
        let run = |tool: &str, args: Value| try_exec_memory_tool(&state, tool, &args).unwrap();
        let body: String = (1..=3000).map(|i| format!("satır {i} ölçüm değeri\n")).collect();
        run("note_write", json!({"name": "uzun", "content": body}));
        let (mut next, mut read) = (1, String::new());
        for _ in 0..50 {
            let page = minus_agent::tool_output::fit_tool_output("note_read", "c1", &run("note_read", json!({"name": "uzun", "start_line": next})), 10_000).0;
            let (head, rest) = page.split_once('\n').unwrap();
            assert!(head.starts_with(&format!("[Satır {next}..")), "{head}");
            read.push_str(rest.split("\n[DEVAMI VAR").next().unwrap());
            read.push('\n');
            match page.rsplit_once("start_line=") {
                Some((_, n)) => next = n.split(|c: char| !c.is_ascii_digit()).next().unwrap().parse().unwrap(),
                None => break,
            }
        }
        assert!(read == body, "sayfalar birleşince not eksiksiz olmalı");

        let said = run("note_write", json!({"name": "uzun", "content": "kısa"}));
        assert!(said.contains("version=1"), "{said}");
        assert!(run("note_read", json!({"name": "uzun", "version": 1})).contains("satır 1 "));
        assert!(run("note_write", json!({"name": "uzun"})).starts_with("Error"), "içeriksiz çağrı notu silmemeli");
        assert_eq!(run("note_read", json!({"name": "uzun"})), "kısa");
        assert!(run("note_delete", json!({"name": "uzn"})).contains("uzun"), "yanlış adda doğrusu söylenir");
        assert!(run("note_delete", json!({"name": "uzun"})).starts_with("Note deleted"));
        assert_eq!(run("note_read", json!({"name": "uzun", "version": 1})), "kısa");
        run("note_write", json!({"name": "uzun", "content": "kısa"}));
        let missing = run("note_read", json!({"name": "uzn"}));
        assert!(missing.starts_with("Error") && missing.contains("uzun.md"), "{missing}");
        let _ = fs::remove_dir_all(dir);
    }
}

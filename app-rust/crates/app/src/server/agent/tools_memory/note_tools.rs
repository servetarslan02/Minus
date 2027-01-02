//! Not araçları.

use super::*;

pub(super) fn notes_list_tool(state: &AppState) -> Option<String> {
    Some({
        let notes = list_notes(&state.paths.notes_dir);
        short_results::notes(&notes)
    })
}

pub(super) fn note_write_tool(state: &AppState, _name: &str, args: &Value) -> Option<String> {
    Some({
        let ad = args.get("name").or_else(|| args.get("file")).and_then(|v| v.as_str()).unwrap_or("");
        // Eksik içerik boş metin sayılmaz; notu sıfırlardı.
        let Some(icerik) = args.get("content").and_then(|v| v.as_str()) else {
            return Some("Error: content is missing, the note was not changed.".to_string());
        };
        let replaces = read_note(&state.paths.notes_dir, ad).is_ok_and(|old| old != icerik);
        match save_note(&state.paths.notes_dir, ad, icerik) {
            Ok(saved) => {
                let undo = if replaces { format!("\nThe previous text is kept: note_read(name=\"{saved}\", version=1) returns it.") } else { String::new() };
                format!("Note saved: {}{undo}", state.paths.notes_dir.join(saved).display())
            }
            Err(e) => format!("Error: {e}"),
        }
    })
}

pub(super) fn note_delete_tool(state: &AppState, _name: &str, args: &Value) -> Option<String> {
    Some({
        let name = args.get("name").or_else(|| args.get("file")).and_then(|v| v.as_str()).unwrap_or("").trim();
        match minus_memory::delete_note(&state.paths.notes_dir, name) {
            Ok(true) => format!("Note deleted: {name}. Its last text is kept: note_read(name=\"{name}\", version=1) returns it."),
            Ok(false) => match minus_memory::similar_notes(&state.paths.notes_dir, name, 5) {
                close if close.is_empty() => format!("Error: there is no note named {name}."),
                close => format!("Error: there is no note named {name}. Similar notes: {}", close.join(", ")),
            },
            Err(e) => format!("Error: {e}"),
        }
    })
}

pub(super) fn note_search_tool(state: &AppState, args: &Value) -> Option<String> {
    Some({
        let q = args.get("query").and_then(|v| v.as_str()).unwrap_or("");
        let raw_lim = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(10);
        let hits = if raw_lim == 0 {
            Vec::new()
        } else {
            search_notes(&state.paths.notes_dir, q, raw_lim.clamp(1, 50) as usize)
        };
        short_results::note_hits(&hits)
    })
}

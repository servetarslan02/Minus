//! Yapılacaklar listesi ve beceri okuma araçları.

use super::*;
use std::path::Path;

pub(super) fn read_skill_tool(state: &AppState, _name: &str, args: &Value) -> Option<String> {
    Some({
        let arg = |key: &str| args.get(key).and_then(|v| v.as_str()).unwrap_or("").trim();
        minus_memory::read_skill(&state.paths.skills_dir, arg("name"), arg("file"), 16_000).unwrap_or_else(|e| format!("Error: {e}"))
    })
}

pub(super) fn manage_todos_tool(state: &AppState, args: &Value) -> Option<String> {
    Some({
        let islem = args
            .get("action")
            .and_then(|v| v.as_str())
            .unwrap_or("list")
            .trim()
            .to_ascii_lowercase();
        let todos_path = session_todos_path(
            state,
            args.get("_session_id").and_then(|v| v.as_str()),
        );
        match islem.as_str() {
            "add" => {
                add_step(&todos_path, args)
            }
            "batch_create" => {
                create_plan(&todos_path, args)
            }
            "update" => {
                update_step(&todos_path, args)
            }
            "delete" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("").trim();
                if id.is_empty() {
                    return Some("Hata: id gerekli".to_string());
                }
                match todos::delete_todo(&todos_path, id) {
                    Ok(true) => format!("Görev silindi: {id} (kalan: {})", todos::load_todos(&todos_path).len()),
                    Ok(false) => no_such_step(&todos_path, id),
                    Err(e) => format!("Error: {e}"),
                }
            }
            "clear" => {
                clear_steps(&todos_path, args)
            }
            "list" => {
                let items = todos::load_todos(&todos_path);
                if items.is_empty() { "Plan boş.".to_string() } else { todos::render_for_model(&items) }
            }
            other => format!("Hata: geçersiz action '{other}' (list, add, batch_create, update, delete, clear)."),
        }
    })
}

fn add_step(todos_path: &Path, args: &Value) -> String {
    let aciklama = args
        .get("title")
        .or_else(|| args.get("description"))
        .or_else(|| args.get("text"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    if aciklama.is_empty() {
        return "Error: title/description is required".to_string();
    }
    let deps: Vec<String> = args
        .get("depends_on")
        .and_then(|v| v.as_array())
        .map(|arr| arr.iter().filter_map(|x| x.as_str().map(String::from)).collect())
        .unwrap_or_default();
    let add_res = if deps.is_empty() {
        todos::add_todo(todos_path, aciklama)
    } else {
        todos::add_todo_with_deps(todos_path, aciklama, &deps)
    };
    match add_res {
        Ok(item) => format!("Görev eklendi: {}", todos::render_for_model(&[item])),
        Err(e) => format!("Error: {e}"),
    }
}

fn create_plan(todos_path: &Path, args: &Value) -> String {
    let replace = args.get("replace").and_then(|v| v.as_bool()).unwrap_or(false);
    let list_val = args.get("tasks").or_else(|| args.get("todos")).or_else(|| args.get("items")).and_then(|v| v.as_array());
    let mut entries: Vec<(String, String)> = Vec::new();
    if let Some(arr) = list_val {
        for it in arr {
            if let Some(s) = it.as_str() {
                entries.push((s.to_string(), "bekliyor".to_string()));
            } else if let Some(obj) = it.as_object() {
                let desc = obj.get("title").or_else(|| obj.get("description")).or_else(|| obj.get("text")).and_then(|v| v.as_str()).unwrap_or("");
                let st = obj.get("status").and_then(|v| v.as_str()).unwrap_or("bekliyor");
                entries.push((desc.to_string(), st.to_string()));
            }
        }
    }
    if entries.is_empty() {
        return "Hata: tasks listesi boş".to_string();
    }
    if todos::just_finished(todos_path, &entries) {
        return "This plan was finished a moment ago and its results are above. No new plan was created. Write your final answer now; if the user has asked for the work again since, just do it without a plan.".to_string();
    }
    match todos::create_todos_batch(todos_path, &entries, replace) {
        Ok(items) => todos::render_for_model(&items),
        Err(e) => format!("Error: {e}"),
    }
}

fn update_step(todos_path: &Path, args: &Value) -> String {
    let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("").trim();
    let durum = args.get("status").and_then(|v| v.as_str()).unwrap_or("").trim();
    if id.is_empty() || durum.is_empty() {
        return "Hata: id ve status gerekli".to_string();
    }
    let err_msg = args.get("error").and_then(|v| v.as_str());
    match todos::update_todo_status_with_error(todos_path, id, durum, err_msg) {
        Ok(true) => {
            let items = todos::load_todos(todos_path);
            let open: Vec<Value> = items
                .into_iter()
                .filter(|it| it.get("durum").and_then(|v| v.as_str()) != Some("bitti"))
                .collect();
            if open.is_empty() {
                format!("Step {id} updated. The whole plan is finished. Do not start it again; write your final answer to the user now.")
            } else {
                format!("Görev güncellendi: {id}. Kalan adımlar:\n{}", todos::render_for_model(&open))
            }
        }
        Ok(false) => no_such_step(todos_path, id),
        Err(e) => format!("Error: {e}"),
    }
}

fn clear_steps(todos_path: &Path, args: &Value) -> String {
    let clear_all = args
        .get("all")
        .and_then(|v| v.as_bool());
    let only_done = if clear_all == Some(true) {
        false
    } else {
        args.get("only_done")
            .or_else(|| args.get("only_completed"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
    };
    match todos::clear_todos(todos_path, only_done) {
        Ok(n) => {
            let rem = todos::load_todos(todos_path).len();
            if rem > 0 && only_done {
                format!("{n} tamamlanan görev temizlendi (kalan bekleyen: {rem}). Tümünü temizlemek için only_done=false kullan.")
            } else {
                format!("{n} görev temizlendi (kalan: {rem}).")
            }
        }
        Err(e) => format!("Error: {e}"),
    }
}

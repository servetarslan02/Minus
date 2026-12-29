    use serde_json::{json, Value};
    use std::fs;
    use std::path::Path;
    use std::sync::Mutex;

    static TODO_LOCK: Mutex<()> = Mutex::new(());

    pub fn load_todos(path: &Path) -> Vec<Value> {
        fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
            .and_then(|v| v.as_array().cloned())
            .unwrap_or_default()
    }

    pub fn save_todos(path: &Path, items: &[Value]) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let content = serde_json::to_string_pretty(&Value::Array(items.to_vec()))
            .map_err(|e| e.to_string())?;
        let tmp = path.with_extension(format!(
            "json.tmp.{}.{}",
            std::process::id(),
            minus_core::now_ms()
        ));
        fs::write(&tmp, &content).map_err(|e| e.to_string())?;
        if fs::rename(&tmp, path).is_err() {
            let _ = fs::remove_file(&tmp);
            fs::write(path, content).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    pub fn add_todo(path: &Path, aciklama: &str) -> Result<Value, String> {
        let _guard = TODO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut items = load_todos(path);
        let max_num = items
            .iter()
            .filter_map(|it| it.get("id").and_then(|v| v.as_str()))
            .filter_map(|s| s.strip_prefix("todo_"))
            .filter_map(|n| n.parse::<usize>().ok())
            .max()
            .unwrap_or(items.len());
        let next_num = max_num + 1;
        let item = json!({
            "id": format!("todo_{next_num}"),
            "aciklama": aciklama,
            "durum": "bekliyor"
        });
        items.push(item.clone());
        save_todos(path, &items)?;
        Ok(item)
    }

    pub fn normalize_status(durum: &str) -> String {
        match durum.trim().to_ascii_lowercase().as_str() {
            "bitti" | "completed" | "done" | "tamamlandi" | "tamamlandı" => "bitti".to_string(),
            "devam" | "in_progress" | "in-progress" | "running" | "aktif" => "devam".to_string(),
            "bekliyor" | "pending" | "todo" | "acik" | "açık" => "bekliyor".to_string(),
            _ => "bekliyor".to_string(),
        }
    }

    pub fn update_todo_status(path: &Path, id: &str, durum: &str) -> Result<bool, String> {
        let _guard = TODO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut items = load_todos(path);
        let norm = normalize_status(durum);
        let mut found = false;
        for item in &mut items {
            if item.get("id").and_then(|v| v.as_str()) == Some(id) {
                if let Some(obj) = item.as_object_mut() {
                    obj.insert("durum".to_string(), json!(norm));
                    found = true;
                }
            }
        }
        if found {
            save_todos(path, &items)?;
        }
        Ok(found)
    }

    pub fn delete_todo(path: &Path, id: &str) -> Result<bool, String> {
        let _guard = TODO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut items = load_todos(path);
        let before = items.len();
        items.retain(|it| it.get("id").and_then(|v| v.as_str()) != Some(id));
        if items.len() != before {
            save_todos(path, &items)?;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    pub fn clear_todos(path: &Path, only_completed: bool) -> Result<usize, String> {
        let _guard = TODO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut items = load_todos(path);
        let before = items.len();
        if only_completed {
            items.retain(|it| {
                let st = it.get("durum").and_then(|v| v.as_str()).unwrap_or("");
                normalize_status(st) != "bitti"
            });
        } else {
            items.clear();
        }
        let removed = before.saturating_sub(items.len());
        if removed > 0 {
            save_todos(path, &items)?;
        }
        Ok(removed)
    }

    pub fn create_todos_batch(path: &Path, entries: &[(String, String)], replace: bool) -> Result<Vec<Value>, String> {
        let _guard = TODO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut items = if replace { Vec::new() } else { load_todos(path) };
        let mut next_num = items
            .iter()
            .filter_map(|it| it.get("id").and_then(|v| v.as_str()))
            .filter_map(|s| s.strip_prefix("todo_"))
            .filter_map(|n| n.parse::<usize>().ok())
            .max()
            .unwrap_or(items.len());
        for (aciklama, durum) in entries {
            let text = aciklama.trim();
            if text.is_empty() {
                continue;
            }
            next_num += 1;
            items.push(json!({
                "id": format!("todo_{next_num}"),
                "aciklama": text,
                "durum": normalize_status(durum)
            }));
        }
        save_todos(path, &items)?;
        Ok(items)
    }

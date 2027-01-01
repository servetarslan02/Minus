    use serde_json::{json, Value};
    use std::fs;
    use std::path::Path;
    use std::sync::Mutex;

    static TODO_LOCK: Mutex<()> = Mutex::new(());

    pub fn load_todos_checked(path: &Path) -> Result<Vec<Value>, String> {
        let raw = match fs::read_to_string(path) {
            Ok(s) => s,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(format!("todos dosyası okunamadı ({}): {e}", path.display())),
        };
        let clean = raw.strip_prefix('\u{FEFF}').unwrap_or(&raw);
        let problem = match serde_json::from_str::<Value>(clean) {
            Ok(Value::Array(items)) => return Ok(items),
            Ok(_) => "JSON dizisi değil".to_string(),
            Err(e) => e.to_string(),
        };
        Err(format!("todos dosyası bozuk (yedek: {}): {problem}", back_up_corrupt(path, &raw).display()))
    }

    /// Bozuk dosyayı bir kez yedekler. Liste her turda birkaç kez okunur; her okumada yeni kopya birikmesin.
    fn back_up_corrupt(path: &Path, raw: &str) -> std::path::PathBuf {
        let prefix = format!("{}.json.corrupt.", path.file_stem().unwrap_or_default().to_string_lossy());
        let earlier = path.parent().and_then(|dir| fs::read_dir(dir).ok()).and_then(|entries| {
            entries
                .flatten()
                .filter(|e| e.file_name().to_string_lossy().starts_with(&prefix))
                .map(|e| e.path())
                .find(|p| fs::read_to_string(p).is_ok_and(|old| old == raw))
        });
        earlier.unwrap_or_else(|| {
            let bak = path.with_extension(format!("json.corrupt.{}", minus_core::now_ms()));
            let _ = fs::copy(path, &bak);
            bak
        })
    }

    pub fn load_todos(path: &Path) -> Vec<Value> {
        load_todos_checked(path).unwrap_or_default()
    }

    pub fn save_todos(path: &Path, items: &[Value]) -> Result<(), String> {
        let content = serde_json::to_string_pretty(&Value::Array(items.to_vec()))
            .map_err(|e| e.to_string())?;
        minus_core::write_atomic(path, content.as_bytes()).map_err(|e| e.to_string())
    }

    pub fn add_todo(path: &Path, aciklama: &str) -> Result<Value, String> {
        let _guard = TODO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut items = load_todos_checked(path)?;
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
        match minus_memory::normalize_tr_lower(durum.trim()).as_str() {
            "bitti" | "completed" | "done" | "tamamlandi" => "bitti".to_string(),
            "devam" | "in_progress" | "in-progress" | "running" | "aktif" => "devam".to_string(),
            "hatali" | "failed" | "error" | "basarisiz" | "hata" => "hatali".to_string(),
            "bekliyor" | "pending" | "todo" | "acik" | "açik" => "bekliyor".to_string(),
            _ => "bekliyor".to_string(),
        }
    }

    /// Modele gösterilen durum adı; dosyada ve arayüzde saklanan değer değişmez.
    fn model_status(stored: &str) -> &'static str {
        match stored {
            "bitti" => "done",
            "devam" => "in_progress",
            "hatali" => "failed",
            _ => "pending",
        }
    }

    /// Görevleri modelin gördüğü kısa biçimde yazar: `[todo_1] (in_progress) metin`.
    pub fn render_for_model(items: &[Value]) -> String {
        let field = |it: &Value, k: &str| it.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
        items
            .iter()
            .map(|it| format!("[{}] ({}) {}", field(it, "id"), model_status(&field(it, "durum")), field(it, "aciklama")))
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Bağımlılık grafında (`depends_on`) döngü (`A -> B -> A` veya `A -> A`) olup olmadığını 3-renkli DFS ile denetler.
    pub fn has_dependency_cycle(items: &[Value]) -> bool {
        use std::collections::HashMap;
        let mut adj: HashMap<&str, Vec<&str>> = HashMap::new();
        for it in items {
            if let Some(id) = it.get("id").and_then(|v| v.as_str()) {
                let deps: Vec<&str> = it
                    .get("depends_on")
                    .and_then(|v| v.as_array())
                    .map(|arr| arr.iter().filter_map(|x| x.as_str()).collect())
                    .unwrap_or_default();
                adj.insert(id, deps);
            }
        }
        // 0 = unvisited, 1 = visiting, 2 = done
        let mut color: HashMap<&str, u8> = HashMap::new();
        fn dfs<'a>(
            node: &'a str,
            adj: &HashMap<&'a str, Vec<&'a str>>,
            color: &mut HashMap<&'a str, u8>,
        ) -> bool {
            color.insert(node, 1);
            if let Some(deps) = adj.get(node) {
                for &dep in deps {
                    match color.get(dep).copied().unwrap_or(0) {
                        1 => return true,
                        0
                            if dfs(dep, adj, color) => {
                                return true;
                            }
                        _ => {}
                    }
                }
            }
            color.insert(node, 2);
            false
        }
        for &id in adj.keys() {
            if color.get(id).copied().unwrap_or(0) == 0 && dfs(id, &adj, &mut color) {
                return true;
            }
        }
        false
    }

    pub fn add_todo_with_deps(
        path: &Path,
        aciklama: &str,
        depends_on: &[String],
    ) -> Result<Value, String> {
        let _guard = TODO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut items = load_todos_checked(path)?;
        let max_num = items
            .iter()
            .filter_map(|it| it.get("id").and_then(|v| v.as_str()))
            .filter_map(|s| s.strip_prefix("todo_"))
            .filter_map(|n| n.parse::<usize>().ok())
            .max()
            .unwrap_or(items.len());
        let next_id = format!("todo_{}", max_num + 1);
        let clean_deps: Vec<String> = depends_on
            .iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        if clean_deps.iter().any(|d| d == &next_id) {
            return Err("Döngüsel bağımlılık: adım kendisine bağlanamaz.".to_string());
        }
        let mut item = json!({
            "id": next_id,
            "aciklama": aciklama,
            "durum": "bekliyor"
        });
        if !clean_deps.is_empty() {
            item["depends_on"] = json!(clean_deps);
        }
        items.push(item.clone());
        if has_dependency_cycle(&items) {
            return Err("Döngüsel bağımlılık (cycle) tespit edildi; adım eklenmedi.".to_string());
        }
        save_todos(path, &items)?;
        Ok(item)
    }

    /// Süren adım yoksa sıradaki kilitsiz adımı başlatır; model bunun için ayrıca çağrı yapmaz.
    fn start_next(items: &mut [Value]) {
        if items.iter().any(|it| it["durum"] == "devam" || it["durum"] == "hatali") {
            return;
        }
        let done: Vec<Value> = items.iter().filter(|it| it["durum"] == "bitti").map(|it| it["id"].clone()).collect();
        // Silinen adım artık beklenemez.
        let known: Vec<Value> = items.iter().map(|it| it["id"].clone()).collect();
        let unlocked = |it: &Value| it["depends_on"].as_array().is_none_or(|deps| deps.iter().all(|d| done.contains(d) || !known.contains(d)));
        if let Some(next) = items.iter_mut().find(|it| it["durum"] == "bekliyor" && unlocked(it)) {
            next["durum"] = json!("devam");
        }
    }

    pub fn update_todo_status_with_error(
        path: &Path,
        id: &str,
        durum: &str,
        error_msg: Option<&str>,
    ) -> Result<bool, String> {
        let _guard = TODO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut items = load_todos_checked(path)?;
        let norm = normalize_status(durum);
        let mut found = false;
        for item in &mut items {
            if item.get("id").and_then(|v| v.as_str()) == Some(id)
                && let Some(obj) = item.as_object_mut()
            {
                obj.insert("durum".to_string(), json!(norm));
                if norm == "hatali" {
                    if let Some(em) = error_msg.map(str::trim).filter(|s| !s.is_empty()) {
                        obj.insert("error".to_string(), json!(em));
                    }
                } else {
                    obj.remove("error");
                }
                found = true;
            }
        }
        if found {
            if norm == "bitti" {
                start_next(&mut items);
            }
            save_todos(path, &items)?;
        }
        Ok(found)
    }

    pub fn update_todo_status(path: &Path, id: &str, durum: &str) -> Result<bool, String> {
        update_todo_status_with_error(path, id, durum, None)
    }

    pub fn delete_todo(path: &Path, id: &str) -> Result<bool, String> {
        let _guard = TODO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut items = load_todos_checked(path)?;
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
        let mut items = load_todos_checked(path)?;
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

    /// Aynı adımlardan oluşan plan son bir dakikada tamamlandı mı? Model biten işi baştan alırsa bununla durdurulur.
    pub fn just_finished(path: &Path, entries: &[(String, String)]) -> bool {
        let recent = std::fs::metadata(path)
            .and_then(|m| m.modified())
            .is_ok_and(|t| t.elapsed().is_ok_and(|age| age < std::time::Duration::from_secs(60)));
        let items = if recent { load_todos(path) } else { Vec::new() };
        items.len() == entries.len()
            && !items.is_empty()
            && items.iter().zip(entries).all(|(item, (text, _))| item["durum"] == "bitti" && item["aciklama"] == text.trim())
    }

    pub fn create_todos_batch(path: &Path, entries: &[(String, String)], replace: bool) -> Result<Vec<Value>, String> {
        let _guard = TODO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut items = if replace { Vec::new() } else { load_todos_checked(path)? };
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
        start_next(&mut items);
        save_todos(path, &items)?;
        Ok(items)
    }

    /// `[AKTİF AJAN PLANI]` bağlam bloğunu bağımlılık kilidi ve dinamik yeniden planlama (`hatali`) ile üretir.
    pub fn format_plan_context(items: &[Value]) -> String {
        if items.is_empty() {
            return String::new();
        }
        let done_ids: std::collections::HashSet<&str> = items
            .iter()
            .filter(|it| it.get("durum").and_then(|v| v.as_str()) == Some("bitti"))
            .filter_map(|it| it.get("id").and_then(|v| v.as_str()))
            .collect();
        let known_ids: std::collections::HashSet<&str> = items.iter().filter_map(|it| it.get("id").and_then(|v| v.as_str())).collect();
        let has_open = items
            .iter()
            .any(|it| it.get("durum").and_then(|v| v.as_str()).unwrap_or("") != "bitti");
        if !has_open {
            return String::new();
        }
        let mut has_failed = false;
        // Uzun planda ilk 20 değil, sıradaki 20 adım gösterilir; yoksa model yalnız bitenleri görürdü.
        const SHOWN: usize = 20;
        let first_open = items.iter().position(|it| it["durum"] != "bitti").unwrap_or(0);
        let start = first_open.saturating_sub(2).min(items.len().saturating_sub(SHOWN));
        let hidden_after = items.len().saturating_sub(start + SHOWN);
        let mut lines: Vec<String> = items
            .iter()
            .skip(start)
            .take(SHOWN)
            .map(|it| {
                let id = it.get("id").and_then(|v| v.as_str()).unwrap_or("?");
                let st = it.get("durum").and_then(|v| v.as_str()).unwrap_or("bekliyor");
                let desc = it.get("aciklama").and_then(|v| v.as_str()).unwrap_or("");
                if st == "hatali" {
                    has_failed = true;
                }
                let unmet: Vec<&str> = it
                    .get("depends_on")
                    .and_then(|v| v.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|x| x.as_str())
                            .filter(|dep| known_ids.contains(dep) && !done_ids.contains(dep))
                            .collect()
                    })
                    .unwrap_or_default();
                let mut suffix = String::new();
                if !unmet.is_empty() && st != "bitti" {
                    suffix.push_str(&format!(" (kilitli: {} bekleniyor)", unmet.join(", ")));
                }
                if let Some(err) = it.get("error").and_then(|v| v.as_str()).filter(|s| !s.trim().is_empty()) {
                    suffix.push_str(&format!(" [hata: {}]", err.trim()));
                }
                format!("- [{id}] ({}) {desc}{suffix}", model_status(st))
            })
            .collect();
        if start > 0 {
            lines.insert(0, format!("- (önceki {start} adım bitti)"));
        }
        if hidden_after > 0 {
            lines.push(format!("- (sonra {hidden_after} adım daha var)"));
        }
        let replan_note = if has_failed {
            "\n[YENİDEN PLANLA]: Başarısız (`failed`) adım tespit edildi. Kök nedeni analiz edip alternatif alt adımlar ekle veya hatalı adımı bölerek planı güncelle."
        } else {
            ""
        };
        format!(
            "[AKTİF AJAN PLANI]\n{}{replan_note}\nKURAL: Bir adımı tamamladığında hemen `manage_todos(action='update', id='...', status='done')` ile işaretle (başarısızsa `status='failed', error='...'`); sıradaki adım kendiliğinden başlar, bu çağrıyı sıradaki adımın ilk çağrısıyla aynı turda yap. Plan tamamen bittiyse veya geçersizse `manage_todos(action='clear')` çağır.",
            lines.join("\n")
        )
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn a_finished_plan_is_not_started_again() {
            let p = std::env::temp_dir().join(format!("minus_todos_biten_{}.json", std::process::id()));
            let plan = [("Başlat".to_string(), "bekliyor".to_string()), ("Durdur".to_string(), "bekliyor".to_string())];
            create_todos_batch(&p, &plan, true).unwrap();
            update_todo_status_with_error(&p, "todo_1", "done", None).unwrap();
            assert!(!just_finished(&p, &plan));
            assert_eq!(load_todos(&p)[1]["durum"], "devam", "sıradaki adım kendiliğinden başlar");
            update_todo_status_with_error(&p, "todo_2", "done", None).unwrap();
            assert!(just_finished(&p, &plan));
            assert!(!just_finished(&p, &plan[..1]));
            let _ = fs::remove_file(&p);
        }

        fn step(n: usize, status: &str) -> Value {
            json!({ "id": format!("todo_{n}"), "aciklama": format!("Adım {n}"), "durum": status })
        }

        #[test]
        fn a_long_plan_shows_the_steps_that_are_left() {
            let plan: Vec<Value> = (1..=50).map(|n| step(n, if n < 25 { "bitti" } else if n == 25 { "devam" } else { "bekliyor" })).collect();
            let ctx = format_plan_context(&plan);
            assert!(ctx.contains("[todo_25] (in_progress)") && ctx.contains("[todo_26]"), "{ctx}");
            assert!(ctx.contains("önceki 22 adım bitti") && ctx.contains("sonra 8 adım daha"), "{ctx}");
            let short = format_plan_context(&plan[20..30]);
            assert!(short.contains("[todo_21]") && !short.contains("önceki"), "{short}");
        }

        #[test]
        fn deleting_a_step_unlocks_the_ones_waiting_for_it() {
            let p = std::env::temp_dir().join(format!("minus_todos_silinen_{}.json", std::process::id()));
            let mut waiting = step(3, "bekliyor");
            waiting["depends_on"] = json!(["todo_2"]);
            save_todos(&p, &[step(1, "devam"), step(2, "bekliyor"), waiting]).unwrap();
            delete_todo(&p, "todo_2").unwrap();
            assert!(!format_plan_context(&load_todos(&p)).contains("kilitli"));
            update_todo_status(&p, "todo_1", "done").unwrap();
            assert_eq!(load_todos(&p)[1]["durum"], "devam");
            let _ = fs::remove_file(&p);
        }

        #[test]
        fn a_broken_file_is_backed_up_once() {
            let dir = std::env::temp_dir().join(format!("minus_todos_bozuk_{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            let p = dir.join("todos.json");
            let copies = || fs::read_dir(&dir).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().contains("corrupt")).count();
            for (round, broken) in ["[{\"id\": \"todo_1\"", "{}"].into_iter().enumerate() {
                fs::write(&p, broken).unwrap();
                for _ in 0..3 {
                    assert!(load_todos_checked(&p).is_err());
                    std::thread::sleep(std::time::Duration::from_millis(3));
                }
                assert_eq!(copies(), round + 1);
            }
            let _ = fs::remove_dir_all(&dir);
        }

        #[test]
        fn todos_dag_dependencies_cycle_guard_and_replan() {
            let dir = std::env::temp_dir().join(format!("minus_todos_dag_{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            let p = dir.join("todos.json");

            let t1 = add_todo_with_deps(&p, "Şemayı hazırla", &[]).unwrap();
            let t1_id = t1["id"].as_str().unwrap().to_string();
            let t2 = add_todo_with_deps(&p, "API ucunu yaz", std::slice::from_ref(&t1_id)).unwrap();
            let t2_id = t2["id"].as_str().unwrap().to_string();

            // Döngüsel bağımlılık tespiti (A -> B -> A)
            let cycle_items = vec![
                json!({ "id": "todo_1", "aciklama": "A", "durum": "bekliyor", "depends_on": ["todo_2"] }),
                json!({ "id": "todo_2", "aciklama": "B", "durum": "bekliyor", "depends_on": ["todo_1"] }),
            ];
            assert!(has_dependency_cycle(&cycle_items));

            // t1 bitmeden t2 kilitli görünmeli
            let items_before = load_todos(&p);
            let ctx_before = format_plan_context(&items_before);
            assert!(ctx_before.contains("kilitli: todo_1 bekleniyor"));
            assert!(!ctx_before.contains("[YENİDEN PLANLA]"));

            // t1 'failed' olduğunda [YENİDEN PLANLA] enjekte edilmeli
            assert!(update_todo_status_with_error(&p, &t1_id, "failed", Some("migration hatası")).unwrap());
            let items_failed = load_todos(&p);
            let ctx_failed = format_plan_context(&items_failed);
            assert!(ctx_failed.contains("(failed)"));
            assert!(ctx_failed.contains("migration hatası"));
            assert!(ctx_failed.contains("[YENİDEN PLANLA]"));

            // t1 tamamlanınca t2 kilidi açılmalı
            assert!(update_todo_status(&p, &t1_id, "done").unwrap());
            let items_after = load_todos(&p);
            let ctx_after = format_plan_context(&items_after);
            assert!(!ctx_after.contains("kilitli:"));
            assert!(!ctx_after.contains("[YENİDEN PLANLA]"));
            let _ = t2_id;

            let _ = fs::remove_dir_all(&dir);
        }
    }

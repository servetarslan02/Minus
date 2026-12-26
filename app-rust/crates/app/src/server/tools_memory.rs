use super::*;

pub(super) fn try_exec_memory_tool(state: &AppState, name: &str, args: &Value) -> Option<String> {
    let out = match name {
        "hafiza_ara" | "hafiza_baglam" => {
            let q = args.get("sorgu").or_else(|| args.get("query")).and_then(|v| v.as_str()).unwrap_or("");
            let cat = args.get("kategori").or_else(|| args.get("category")).and_then(|v| v.as_str()).unwrap_or("");
            let ws = args.get("workspace").and_then(|v| v.as_str()).unwrap_or("");
            let rows = list_memories_scoped(&state.paths.memory_db, q, cat, ws, 20);
            truncate_utf8_chars(&serde_json::to_string_pretty(&rows).unwrap_or_default(), 8000)
        }
        "hafiza_durum" => {
            let items = list_memories(&state.paths.memory_db, "", "", 500);
            format!("Aktif hafıza kaydı: {} (DB: {})", items.len(), state.paths.memory_db.display())
        }
        "hafiza_konsolide_et" => {
            let pruned = prune_old_memories(&state.paths.memory_db, 90, 0.35);
            format!("Hafıza konsolide edildi: {pruned} eski/düşük önem kayıt budandı.")
        }
        "hafiza_arsivle" => {
            match backup_memory_db(&state.paths.memory_db, &state.paths.data_dir.join("memory").join("backups")) {
                Ok(p) => format!("Hafıza yedeklendi: {p}"),
                Err(e) => format!("Hafıza yedekleme hatası: {e}"),
            }
        }
        "hafiza_ekle" => {
            let icerik = args.get("icerik").or_else(|| args.get("content")).and_then(|v| v.as_str()).unwrap_or("").trim();
            let cat = args.get("kategori").or_else(|| args.get("category")).and_then(|v| v.as_str()).unwrap_or("not");
            let ws = args.get("workspace").and_then(|v| v.as_str()).unwrap_or("");
            if icerik.is_empty() {
                return Some("Hata: icerik boş".to_string());
            }
            match add_memory_scoped(&state.paths.memory_db, icerik, cat, "", 0.7, ws) {
                Ok(id) => format!("Hafızaya eklendi (id={id}, kategori={cat})."),
                Err(e) => format!("Hafıza hatası: {e}"),
            }
        }
        "hafiza_guncelle" => {
            let Some(old_id) = args.get("id").and_then(|v| v.as_i64()) else {
                return Some("Hata: id gerekli".to_string());
            };
            let icerik = args.get("icerik").and_then(|v| v.as_str()).unwrap_or("").trim();
            if icerik.is_empty() {
                return Some("Hata: icerik boş".to_string());
            }
            let cat = args.get("kategori").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty());
            let imp = args.get("onem").and_then(|v| v.as_f64());
            match supersede_memory(&state.paths.memory_db, old_id, icerik, cat, imp) {
                Ok(new_id) => format!("Hafıza tahribatsız güncellendi: eski id={old_id} (superseded) -> yeni id={new_id}."),
                Err(e) => format!("Hafıza güncelleme hatası: {e}"),
            }
        }
        "hafiza_graf_ekle" => {
            let ozne = args.get("ozne").and_then(|v| v.as_str()).unwrap_or("").trim();
            let iliski = args.get("iliski").and_then(|v| v.as_str()).unwrap_or("").trim();
            let nesne = args.get("nesne").and_then(|v| v.as_str()).unwrap_or("").trim();
            let guven = args.get("guven").and_then(|v| v.as_f64()).unwrap_or(0.85);
            match upsert_memory_edge(&state.paths.memory_db, ozne, iliski, nesne, guven) {
                Ok((id, superseded)) => {
                    if superseded > 0 {
                        format!("Bilgi grafı güncellendi (id={id}): '{ozne} --[{iliski}]--> {nesne}' ({superseded} eski çelişen kayıt superseded yapıldı).")
                    } else {
                        format!("Bilgi grafına eklendi (id={id}): '{ozne} --[{iliski}]--> {nesne}'.")
                    }
                }
                Err(e) => format!("Bilgi grafı hatası: {e}"),
            }
        }
        "hafiza_graf_ara" => {
            let q = args.get("sorgu").or_else(|| args.get("query")).and_then(|v| v.as_str()).unwrap_or("");
            let hist = args.get("gecmis_dahil").and_then(|v| v.as_bool()).unwrap_or(false);
            let lim = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(10) as usize;
            let rows = query_memory_edges(&state.paths.memory_db, q, hist, lim);
            truncate_utf8_chars(&serde_json::to_string_pretty(&rows).unwrap_or_default(), 8000)
        }
        "beceri_oku" => {
            let ad = args.get("ad").and_then(|v| v.as_str()).unwrap_or("").trim();
            if ad.is_empty() {
                return Some("Hata: beceri adı ('ad') boş".to_string());
            }
            let Some(skill_dir) = safe_resolve_under(&state.paths.skills_dir, ad) else {
                return Some(format!("Hata: geçersiz beceri adı ({ad})"));
            };
            let dosya = args.get("dosya").and_then(|v| v.as_str()).unwrap_or("").trim();
            if !dosya.is_empty() {
                let Some(sub_path) = safe_resolve_under(&skill_dir, dosya) else {
                    return Some(format!("Hata: geçersiz alt dosya yolu ({dosya})"));
                };
                return match fs::read_to_string(&sub_path) {
                    Ok(txt) => Some(truncate_utf8_chars(&txt, 16000)),
                    Err(e) => Some(format!("Okuma hatası ({}): {e}", sub_path.display())),
                };
            }
            let skill_md = skill_dir.join("SKILL.md");
            let mut body = match fs::read_to_string(&skill_md) {
                Ok(txt) => truncate_utf8_chars(&txt, 16000),
                Err(e) => return Some(format!("Beceri okuma hatası ({ad}): {e}")),
            };
            let mut sub_files: Vec<String> = Vec::new();
            for sub in ["references", "scripts"] {
                let d = skill_dir.join(sub);
                if let Ok(entries) = fs::read_dir(&d) {
                    for e in entries.flatten() {
                        if e.path().is_file() {
                            sub_files.push(format!("{sub}/{}", e.file_name().to_string_lossy()));
                        }
                    }
                }
            }
            if !sub_files.is_empty() {
                sub_files.sort();
                body.push_str(&format!(
                    "\n\n[ALT DOSYALAR: {} — beceri_oku(ad, dosya) ile okuyabilirsin]",
                    sub_files.join(", ")
                ));
            }
            body
        }
        "not_listele" => {
            let notes = list_notes(&state.paths.notes_dir);
            truncate_utf8_chars(&serde_json::to_string_pretty(&notes).unwrap_or_default(), 8000)
        }
        "not_oku" => {
            let ad = args.get("ad").or_else(|| args.get("name")).and_then(|v| v.as_str()).unwrap_or("");
            match read_note(&state.paths.notes_dir, ad) {
                Ok(txt) => truncate_utf8_chars(&txt, 12000),
                Err(e) => format!("Not okuma hatası: {e}"),
            }
        }
        "not_yaz" => {
            let ad = args.get("ad").or_else(|| args.get("name")).and_then(|v| v.as_str()).unwrap_or("");
            let icerik = args.get("icerik").or_else(|| args.get("content")).and_then(|v| v.as_str()).unwrap_or("");
            match save_note(&state.paths.notes_dir, ad, icerik) {
                Ok(saved) => format!("Not kaydedildi: {saved}"),
                Err(e) => format!("Not yazma hatası: {e}"),
            }
        }
        "list_sessions" => {
            let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(15).clamp(1, 50) as i64;
            let mut rows = Vec::new();
            if let Ok(conn) = open_sqlite_ro(&state.paths.session_db) {
                if let Ok(mut stmt) = conn.prepare(
                    "SELECT id, created_at, title FROM sessions ORDER BY created_at DESC LIMIT ?1",
                ) {
                    if let Ok(mapped) = stmt.query_map(params![limit], |r| {
                        Ok(json!({
                            "id": r.get::<_, String>(0)?,
                            "created_at": r.get::<_, String>(1).unwrap_or_default(),
                            "title": r.get::<_, String>(2).unwrap_or_default(),
                        }))
                    }) {
                        for row in mapped.flatten() {
                            rows.push(row);
                        }
                    }
                }
            }
            truncate_utf8_chars(&serde_json::to_string_pretty(&rows).unwrap_or_default(), 8000)
        }
        "read_session" => {
            let mut sid = args.get("session_id").or_else(|| args.get("id")).and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
            if sid.is_empty() || sid == "-1" {
                if let Ok(conn) = open_sqlite_ro(&state.paths.session_db) {
                    if let Ok(latest) = conn.query_row(
                        "SELECT id FROM sessions ORDER BY created_at DESC LIMIT 1",
                        [],
                        |r| r.get::<_, String>(0),
                    ) {
                        sid = latest;
                    }
                }
            }
            if sid.is_empty() {
                return Some("Kayıtlı oturum bulunamadı.".to_string());
            }
            let msgs = load_recent_session_messages(&state.paths.session_db, &sid, 24);
            truncate_utf8_chars(&serde_json::to_string_pretty(&json!({ "session_id": sid, "messages": msgs })).unwrap_or_default(), 10000)
        }
        "todo_yonet" | "todo" => {
            let islem = args
                .get("islem")
                .or_else(|| args.get("action"))
                .and_then(|v| v.as_str())
                .unwrap_or("listele")
                .trim()
                .to_ascii_lowercase();
            let todos_path = session_todos_path(
                state,
                args.get("_session_id")
                    .or_else(|| args.get("session_id"))
                    .and_then(|v| v.as_str()),
            );
            match islem.as_str() {
                "ekle" | "olustur" | "add" => {
                    let aciklama = args
                        .get("aciklama")
                        .or_else(|| args.get("text"))
                        .or_else(|| args.get("description"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .trim();
                    if aciklama.is_empty() {
                        return Some("Hata: aciklama boş".to_string());
                    }
                    match todos::add_todo(&todos_path, aciklama) {
                        Ok(item) => format!("Görev eklendi: {item}"),
                        Err(e) => format!("Todo hatası: {e}"),
                    }
                }
                "toplu_olustur" | "create" | "set" => {
                    let replace = args.get("degistir").or_else(|| args.get("replace")).and_then(|v| v.as_bool()).unwrap_or(false);
                    let list_val = args.get("gorevler").or_else(|| args.get("todos")).and_then(|v| v.as_array());
                    let mut entries: Vec<(String, String)> = Vec::new();
                    if let Some(arr) = list_val {
                        for it in arr {
                            if let Some(s) = it.as_str() {
                                entries.push((s.to_string(), "bekliyor".to_string()));
                            } else if let Some(obj) = it.as_object() {
                                let desc = obj.get("aciklama").or_else(|| obj.get("description")).or_else(|| obj.get("text")).and_then(|v| v.as_str()).unwrap_or("");
                                let st = obj.get("durum").or_else(|| obj.get("status")).and_then(|v| v.as_str()).unwrap_or("bekliyor");
                                entries.push((desc.to_string(), st.to_string()));
                            }
                        }
                    }
                    if entries.is_empty() {
                        return Some("Hata: gorevler listesi boş".to_string());
                    }
                    match todos::create_todos_batch(&todos_path, &entries, replace) {
                        Ok(items) => truncate_utf8_chars(&serde_json::to_string_pretty(&items).unwrap_or_default(), 8000),
                        Err(e) => format!("Todo hatası: {e}"),
                    }
                }
                "guncelle" | "update" => {
                    let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("").trim();
                    let durum = args.get("durum").or_else(|| args.get("status")).and_then(|v| v.as_str()).unwrap_or("").trim();
                    if id.is_empty() || durum.is_empty() {
                        return Some("Hata: id ve durum gerekli".to_string());
                    }
                    match todos::update_todo_status(&todos_path, id, durum) {
                        Ok(true) => format!("Görev güncellendi: {id} -> {}", todos::normalize_status(durum)),
                        Ok(false) => format!("Görev bulunamadı: {id}"),
                        Err(e) => format!("Todo hatası: {e}"),
                    }
                }
                "sil" | "delete" => {
                    let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("").trim();
                    if id.is_empty() {
                        return Some("Hata: id gerekli".to_string());
                    }
                    match todos::delete_todo(&todos_path, id) {
                        Ok(true) => format!("Görev silindi: {id}"),
                        Ok(false) => format!("Görev bulunamadı: {id}"),
                        Err(e) => format!("Todo hatası: {e}"),
                    }
                }
                "temizle" | "clear" => {
                    let only_done = args.get("sadece_bitenler").and_then(|v| v.as_bool()).unwrap_or(true);
                    match todos::clear_todos(&todos_path, only_done) {
                        Ok(n) => format!("{n} görev temizlendi."),
                        Err(e) => format!("Todo hatası: {e}"),
                    }
                }
                _ => {
                    let items = todos::load_todos(&todos_path);
                    truncate_utf8_chars(&serde_json::to_string_pretty(&items).unwrap_or_default(), 8000)
                }
            }
        }
        "create_todos" => {
            let todos_path = session_todos_path(
                state,
                args.get("_session_id")
                    .or_else(|| args.get("session_id"))
                    .and_then(|v| v.as_str()),
            );
            let mut entries: Vec<(String, String)> = Vec::new();
            if let Some(arr) = args.get("todos").or_else(|| args.get("gorevler")).and_then(|v| v.as_array()) {
                for it in arr {
                    if let Some(s) = it.as_str() {
                        entries.push((s.to_string(), "bekliyor".to_string()));
                    } else if let Some(obj) = it.as_object() {
                        let desc = obj.get("description").or_else(|| obj.get("aciklama")).or_else(|| obj.get("text")).and_then(|v| v.as_str()).unwrap_or("");
                        let st = obj.get("status").or_else(|| obj.get("durum")).and_then(|v| v.as_str()).unwrap_or("bekliyor");
                        entries.push((desc.to_string(), st.to_string()));
                    }
                }
            }
            if entries.is_empty() {
                return Some("Hata: todos listesi boş".to_string());
            }
            match todos::create_todos_batch(&todos_path, &entries, true) {
                Ok(items) => truncate_utf8_chars(&serde_json::to_string_pretty(&items).unwrap_or_default(), 8000),
                Err(e) => format!("Todo hatası: {e}"),
            }
        }
        "update_todos" => {
            let todos_path = session_todos_path(
                state,
                args.get("_session_id")
                    .or_else(|| args.get("session_id"))
                    .and_then(|v| v.as_str()),
            );
            let mut updated = 0usize;
            if let Some(arr) = args.get("todos").or_else(|| args.get("updates")).and_then(|v| v.as_array()) {
                for it in arr {
                    let id = it.get("id").and_then(|v| v.as_str()).unwrap_or("").trim();
                    let st = it.get("status").or_else(|| it.get("durum")).and_then(|v| v.as_str()).unwrap_or("").trim();
                    if !id.is_empty() && !st.is_empty() {
                        if todos::update_todo_status(&todos_path, id, st).unwrap_or(false) {
                            updated += 1;
                        }
                    }
                }
            } else if let (Some(id), Some(st)) = (
                args.get("id").and_then(|v| v.as_str()),
                args.get("status").or_else(|| args.get("durum")).and_then(|v| v.as_str()),
            ) {
                if todos::update_todo_status(&todos_path, id, st).unwrap_or(false) {
                    updated += 1;
                }
            }
            let items = todos::load_todos(&todos_path);
            format!("{updated} görev güncellendi.\n{}", truncate_utf8_chars(&serde_json::to_string_pretty(&items).unwrap_or_default(), 6000))
        }
        "todo_listele" => {
            let todos_path = session_todos_path(
                state,
                args.get("_session_id")
                    .or_else(|| args.get("session_id"))
                    .and_then(|v| v.as_str()),
            );
            let items = todos::load_todos(&todos_path);
            truncate_utf8_chars(&serde_json::to_string_pretty(&items).unwrap_or_default(), 8000)
        }
        "todo_ekle" => {
            let todos_path = session_todos_path(
                state,
                args.get("_session_id")
                    .or_else(|| args.get("session_id"))
                    .and_then(|v| v.as_str()),
            );
            let aciklama = args.get("aciklama").or_else(|| args.get("text")).and_then(|v| v.as_str()).unwrap_or("").trim();
            if aciklama.is_empty() {
                return Some("Hata: aciklama boş".to_string());
            }
            match todos::add_todo(&todos_path, aciklama) {
                Ok(item) => format!("Görev eklendi: {}", item),
                Err(e) => format!("Todo hatası: {e}"),
            }
        }
        "todo_guncelle" => {
            let todos_path = session_todos_path(
                state,
                args.get("_session_id")
                    .or_else(|| args.get("session_id"))
                    .and_then(|v| v.as_str()),
            );
            let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("").trim();
            let durum = args.get("durum").or_else(|| args.get("status")).and_then(|v| v.as_str()).unwrap_or("").trim();
            if id.is_empty() || durum.is_empty() {
                return Some("Hata: id ve durum gerekli".to_string());
            }
            match todos::update_todo_status(&todos_path, id, durum) {
                Ok(true) => format!("Görev güncellendi: {id} -> {}", todos::normalize_status(durum)),
                Ok(false) => format!("Görev bulunamadı: {id}"),
                Err(e) => format!("Todo hatası: {e}"),
            }
        }
        "todo_sil" => {
            let todos_path = session_todos_path(
                state,
                args.get("_session_id")
                    .or_else(|| args.get("session_id"))
                    .and_then(|v| v.as_str()),
            );
            let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("").trim();
            if id.is_empty() {
                return Some("Hata: id gerekli".to_string());
            }
            match todos::delete_todo(&todos_path, id) {
                Ok(true) => format!("Görev silindi: {id}"),
                Ok(false) => format!("Görev bulunamadı: {id}"),
                Err(e) => format!("Todo hatası: {e}"),
            }
        }
        "todo_temizle" => {
            let todos_path = session_todos_path(
                state,
                args.get("_session_id")
                    .or_else(|| args.get("session_id"))
                    .and_then(|v| v.as_str()),
            );
            let only_done = args.get("sadece_bitenler").and_then(|v| v.as_bool()).unwrap_or(true);
            match todos::clear_todos(&todos_path, only_done) {
                Ok(n) => format!("{n} görev temizlendi."),
                Err(e) => format!("Todo hatası: {e}"),
            }
        }
        _ => return None,
    };
    Some(out)
}

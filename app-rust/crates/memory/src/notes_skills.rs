use crate::with_db_write;
use minus_core::safe_resolve_under;
use rusqlite::params;
use serde_json::{json, Value};
use std::{fs, path::Path};
pub fn list_skills(skills_dir: &Path) -> Vec<Value> {
    let mut skills = Vec::new();
    if let Ok(entries) = fs::read_dir(skills_dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() {
                let skill_md = p.join("SKILL.md");
                if skill_md.exists() {
                    let name = p
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("")
                        .to_string();
                    let content = fs::read_to_string(&skill_md).unwrap_or_default();
                    skills.push(json!({
                        "name": name,
                        "path": skill_md.to_string_lossy(),
                        "editable": true,
                        "content": content
                    }));
                }
            }
        }
    }
    skills
}

pub fn save_skill(skills_dir: &Path, name: &str, content: &str) -> Result<(), String> {
    let clean = name.trim();
    if clean.is_empty() {
        return Err("Geçersiz beceri adı".to_string());
    }
    let dir = safe_resolve_under(skills_dir, clean)
        .filter(|d| d != skills_dir)
        .ok_or_else(|| "Geçersiz beceri adı".to_string())?;
    fs::create_dir_all(&dir).map_err(|e| format!("Beceri klasörü oluşturulamadı: {e}"))?;
    fs::write(dir.join("SKILL.md"), content).map_err(|e| format!("Beceri kaydedilemedi: {e}"))?;
    Ok(())
}

pub fn delete_skill(skills_dir: &Path, name: &str) -> Result<bool, &'static str> {
    let clean = name.trim();
    if clean.is_empty() {
        return Err("Geçersiz beceri adı");
    }
    let dir = safe_resolve_under(skills_dir, clean)
        .filter(|d| d != skills_dir)
        .ok_or("Geçersiz beceri adı")?;
    if dir.is_dir() {
        fs::remove_dir_all(&dir).map_err(|_| "Beceri silinemedi")?;
        return Ok(true);
    }
    Ok(false)
}

pub fn list_notes(notes_dir: &Path) -> Vec<Value> {
    let mut notes = Vec::new();
    if let Ok(entries) = fs::read_dir(notes_dir) {
        for e in entries.flatten() {
            let p = e.path();
            if p.is_file() {
                let name = p
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("")
                    .to_string();
                let size = e.metadata().map(|m| m.len()).unwrap_or(0);
                notes.push(json!({ "name": name, "size": size }));
            }
        }
    }
    notes
}

pub fn read_note(notes_dir: &Path, name: &str) -> Result<String, &'static str> {
    let p = safe_resolve_under(notes_dir, name).ok_or("Geçersiz not")?;
    if p.is_file() {
        return Ok(fs::read_to_string(&p).unwrap_or_default());
    }
    let trimmed = name.trim();
    if !trimmed.ends_with(".md") && !trimmed.ends_with(".txt") {
        for ext in [".md", ".txt"] {
            if let Some(alt) = safe_resolve_under(notes_dir, &format!("{trimmed}{ext}")) {
                if alt.is_file() {
                    return Ok(fs::read_to_string(&alt).unwrap_or_default());
                }
            }
        }
    }
    Ok(String::new())
}

pub fn save_note(notes_dir: &Path, raw_name: &str, content: &str) -> Result<String, String> {
    let mut name = raw_name.trim().to_string();
    if name.is_empty() {
        return Err("Dosya adı gerekli".to_string());
    }
    if !name.ends_with(".md") && !name.ends_with(".txt") {
        name.push_str(".md");
    }
    let p = safe_resolve_under(notes_dir, &name).ok_or_else(|| "Geçersiz dosya adı".to_string())?;
    fs::create_dir_all(notes_dir).map_err(|e| format!("Not klasörü oluşturulamadı: {e}"))?;
    fs::write(&p, content).map_err(|e| format!("Not kaydedilemedi: {e}"))?;
    Ok(name)
}

/// `notlar/` klasöründeki `.md`/`.txt` dosyalarda Türkçe `İ/ı` duyarsız tam metin araması yapar.
pub fn search_notes(notes_dir: &Path, query: &str, limit: usize) -> Vec<Value> {
    if limit == 0 || !notes_dir.is_dir() {
        return Vec::new();
    }
    let tokens: Vec<String> = crate::normalize_tr_lower(query.trim())
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 2)
        .map(ToString::to_string)
        .collect();
    if tokens.is_empty() {
        return Vec::new();
    }
    let mut hits: Vec<(f64, Value)> = Vec::new();
    if let Ok(entries) = fs::read_dir(notes_dir) {
        for e in entries.flatten() {
            let p = e.path();
            if !p.is_file() {
                continue;
            }
            let name = p
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_string();
            let low_name = name.to_ascii_lowercase();
            if !(low_name.ends_with(".md") || low_name.ends_with(".txt")) {
                continue;
            }
            // 2 MB üstü ham dosyaları belleğe yükleyip arama gecikmesi / OOM yaratma
            if e.metadata().map(|m| m.len()).unwrap_or(0) > 2 * 1024 * 1024 {
                continue;
            }
            let Ok(text) = fs::read_to_string(&p) else {
                continue;
            };
            let norm_name = crate::normalize_tr_lower(&name);
            let norm_text = crate::normalize_tr_lower(&text);
            let mut score = 0.0f64;
            for t in &tokens {
                if norm_name.contains(t) {
                    score += 3.0;
                }
                if norm_text.contains(t) {
                    score += 2.0;
                }
            }
            if score <= 0.0 {
                continue;
            }
            let mut snippet = String::new();
            for line in text.lines() {
                let nl = crate::normalize_tr_lower(line);
                if tokens.iter().any(|t| nl.contains(t)) {
                    let trimmed = line.trim();
                    if !trimmed.is_empty() {
                        let (cut, _) = crate::truncate_chars(trimmed, 220);
                        snippet = cut;
                        break;
                    }
                }
            }
            if snippet.is_empty() {
                let (cut, _) = crate::truncate_chars(text.trim(), 220);
                snippet = cut;
            }
            hits.push((
                score,
                json!({
                    "name": name,
                    "score": score,
                    "snippet": snippet
                }),
            ));
        }
    }
    hits.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    hits.into_iter().take(limit).map(|(_, v)| v).collect()
}

/// `bulut_ozet.py` / `global_ozet.py` yazma tarafı: `global_summary` (id=1) tablosunu oluşturur/günceller.
pub fn save_global_summary(db_path: &Path, content: &str) -> Result<(), String> {
    with_db_write(db_path, |conn| {
        conn.execute(
            "CREATE TABLE IF NOT EXISTS global_summary (id INTEGER PRIMARY KEY, content TEXT NOT NULL, updated_at TEXT)",
            [],
        )?;
        conn.execute(
            "INSERT INTO global_summary (id, content, updated_at) VALUES (1, ?1, datetime('now')) \
             ON CONFLICT(id) DO UPDATE SET content = excluded.content, updated_at = excluded.updated_at",
            params![content.trim()],
        )?;
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use crate::*;

    #[test]
    fn turkish_dotted_i_matches_in_memory_search_and_auto_context() {
        let tmp = std::env::temp_dir().join(format!("jarvis_mem_tr_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        let db = tmp.join("minus-memory.db");
        with_db_write(&db, |conn| {
            conn.execute_batch(
                "CREATE TABLE memory_items (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    memory_type TEXT, category TEXT, content TEXT,
                    normalized_content TEXT, keywords TEXT,
                    importance REAL, confidence REAL, status TEXT,
                    valid_from TEXT, created_at TEXT, updated_at TEXT
                );",
            )
        })
        .unwrap();
        add_memory(&db, "İstanbul ofisinde İşlem sunucusu çalışıyor", "not", "İçerik", 0.9).unwrap();

        assert_eq!(list_memories(&db, "istanbul", "", 10).len(), 1);
        assert_eq!(list_memories(&db, "İSTANBUL", "", 10).len(), 1);
        assert_eq!(list_memories(&db, "içerik", "", 10).len(), 1);
        let ctx = build_auto_context(&db, "istanbul islem durumu", 3);
        assert_eq!(ctx.len(), 1);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn add_memory_deduplicates_and_auto_context_ignores_stopwords() {
        let tmp = std::env::temp_dir().join(format!("jarvis_mem_dedup_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        let db = tmp.join("minus-memory.db");
        with_db_write(&db, |conn| {
            conn.execute_batch(
                "CREATE TABLE memory_items (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    memory_type TEXT, category TEXT, content TEXT,
                    normalized_content TEXT, keywords TEXT,
                    importance REAL, confidence REAL, status TEXT,
                    valid_from TEXT, created_at TEXT, updated_at TEXT
                );",
            )
        })
        .unwrap();

        let id1 = add_memory(&db, "Vulkan motoru aktif", "tech", "gpu", 0.5).unwrap();
        let id2 = add_memory(&db, "vulkan motoru aktif", "tech", "render", 0.9).unwrap();
        assert_eq!(id1, id2);
        let rows = list_memories(&db, "", "", 10);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["importance"], json!(0.9));
        assert!(rows[0]["keywords"].as_str().unwrap().contains("gpu"));
        assert!(rows[0]["keywords"].as_str().unwrap().contains("render"));

        add_memory(&db, "Sadece alakasız bir not daha var", "genel", "", 0.8).unwrap();
        let ctx = build_auto_context(&db, "bu bir vulkan için nasıl nedir", 2);
        assert_eq!(ctx.len(), 1);
        assert!(ctx[0]["content"].as_str().unwrap().contains("Vulkan"));

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn bitemporal_graph_supersedes_and_prompt_context_surfaces_active_edges() {
        let tmp = std::env::temp_dir().join(format!("jarvis_mem_graph_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        let db = tmp.join("minus-memory.db");
        with_db_write(&db, |conn| {
            conn.execute_batch(
                "CREATE TABLE memory_items (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    memory_type TEXT, category TEXT, content TEXT,
                    normalized_content TEXT, keywords TEXT,
                    importance REAL, confidence REAL, status TEXT,
                    valid_from TEXT, created_at TEXT, updated_at TEXT
                );",
            )
        })
        .unwrap();

        let (e1, sup1) = upsert_memory_edge(&db, "Kullanıcı", "şehir", "İstanbul", 0.9).unwrap();
        assert_eq!(sup1, 0);
        let (e1_dup, sup_dup) = upsert_memory_edge(&db, "kullanıcı", "şehir", "istanbul", 0.9).unwrap();
        assert_eq!(e1, e1_dup);
        assert_eq!(sup_dup, 0);

        let (_e2, sup2) = upsert_memory_edge(&db, "Kullanıcı", "şehir", "Ankara", 0.95).unwrap();
        assert_eq!(sup2, 1);

        let active = query_memory_edges(&db, "kullanıcı şehir", false, 5);
        assert_eq!(active.len(), 1);
        assert_eq!(active[0]["object"], json!("Ankara"));

        let all = query_memory_edges(&db, "kullanıcı şehir", true, 5);
        assert_eq!(all.len(), 2);
        assert!(all.iter().any(|x| x["status"] == json!("superseded") && x["valid_until"].is_string()));

        let ctx = build_prompt_context(&db, "kullanıcı şehir bilgisi nedir?");
        assert!(ctx.contains("[JARVIS BİLGİ GRAFI — AKTİF İLİŞKİLER]"));
        assert!(ctx.contains("Ankara"));
        assert!(!ctx.contains("İstanbul"));

        let old_id = add_memory(&db, "Varsayılan motor CPU", "cfg", "engine", 0.6).unwrap();
        let new_id = supersede_memory(&db, old_id, "Varsayılan motor RTX 4080 CUDA", None, Some(0.95)).unwrap();
        assert_ne!(old_id, new_id);
        let active_mem = list_memories(&db, "", "", 10);
        assert_eq!(active_mem.len(), 1);
        assert!(active_mem[0]["content"].as_str().unwrap().contains("CUDA"));

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn two_hop_graph_embedding_migration_and_delete_edge() {
        let tmp = std::env::temp_dir().join(format!("jarvis_mem_2hop_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        let db = tmp.join("minus-memory.db");
        with_db_write(&db, |conn| {
            conn.execute_batch(
                "CREATE TABLE memory_items (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    memory_type TEXT, category TEXT, content TEXT,
                    normalized_content TEXT, keywords TEXT,
                    importance REAL, confidence REAL, status TEXT,
                    valid_from TEXT, created_at TEXT, updated_at TEXT
                );",
            )
        })
        .unwrap();

        let (e1, _) = upsert_memory_edge(&db, "Proje", "motor", "llama.cpp", 0.9).unwrap();
        let (_e2, _) = upsert_memory_edge(&db, "llama.cpp", "port", "18081", 0.9).unwrap();
        let chain = query_memory_edges(&db, "Proje", false, 5);
        assert_eq!(chain.len(), 2, "expected both hop-1 and hop-2 edges");
        assert!(chain.iter().any(|x| x["predicate"] == json!("motor") && x["hop"] == json!(1)));
        assert!(chain.iter().any(|x| x["predicate"] == json!("port") && x["hop"] == json!(2)));

        let removed = delete_memory_edge(&db, e1).unwrap();
        assert_eq!(removed, 1);

        let mid = add_memory(&db, "Kullanıcı koyu tema tercih ediyor", "tercih", "arayuz", 0.8).unwrap();
        set_memory_embedding(&db, mid, &[1.0, 0.0, 0.0, 0.0]).unwrap();
        let hyb = build_prompt_context_hybrid(&db, "ekran renk görünümü nasıl olsun?", Some(&[0.98, 0.02, 0.0, 0.0]));
        assert!(hyb.contains("koyu tema"), "vector similarity should surface memory even with zero lexical overlap");

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn list_memories_filters_category_and_search_before_limit() {
        let tmp = std::env::temp_dir().join(format!("jarvis_mem_lim_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        let db = tmp.join("minus-memory.db");
        with_db_write(&db, |conn| {
            conn.execute_batch(
                "CREATE TABLE memory_items (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    memory_type TEXT, category TEXT, content TEXT,
                    normalized_content TEXT, keywords TEXT,
                    importance REAL, confidence REAL, status TEXT,
                    valid_from TEXT, created_at TEXT, updated_at TEXT
                );",
            )
        })
        .unwrap();

        for i in 0..15 {
            add_memory(&db, &format!("Yüksek öncelikli genel kayıt {i}"), "genel", "other", 0.99).unwrap();
        }
        add_memory(&db, "Hedef Rust derleyici ayarı", "kod", "cargo", 0.30).unwrap();

        let by_cat = list_memories(&db, "", "kod", 5);
        assert_eq!(by_cat.len(), 1);
        let by_search = list_memories(&db, "derleyici", "", 5);
        assert_eq!(by_search.len(), 1);
        assert!(by_search[0]["content"].as_str().unwrap().contains("Rust"));

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn skill_guard_blocks_root_deletion_and_clean_old_images_handles_mimetype() {
        let tmp = std::env::temp_dir().join(format!("jarvis_mem_guard_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let skills = tmp.join("beceriler");
        fs::create_dir_all(skills.join("ornek")).unwrap();
        fs::write(skills.join("ornek").join("SKILL.md"), "# Örnek").unwrap();

        assert!(delete_skill(&skills, "").is_err());
        assert!(delete_skill(&skills, ".").is_err());
        assert!(delete_skill(&skills, "..").is_err());
        assert!(save_skill(&skills, ".", "bad").is_err());
        assert!(skills.join("ornek").join("SKILL.md").exists(), "kök skills_dir korunmalı");

        let sdb = tmp.join("web-session.db");
        with_db_write(&sdb, |conn| {
            conn.execute_batch(
                "CREATE TABLE sessions (id TEXT PRIMARY KEY, created_at TEXT);
                 CREATE TABLE session_items (id INTEGER PRIMARY KEY AUTOINCREMENT, session_id TEXT, message_json TEXT);
                 INSERT INTO sessions (id, created_at) VALUES ('s1', '2020-01-01 00:00:00');",
            )?;
            let msg = json!({
                "role": "user",
                "multi_content": [
                    { "type": "document", "document": { "mimeType": "image/png", "data": "AAAA" } },
                    { "type": "text", "text": "ekran" }
                ]
            });
            conn.execute(
                "INSERT INTO session_items (session_id, message_json) VALUES ('s1', ?1)",
                params![serde_json::to_string_pretty(&msg).unwrap()],
            )?;
            Ok(())
        })
        .unwrap();

        let res = clean_old_images(&sdb, 1.0, Some("s1"));
        assert_eq!(res["ok"], json!(true));
        assert_eq!(res["images_removed"], json!(1));
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn backup_memory_db_rotates_and_retention_cleans_only_summarized_sessions() {
        let tmp = std::env::temp_dir().join(format!("jarvis_mem_ret_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();

        let mdb = tmp.join("minus-memory.db");
        with_db_write(&mdb, |conn| {
            conn.execute_batch(
                "CREATE TABLE memory_items (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    memory_type TEXT, category TEXT, content TEXT,
                    normalized_content TEXT, keywords TEXT,
                    importance REAL, confidence REAL, status TEXT,
                    valid_from TEXT, created_at TEXT, updated_at TEXT
                );",
            )
        })
        .unwrap();
        add_memory(&mdb, "Yedek testi kaydı", "test", "backup", 0.9).unwrap();

        let bdir = tmp.join("yedekler");
        fs::create_dir_all(&bdir).unwrap();
        for d in ["20200101", "20200102", "20200103", "20200104", "20200105"] {
            fs::create_dir_all(bdir.join(format!("minus-memory-{d}"))).unwrap();
        }
        let snap_path = backup_memory_db(&mdb, &bdir).expect("VACUUM INTO yedeği alınamadı");
        assert!(Path::new(&snap_path).is_file());
        let kept = fs::read_dir(&bdir)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with("minus-memory-"))
            .count();
        assert_eq!(kept, MAX_BACKUPS, "MAX_BACKUPS rotasyonu 4 yedek tutmalı");

        let sdb = tmp.join("web-session.db");
        with_db_write(&sdb, |conn| {
            conn.execute_batch(
                "CREATE TABLE sessions (id TEXT PRIMARY KEY, title TEXT, created_at TEXT);
                 CREATE TABLE session_items (id INTEGER PRIMARY KEY AUTOINCREMENT, session_id TEXT, item_type TEXT, summary_text TEXT, message_json TEXT);
                 INSERT INTO sessions (id, title, created_at) VALUES ('old_sum', 'Özetli Eski', '2020-01-01 00:00:00');
                 INSERT INTO sessions (id, title, created_at) VALUES ('old_nosum', 'Özetsiz Eski', '2020-01-01 00:00:00');
                 INSERT INTO session_items (session_id, item_type, summary_text, message_json) VALUES ('old_sum', 'summary', 'Tamamlanan özet', '{}');
                 INSERT INTO session_items (session_id, item_type, summary_text, message_json) VALUES ('old_sum', 'message', NULL, '{\"role\":\"user\"}');
                 INSERT INTO session_items (session_id, item_type, summary_text, message_json) VALUES ('old_nosum', 'message', NULL, '{\"role\":\"user\"}');",
            )
        })
        .unwrap();

        let dry = retention_clean_sessions(&sdb, &bdir, 30, true);
        assert_eq!(dry["sessions"], json!(1), "yalnızca özetli eski oturum seçilmeli");
        assert_eq!(dry["deleted_items"], json!(0));

        let real = retention_clean_sessions(&sdb, &bdir, 30, false);
        assert_eq!(real["ok"], json!(true));
        assert_eq!(real["sessions"], json!(1));
        assert_eq!(real["deleted_items"], json!(2));

        let remaining_nosum: i64 = open_sqlite_ro(&sdb)
            .unwrap()
            .query_row(
                "SELECT COUNT(*) FROM session_items WHERE session_id = 'old_nosum'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(remaining_nosum, 1, "özetsiz oturuma asla dokunulmamalı");
        assert!(Path::new(&snap_path).is_file(), "hafıza yedeği korunmalı");

        let _ = fs::remove_dir_all(&tmp);
    }
}

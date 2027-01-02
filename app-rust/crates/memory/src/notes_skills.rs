use crate::{open_sqlite_ro, table_exists, with_db_write};
use rusqlite::params;
use std::path::Path;

pub struct GlobalSummary {
    pub content: String,
    pub updated_at: String,
}

pub fn load_global_summary(db_path: &Path) -> Option<GlobalSummary> {
    if !db_path.exists() {
        return None;
    }
    let conn = open_sqlite_ro(db_path).ok()?;
    if !table_exists(&conn, "global_summary") {
        return None;
    }
    let summary = conn
        .query_row("SELECT content, COALESCE(updated_at, '') FROM global_summary WHERE id = 1", [], |r| {
            Ok(GlobalSummary { content: r.get::<_, String>(0)?.trim().to_string(), updated_at: r.get(1)? })
        })
        .ok()?;
    (!summary.content.is_empty()).then_some(summary)
}

/// Büyük Özet'i yeniler; önceki sürüm `global_summary_history` tablosunda kalır.
pub fn save_global_summary(db_path: &Path, content: &str) -> Result<(), String> {
    with_db_write(db_path, |conn| {
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS global_summary (id INTEGER PRIMARY KEY, content TEXT NOT NULL, updated_at TEXT);
             CREATE TABLE IF NOT EXISTS global_summary_history (id INTEGER PRIMARY KEY AUTOINCREMENT, content TEXT NOT NULL, updated_at TEXT);
             INSERT INTO global_summary_history (content, updated_at) SELECT content, updated_at FROM global_summary WHERE id = 1 AND content != '';
             DELETE FROM global_summary_history WHERE id NOT IN (SELECT id FROM global_summary_history ORDER BY id DESC LIMIT 20);",
        )?;
        tx.execute(
            "INSERT INTO global_summary (id, content, updated_at) VALUES (1, ?1, datetime('now'))
             ON CONFLICT(id) DO UPDATE SET content = excluded.content, updated_at = excluded.updated_at",
            params![content.trim()],
        )?;
        tx.commit()
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use std::fs;
    use crate::test_support::*;
    use crate::*;

    #[test]
    fn turkish_dotted_i_matches_in_memory_search_and_auto_context() {
        let tmp = std::env::temp_dir().join(format!("minus_mem_tr_{}", std::process::id()));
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
        let ctx = find(&db, "istanbul islem durumu", "", 3);
        assert_eq!(ctx.len(), 1);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn add_memory_deduplicates_and_auto_context_ignores_stopwords() {
        let tmp = std::env::temp_dir().join(format!("minus_mem_dedup_{}", std::process::id()));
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
        let ctx = find(&db, "bu bir vulkan için nasıl nedir", "", 2);
        assert_eq!(ctx.len(), 1);
        assert!(ctx[0]["content"].as_str().unwrap().contains("Vulkan"));

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn bitemporal_graph_supersedes_and_prompt_context_surfaces_active_edges() {
        let tmp = std::env::temp_dir().join(format!("minus_mem_graph_{}", std::process::id()));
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

        let ctx = build_prompt_context(&db, "kullanıcı şehir bilgisi nedir?", "", None, &|_| false).0;
        assert!(ctx.contains("[KNOWN RELATIONS]"), "{ctx}");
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
    fn p13_notes_skills_turkish_sort_and_invalid_utf8_read_error() {
        let tmp = std::env::temp_dir().join(format!("minus_p13_ns_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let ndir = tmp.join("notlar");
        fs::create_dir_all(&ndir).unwrap();

        fs::write(ndir.join("İzmir.md"), "ege").unwrap();
        fs::write(ndir.join("ankara.md"), "baskent").unwrap();
        fs::write(ndir.join("bozuk.md"), [0xFFu8, 0xFE, 0x00, 0x80]).unwrap();

        let listed = list_notes(&ndir);
        let names: Vec<&str> = listed.iter().filter_map(|v| v["name"].as_str()).collect();
        assert_eq!(names, vec!["ankara.md", "bozuk.md", "İzmir.md"], "Türkçe normalize_tr_lower sıralaması korunmalı");

        // Geçersiz UTF-8 notu sessizce Ok("") yerine Err dönmeli
        let err = read_note(&ndir, "bozuk.md").expect_err("Bozuk UTF-8 notu Err dönmeli");
        assert_eq!(err, "Not okunamadı");
        assert_eq!(read_note(&ndir, "ankara.md").unwrap(), "baskent");

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn two_hop_graph_embedding_migration_and_delete_edge() {
        let tmp = std::env::temp_dir().join(format!("minus_mem_2hop_{}", std::process::id()));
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
        set_memory_vector(&db, mid, &vector(&[1.0, 0.0, 0.0, 0.0])).unwrap();
        let hyb = build_prompt_context(&db, "ekran renk görünümü nasıl olsun?", "", Some(&vector(&[0.98, 0.02, 0.0, 0.0])), &|_| false).0;
        assert!(hyb.contains("koyu tema"), "vector similarity should surface memory even with zero lexical overlap");

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn list_memories_filters_category_and_search_before_limit() {
        let tmp = std::env::temp_dir().join(format!("minus_mem_lim_{}", std::process::id()));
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
        let tmp = std::env::temp_dir().join(format!("minus_mem_guard_{}", std::process::id()));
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

        let res = clean_old_images(&sdb, 1.0, Some("s1"), crate::Images::All);
        assert_eq!(res["ok"], json!(true));
        assert_eq!(res["images_removed"], json!(1));
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn backup_memory_db_rotates_and_retention_cleans_only_summarized_sessions() {
        let tmp = std::env::temp_dir().join(format!("minus_mem_ret_{}", std::process::id()));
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

    #[test]
    fn p1_notes_skills_windows_reserved_case_insensitive_md_and_forbidden_chars() {
        let dir = std::env::temp_dir().join(format!("minus_notes_p1_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        for bad in ["CON", "con.md", "PRN", "AUX", "NUL", "COM1", "LPT9.txt", "a<b", "a>b", "a:b", "a\"b", "a|b", "a?b", "a*b", "trail."] {
            assert!(save_note(&dir, bad, "x").is_err(), "Yasaklı not adı reddedilmeli: {bad}");
        }

        // Case-insensitive .MD uzantısı çift .MD.md olmamalı
        let saved = save_note(&dir, "Notum.MD", "Büyük harf uzantı testi").unwrap();
        assert_eq!(saved, "Notum.MD");
        assert!(dir.join("Notum.MD").is_file());
        assert!(!dir.join("Notum.MD.md").exists());
        assert_eq!(read_note(&dir, "Notum.MD").unwrap(), "Büyük harf uzantı testi");
        assert!(delete_note(&dir, "Notum.MD").unwrap());

        let _ = fs::remove_dir_all(&dir);
    }
}

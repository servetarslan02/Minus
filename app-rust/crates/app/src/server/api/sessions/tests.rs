use super::*;

fn unique_tmp_root(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "minus_sess_del_{}_{}_{}",
        tag,
        std::process::id(),
        now_ms()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp root");
    dir
}

#[test]
fn each_chat_works_in_its_own_folder_and_leaves_it_only_by_explicit_path() {
    let (state, root) = crate::server::tests::make_test_state("workspace");
    fs::write(root.join("a.txt"), "KOK").unwrap();
    let own = session_workspace(&state, Some("s1"));
    assert_eq!(own, root.join("calismalar").join("sohbetler").join("s1"));
    assert_eq!(session_workspace(&state, None), root);
    let run = |tool: &str, args: Value| execute_agent_tool_with_ctx(&state, Some("s1"), tool, &args).combined;

    // Boş sohbette arama Minus köküne kaymaz; klasör ilk komutta oluşur.
    for tool in ["find_files", "search_files"] {
        let out = run(tool, json!({ "pattern": "a.txt", "query": "KOK" }));
        assert!(out.contains("own folder") && !out.contains("a.txt\t"), "{tool}: {out}");
    }
    assert!(run("powershell", json!({ "command": "(Get-Location).Path" })).contains("s1") && own.is_dir());
    assert!(!run("read_file", json!({ "path": "a.txt" })).contains("KOK"));

    // Kabuğun köke yazdığı dosya okunur ve yerinde güncellenir, alt klasörde kopyası oluşmaz.
    run("powershell", json!({ "command": "Set-Content b.txt BIR" }));
    assert!(run("read_file", json!({ "path": "b.txt" })).contains("BIR"));
    run("write_file", json!({ "path": "b.txt", "content": "IKI" }));
    assert_eq!(fs::read_to_string(own.join("b.txt")).unwrap(), "IKI");
    assert!(!own.join("belgeler").exists());
    let found = run("find_files", json!({ "pattern": "*.txt" }));
    assert!(found.lines().any(|l| l.starts_with("b.txt")) && !found.contains("a.txt"), "{found}");

    // Yolu açıkça verilen başka yer serbest.
    assert!(run("read_file", json!({ "path": root.join("a.txt") })).contains("KOK"));
    assert!(resolve_command_cwd(&state, Some("s1"), &json!({ "cwd": root })).is_ok());
    assert!(resolve_command_cwd(&state, Some("s1"), &json!({ "cwd": root.join("yok") })).unwrap_err().contains("does not exist"));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn newest_files_skips_hidden_and_build_folders() {
    let dir = std::env::temp_dir().join(format!("minus_cikti_{}", std::process::id()));
    for name in ["belgeler/rapor.pdf", "node_modules/a.js", ".git/b.txt"] {
        let path = dir.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "x").unwrap();
    }
    let files = newest_files(&dir, 10);
    assert_eq!(files.len(), 1);
    assert!(files[0]["path"].as_str().unwrap().ends_with("rapor.pdf"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn session_sandbox_dir_rejects_traversal_and_invalid_ids() {
    let root = Path::new("C:\\dummy\\root");
    assert!(session_sandbox_dir(root, "").is_none());
    assert!(session_sandbox_dir(root, "   ").is_none());
    assert!(session_sandbox_dir(root, "..").is_none());
    assert!(session_sandbox_dir(root, "a/b").is_none());
    assert!(session_sandbox_dir(root, "a\\b").is_none());
    assert!(session_sandbox_dir(root, "has space").is_none());
    assert!(session_sandbox_dir(root, "bad\0id").is_none());
    assert!(session_sandbox_dir(root, &"a".repeat(97)).is_none());
    let ok = session_sandbox_dir(root, "sess_123-abc").expect("valid id");
    assert!(ok.ends_with(Path::new("calismalar").join("sohbetler").join("sess_123-abc")));
}

#[test]
fn remove_session_sandbox_dir_deletes_nested_and_readonly_files_and_keeps_siblings() {
    let root = unique_tmp_root("nested_ro");
    let target = root.join("calismalar").join("sohbetler").join("victim-1");
    let sibling = root.join("calismalar").join("sohbetler").join("keep-2");
    let deep = target.join("a").join("b").join("c");
    fs::create_dir_all(&deep).expect("create deep dir");
    fs::create_dir_all(&sibling).expect("create sibling dir");

    let normal_file = target.join("note.txt");
    let ro_file = deep.join("locked.bin");
    let sibling_file = sibling.join("safe.txt");
    fs::write(&normal_file, b"hello").expect("write normal");
    fs::write(&ro_file, b"readonly payload").expect("write ro");
    fs::write(&sibling_file, b"must survive").expect("write sibling");

    let mut perms = fs::metadata(&ro_file).expect("meta").permissions();
    perms.set_readonly(true);
    fs::set_permissions(&ro_file, perms).expect("set readonly");

    // Verify dir_stats_recursive counts both files
    let (cnt, bytes) = dir_stats_recursive(&target);
    assert_eq!(cnt, 2);
    assert_eq!(bytes, 5 + 16);

    let removed = remove_session_sandbox_dir(&root, "victim-1").expect("remove should succeed");
    assert!(removed, "expected directory to be removed");
    assert!(!target.exists(), "target sandbox dir must not exist");
    assert!(!normal_file.exists(), "normal file must be gone");
    assert!(!ro_file.exists(), "readonly file must be gone");
    assert!(sibling.exists() && sibling_file.exists(), "sibling session must remain untouched");

    // Second removal returns Ok(false) cleanly
    let removed_again = remove_session_sandbox_dir(&root, "victim-1").expect("idempotent remove");
    assert!(!removed_again);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn remove_session_sandbox_dir_rejects_invalid_id() {
    let root = unique_tmp_root("bad_id");
    let err = remove_session_sandbox_dir(&root, "../escape").unwrap_err();
    assert!(err.contains("Geçersiz"));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn cleanup_session_generation_runs_removes_only_target_session() {
    let root = unique_tmp_root("gen_runs");
    let store = GenerationRunStore::new(&root);
    let _ = store.enqueue_prompt("victim-1", "q1").expect("enqueue victim");
    let _ = store.enqueue_prompt("keep-2", "q2").expect("enqueue keep");

    let db_path = root.join("veri").join("chat_generation_runs.db");
    with_db_write(&db_path, |conn| {
        conn.execute(
            "INSERT INTO run_checkpoints (run_id, session_id, round, status, state_json, updated_at_ms) VALUES ('r1', 'victim-1', 1, 'running', '{}', 100)",
            [],
        )?;
        ensure_session_columns(conn);
        conn.execute(
            "INSERT INTO run_checkpoints (run_id, session_id, round, status, state_json, updated_at_ms) VALUES ('r2', 'keep-2', 1, 'running', '{}', 100)",
            [],
        )?;
        Ok(())
    })
    .expect("insert checkpoints");

    cleanup_session_generation_runs(&root, "victim-1");

    let conn = rusqlite::Connection::open(&db_path).expect("open db");
    let victim_q: i64 = conn
        .query_row("SELECT COUNT(*) FROM prompt_queue WHERE session_id = 'victim-1'", [], |r| r.get(0))
        .unwrap();
    let keep_q: i64 = conn
        .query_row("SELECT COUNT(*) FROM prompt_queue WHERE session_id = 'keep-2'", [], |r| r.get(0))
        .unwrap();
    let victim_c: i64 = conn
        .query_row("SELECT COUNT(*) FROM run_checkpoints WHERE session_id = 'victim-1'", [], |r| r.get(0))
        .unwrap();
    let keep_c: i64 = conn
        .query_row("SELECT COUNT(*) FROM run_checkpoints WHERE session_id = 'keep-2'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(victim_q, 0);
    assert_eq!(keep_q, 1);
    assert_eq!(victim_c, 0);
    assert_eq!(keep_c, 1);

    let _ = fs::remove_dir_all(&root);
}

fn setup_fork_db(root: &Path) -> PathBuf {
    let db_path = root.join("veri").join("sessions.db");
    fs::create_dir_all(db_path.parent().unwrap()).expect("mkdir veri");
    with_db_write(&db_path, |conn| {
        conn.execute_batch(
            "CREATE TABLE sessions (
                    id TEXT PRIMARY KEY,
                    created_at TEXT,
                    title TEXT,
                    working_dir TEXT,
                    input_tokens INTEGER DEFAULT 0,
                    output_tokens INTEGER DEFAULT 0,
                    cost REAL DEFAULT 0.0,
                    starred INTEGER DEFAULT 0,
                    safety_policy TEXT DEFAULT 'default',
                    origin TEXT DEFAULT 'web'
                );
                CREATE TABLE session_items (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    session_id TEXT,
                    position INTEGER,
                    item_type TEXT,
                    agent_name TEXT,
                    message_json TEXT,
                    summary_text TEXT,
                    model TEXT,
                    usage_json TEXT
                );",
        )?;
        ensure_session_columns(conn);
        conn.execute(
            "INSERT INTO sessions (id, created_at, title, working_dir, safety_policy, origin) VALUES ('src-1', '2026-12-27T00:00:00Z', 'Ana Sohbet', 'C:\\proj', 'strict', 'web')",
            [],
        )?;
        let msgs = [
            (0, r#"{"role":"user","content":"Soru 1"}"#),
            (1, r#"{"role":"assistant","content":"","tool_calls":[{"id":"c1"}]}"#),
            (2, r#"{"role":"tool","tool_call_id":"c1","content":"sonuc 1"}"#),
            (3, r#"{"role":"assistant","content":"","tool_calls":[{"id":"c2"}]}"#),
            (4, r#"{"role":"tool","tool_call_id":"c2","content":"sonuc 2"}"#),
            (5, r#"{"role":"assistant","content":"Final Yanit 1"}"#),
            (6, r#"{"role":"user","content":"Soru 2"}"#),
            (7, r#"{"role":"assistant","content":"Final Yanit 2"}"#),
        ];
        for (pos, mjson) in msgs {
            conn.execute(
                "INSERT INTO session_items (session_id, position, item_type, message_json) VALUES ('src-1', ?1, 'message', ?2)",
                params![pos, mjson],
            )?;
        }
        Ok(())
    })
    .expect("setup fork db");
    db_path
}

#[test]
fn fork_session_rejects_missing_source_without_creating_orphan() {
    let root = unique_tmp_root("fork_missing");
    let db_path = setup_fork_db(&root);
    let (status, err) = fork_session_in_db(&db_path, "does-not-exist", "fork-bad", "C:\\def", -1, None)
        .unwrap_err();
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(err.contains("bulunamadı"));

    let conn = rusqlite::Connection::open(&db_path).expect("open db");
    let cnt: i64 = conn
        .query_row("SELECT COUNT(*) FROM sessions WHERE id = 'fork-bad'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(cnt, 0, "kaynak yoksa yetim dal satırı oluşmamalı");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn fork_session_groups_multi_step_tool_loops_matching_ui() {
    let root = unique_tmp_root("fork_tools");
    let db_path = setup_fork_db(&root);

    // UI idx 0 = user1 (1 row)
    let (title0, copied0, turns0) =
        fork_session_in_db(&db_path, "src-1", "fork-0", "C:\\def", 0, None).unwrap();
    assert_eq!(title0, "Ana Sohbet");
    assert_eq!(copied0, 1);
    assert_eq!(turns0, 0);

    // UI idx 1 = user1 + ALL 5 assistant/tool rows (pos 0..=5 -> 6 rows, 1 assistant turn)
    let (_, copied1, turns1) =
        fork_session_in_db(&db_path, "src-1", "fork-1", "C:\\def", 1, None).unwrap();
    assert_eq!(copied1, 6, "tüm tool çağrıları ve sonuçları dahil edilmeli");
    assert_eq!(turns1, 1);

    // UI idx 2 = user1 + assistant_turn1 + user2 (7 rows, 1 assistant turn)
    let (_, copied2, turns2) =
        fork_session_in_db(&db_path, "src-1", "fork-2", "C:\\def", 2, None).unwrap();
    assert_eq!(copied2, 7);
    assert_eq!(turns2, 1);

    // UI idx 3 = full conversation (8 rows, 2 assistant turns)
    let (_, copied3, turns3) =
        fork_session_in_db(&db_path, "src-1", "fork-3", "C:\\def", 3, None).unwrap();
    assert_eq!(copied3, 8);
    assert_eq!(turns3, 2);

    // Verify source session is completely untouched
    let conn = rusqlite::Connection::open(&db_path).expect("open db");
    let src_cnt: i64 = conn
        .query_row("SELECT COUNT(*) FROM session_items WHERE session_id = 'src-1'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(src_cnt, 8);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn fork_session_by_position_keeps_trailing_tool_results() {
    let root = unique_tmp_root("fork_pos");
    let db_path = setup_fork_db(&root);

    // Position 1 is assistant tool_call c1; position 2 is tool result c1.
    // Forking with up_to_position=1 must include position 2 so c1 isn't orphaned,
    // and must NOT leak position 3 (next assistant step) or position 6 (next user).
    let (_, copied, turns) =
        fork_session_in_db(&db_path, "src-1", "fork-pos", "C:\\def", 99, Some(1)).unwrap();
    assert_eq!(copied, 3);
    assert_eq!(turns, 1);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn a_branch_is_its_own_chat_that_knows_its_source() {
    let root = unique_tmp_root("fork_meta");
    let db_path = setup_fork_db(&root);
    let (_, copied, _) = fork_session_in_db(&db_path, "src-1", "fork-a", "C:\\def", 1, None).unwrap();

    let conn = rusqlite::Connection::open(&db_path).expect("open db");
    let (title, wd, policy): (String, String, String) =
        conn.query_row("SELECT title, working_dir, safety_policy FROM sessions WHERE id = 'fork-a'", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap();
    assert_eq!((title.as_str(), wd.as_str(), policy.as_str()), ("", "C:\\def", "strict"), "başlığı ilk mesajı verir, klasörü kendinindir");
    assert_eq!(branch_of(&conn, "fork-a"), json!({ "of": "src-1", "title": "Ana Sohbet", "items": copied }));
    assert_eq!(branch_of(&conn, "src-1"), Value::Null);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn a_chat_is_found_by_what_was_said_in_it() {
    let root = unique_tmp_root("icerik");
    let db = setup_fork_db(&root);
    with_db_write(&db, |conn| {
        conn.execute("INSERT INTO sessions (id, created_at, title) VALUES ('gezi', '2026-01-01T00:00:00Z', 'Plan'), ('arac', '2026-01-01T00:00:00Z', 'Başka')", [])?;
        let rows = [
            ("gezi", 0, json!({ "role": "user", "content": "Yazın IĞDIR'a gidip Ağrı Dağı'nı görmek istiyorum" }).to_string()),
            ("arac", 0, json!({ "role": "tool", "content": "ığdır" }).to_string()),
            ("arac", 1, "bozuk satır ığdır".to_string()),
        ];
        for (sid, pos, message) in rows {
            conn.execute("INSERT INTO session_items (session_id, position, item_type, message_json) VALUES (?1, ?2, 'message', ?3)", params![sid, pos, message])?;
        }
        Ok(())
    })
    .unwrap();
    let conn = rusqlite::Connection::open(&db).unwrap();
    let needle = minus_core::fold_tr_lower("ığdır");
    let saying = sessions_saying(&conn, &needle).unwrap();
    assert_eq!(saying.keys().collect::<Vec<_>>(), ["gezi"]);
    assert!(saying["gezi"].contains("IĞDIR'a gidip"));
    assert_eq!(newest_sessions(&conn, &Default::default(), &serde_json::Map::new(), &needle, &saying, 50).unwrap(), ["gezi"]);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn long_tool_output_is_cut_for_the_screen_only() {
    let mut tool = json!({ "role": "tool", "content": "ş".repeat(9000), "tool_meta": { "stdout": "kısa" } });
    shorten_tool_output_for_ui(&mut tool);
    assert_eq!(tool["content"].as_str().unwrap().chars().count(), 4000);
    assert_eq!(tool["tool_meta"]["stdout"], "kısa");
    let mut answer = json!({ "role": "assistant", "content": "ş".repeat(9000) });
    shorten_tool_output_for_ui(&mut answer);
    assert_eq!(answer["content"].as_str().unwrap().chars().count(), 9000);
}

#[test]
fn chats_never_written_in_are_not_listed_and_old_ones_go() {
    let root = unique_tmp_root("unused");
    let db = setup_fork_db(&root);
    with_db_write(&db, |conn| {
        conn.execute("INSERT INTO sessions (id, created_at, title, starred) VALUES ('eski', '2020-01-01T00:00:00Z', '', 0), ('yildizli', '2020-01-01T00:00:00Z', '', 1), ('yeni', strftime('%Y-%m-%dT%H:%M:%SZ', 'now'), '', 0)", [])
    })
    .unwrap();
    forget_unused_sessions(&db);
    let conn = rusqlite::Connection::open(&db).unwrap();
    let left: Vec<String> = conn.prepare("SELECT id FROM sessions ORDER BY id").unwrap().query_map([], |r| r.get(0)).unwrap().flatten().collect();
    assert_eq!(left, ["src-1", "yeni", "yildizli"]);
    let list = |running: &[&str]| newest_sessions(&conn, &running.iter().map(|s| s.to_string()).collect(), &serde_json::Map::new(), "", &HashMap::new(), 50).unwrap();
    assert_eq!(list(&[]), ["src-1"]);
    assert!(list(&["yeni"]).contains(&"yeni".to_string()), "ilk mesajı hazırlanan sohbet görünür");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn delete_session_from_db_removes_items_and_session_in_tx_and_fails_on_missing_schema() {
    let root = unique_tmp_root("del_tx");
    let db_path = setup_fork_db(&root);
    delete_session_from_db(&db_path, "src-1").expect("delete should succeed");

    let conn = rusqlite::Connection::open(&db_path).expect("open db");
    let cnt_s: i64 = conn
        .query_row("SELECT COUNT(*) FROM sessions WHERE id = 'src-1'", [], |r| r.get(0))
        .unwrap();
    let cnt_i: i64 = conn
        .query_row("SELECT COUNT(*) FROM session_items WHERE session_id = 'src-1'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(cnt_s, 0);
    assert_eq!(cnt_i, 0);

    let empty_db = root.join("missing_tables.db");
    let _ = rusqlite::Connection::open(&empty_db).unwrap();
    assert!(delete_session_from_db(&empty_db, "src-1").is_err());
    let _ = fs::remove_dir_all(&root);
}

#[tokio::test]
async fn a_deleted_chat_is_gone_from_document_search() {
    let (state, dir) = crate::server::tests::make_test_state("sohbet_belge");
    let rag = RagStore::new(&state.paths.data_dir);
    for id in ["giden", "kalan"] {
        rag.ingest_text(&minus_rag::conversation_path(id), "conversation", "OpalArsiv konuşuldu", 0).unwrap();
    }
    api_delete_session(State(state.clone()), AxumPath("giden".to_string()), Query(HashMap::new())).await;
    let left: Vec<String> = rag.search_hybrid("OpalArsiv", None, 5).into_iter().map(|h| h.doc_path).collect();
    assert_eq!(left, [minus_rag::conversation_path("kalan")]);
    let _ = fs::remove_dir_all(dir);
}

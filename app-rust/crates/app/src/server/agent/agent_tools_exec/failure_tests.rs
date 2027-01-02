use super::*;

#[test]
fn a_failed_call_is_reported_as_failed() {
    let (state, root) = crate::server::tests::make_test_state("basarisiz_cagri");
    let missing = root.join("yok_boyle").display().to_string();
    fs::write(root.join("bozuk.docx"), "docx değil").unwrap();
    fs::write(root.join("bozuk.pdf"), "pdf değil").unwrap();
    fs::write(root.join("ikili.dat"), [0u8, 1, 2, 0, 9]).unwrap();
    fs::write(root.join("a.txt"), "Hata: bu satır dosyanın kendisinde\n").unwrap();
    let p = |name: &str| root.join(name).display().to_string();
    for (tool, args) in [
        ("read_file", json!({ "path": missing })),
        ("read_file", json!({})),
        ("read_file", json!({ "path": root.display().to_string() })),
        ("read_file", json!({ "path": p("bozuk.docx") })),
        ("read_file", json!({ "path": p("bozuk.pdf") })),
        ("read_file", json!({ "path": p("ikili.dat") })),
        ("edit_file", json!({ "path": p("a.txt"), "old_text": "yok", "new_text": "x" })),
        ("edit_file", json!({ "path": missing, "old_text": "yok", "new_text": "x" })),
        ("edit_file", json!({ "path": p("a.txt"), "old_text": "a", "new_text": "x" })),
        ("write_file", json!({ "path": root.display().to_string(), "content": "x" })),
        ("write_file", json!({ "path": p("y.txt") })),
        ("search_files", json!({ "path": missing, "query": "x" })),
        ("search_files", json!({ "path": p("a.txt"), "query": "" })),
        ("find_files", json!({ "path": missing, "pattern": "*" })),
        ("find_files", json!({ "path": root.display().to_string(), "pattern": "[" })),
        ("list_directory", json!({ "path": missing })),
        ("directory_tree", json!({ "path": missing })),
        ("analyze_project", json!({ "path": missing })),
        ("ast_search", json!({ "pattern": "", "lang": "rust" })),
        ("create_skill", json!({ "name": "", "content": "" })),
        ("search_skills", json!({})),
        ("memory_search", json!({ "query": " " })),
        ("session_search", json!({})),
        ("note_search", json!({})),
        ("web_search", json!({ "query": "" })),
        ("read_skill", json!({ "name": "yok-boyle" })),
        ("memory_add", json!({ "content": "" })),
        ("memory_update", json!({ "id": 99999, "content": "x" })),
        ("memory_delete", json!({ "id": 99999 })),
        ("memory_graph_add", json!({ "subject": "a" })),
        ("note_read", json!({ "name": "yok" })),
        ("note_write", json!({ "name": "x" })),
        ("read_session", json!({ "id": "yok-oturum" })),
        ("manage_todos", json!({ "action": "update", "id": "yok", "status": "done" })),
        ("manage_todos", json!({ "action": "delete", "id": "yok" })),
        ("manage_todos", json!({ "action": "uydurma" })),
        ("open_browser", json!({ "url": missing })),
        ("open_browser", json!({})),
        ("call_sculta", json!({ "tool": "eval", "args": {} })),
        ("find_tool", json!({})),
        ("powershell", json!({})),
        ("run_background_job", json!({})),
        ("view_background_job", json!({ "job_id": "yok" })),
        ("stop_background_job", json!({ "job_id": "yok" })),
        ("uydurma_arac", json!({})),
    ] {
        let res = execute_agent_tool(&state, tool, &args);
        assert!(res.is_error, "{tool} {args}: başarısızlık başarı sayıldı: {}", res.combined);
    }
    let _ = fs::remove_dir_all(root);
}

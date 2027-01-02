//! Dosya düzenleme, geri alma ve yükleme. Sahte motoru ve hazır sohbeti `tests.rs` sağlar.

use super::*;

fn edit(state: &AppState, path: &Path, old: &str, new: &str) -> String {
    run(state, "edit_file", json!({ "path": path.to_string_lossy(), "old_text": old, "new_text": new }))
}

fn run(state: &AppState, tool: &str, args: Value) -> String {
    try_exec_fs_tool(state, tool, &args).unwrap()
}

#[test]
fn an_edit_with_other_indentation_follows_the_file() {
    let (state, root) = make_test_state("girinti");
    let file = root.join("a.py");
    let read = || fs::read_to_string(&file).unwrap();
    fs::write(&file, "class A:\n    def f(self):\n        if x:\n            return 1\n").unwrap();
    edit(&state, &file, "if x:\n    return 1", "if x:\n    log()\n    return 1\nreturn 2");
    assert_eq!(read(), "class A:\n    def f(self):\n        if x:\n            log()\n            return 1\n        return 2\n");
    // Dosya sekmeli, model boşluklu yazdı: değişmeyen satırların sekmesi kalır.
    fs::write(&file, "fn a() {\n\tif x {\n\t\tb();\n\t}\n}\n").unwrap();
    edit(&state, &file, "    if x {\n        b();\n    }", "    if y {\n        b();\n    }");
    assert_eq!(read(), "fn a() {\n\tif y {\n\t\tb();\n\t}\n}\n");
    // Model girintiyi dosyadakinden derin yazdı.
    fs::write(&file, "a {\n  b\n}\n").unwrap();
    edit(&state, &file, "      a {\n        b", "      a {\n        c");
    assert_eq!(read(), "a {\n  c\n}\n");
    let _ = fs::remove_dir_all(root);
}

#[test]
fn an_edit_keeps_line_endings_and_drops_copied_line_numbers() {
    let (state, root) = make_test_state("satirsonu");
    let file = root.join("a.txt");
    fs::write(&file, "bir\r\niki\r\nüç\r\n").unwrap();
    edit(&state, &file, "iki", "iki\nbuçuk");
    assert_eq!(fs::read_to_string(&file).unwrap(), "bir\r\niki\r\nbuçuk\r\nüç\r\n");
    // old_text numaralı, new_text yarı numaralı: numara dosyaya yazılmaz, metnin kendi "8080:" satırı kalır.
    edit(&state, &file, "1: bir\n2: iki", "1: bir\nyeni\n8080: kapı\n2: iki");
    assert_eq!(fs::read_to_string(&file).unwrap(), "bir\r\nyeni\r\n8080: kapı\r\niki\r\nbuçuk\r\nüç\r\n");
    let _ = fs::remove_dir_all(root);
}

#[test]
fn rewriting_a_file_keeps_its_byte_order_mark() {
    let (state, root) = make_test_state("bom");
    let file = root.join("betik.ps1");
    let write = || run(&state, "write_file", json!({ "path": file.to_string_lossy(), "content": "Write-Host 'ğ'" }));
    fs::write(&file, "\u{feff}eski").unwrap();
    write();
    assert_eq!(fs::read(&file).unwrap(), "\u{feff}Write-Host 'ğ'".as_bytes());
    fs::write(&file, [0xFF, 0xFE, b'a', 0]).unwrap();
    write();
    let raw = fs::read(&file).unwrap();
    assert!(raw.starts_with(&[0xFF, 0xFE, b'W', 0]) && raw.len() == 2 + 14 * 2, "{raw:?}");
    fs::write(&file, "eski").unwrap();
    write();
    assert_eq!(fs::read(&file).unwrap(), "Write-Host 'ğ'".as_bytes());
    let _ = fs::remove_dir_all(root);
}

#[tokio::test]
async fn reverting_restores_the_file_from_before_the_turn() {
    let calls = |list: &[(&str, &str, Value)]| {
        let calls: Vec<Value> = list
            .iter()
            .enumerate()
            .map(|(i, (id, name, args))| json!({ "index": i, "id": id, "type": "function", "function": { "name": name, "arguments": args.to_string() } }))
            .collect();
        json!({ "tool_calls": calls })
    };
    let (_, scratch) = make_test_state("geri_al_dosya");
    let file = scratch.join("deneme.txt");
    fs::write(&file, "bir iki üç").unwrap();
    let path = file.to_string_lossy().to_string();
    let edit = |old: &str, new: &str| json!({ "path": path, "old_text": old, "new_text": new });
    let round = calls(&[
        ("o1", "read_file", json!({ "path": path })),
        ("e1", "edit_file", edit("bir", "BİR")),
        ("o2", "read_file", json!({ "path": path })),
        ("e2", "edit_file", edit("iki", "İKİ")),
    ]);
    let chat = LongChat::with_engine("geri_al", 0, scripted_engine(32768, vec![round, json!({ "content": "Bitti." })]).await).await;
    chat.send("düzenle").await;
    assert_eq!(fs::read_to_string(&file).unwrap(), "BİR İKİ üç");

    // Aynı turda düzenlemeden sonraki okuma eski metni değil, yenisini görür.
    let history = load_session_messages(&chat.state.paths.session_db, &chat.sid, None, HistoryRange::All);
    let result = |id: &str| history.iter().find(|m| m["tool_call_id"] == id).unwrap()["content"].as_str().unwrap().to_string();
    assert!(result("o1").contains("bir iki") && result("o2").contains("BİR iki"), "{}", result("o2"));

    let api = chat.url.split("/sessions/").next().unwrap().to_string();
    let diff: Value = chat.client.get(format!("{api}/file-history/diff")).query(&[("path", &path)]).send().await.unwrap().json().await.unwrap();
    assert_eq!((&diff["before"], &diff["after"]), (&json!("bir iki üç"), &json!("BİR İKİ üç")));
    let revert = || async { chat.client.post(format!("{api}/undo/revert-files")).json(&json!({ "paths": [path] })).send().await.unwrap().json::<Value>().await.unwrap() };
    assert_eq!(revert().await["ok"], true);
    assert_eq!(fs::read_to_string(&file).unwrap(), "bir iki üç", "turdaki bütün düzenlemeler geri alınır");
    let again = revert().await;
    assert!(again["ok"] == false && again["error"].as_str().unwrap().contains("snapshot yok"), "{again}");
    let _ = fs::remove_dir_all(scratch);
}

#[tokio::test]
async fn a_long_upload_name_keeps_its_extension() {
    let chat = LongChat::with_engine("yukleme", 0, scripted_engine(32768, vec![json!({ "content": "x" })]).await).await;
    let api = chat.url.split("/sessions/").next().unwrap();
    let body = json!({ "filename": format!("{}.docx", "uzun ad ".repeat(30)), "content_base64": "YQ==", "session_id": chat.sid });
    let sent: Value = chat.client.post(format!("{api}/upload-drop")).json(&body).send().await.unwrap().json().await.unwrap();
    assert_eq!(sent["ext"], "docx", "{sent}");
    assert!(sent["filename"].as_str().unwrap().len() <= 120);
}

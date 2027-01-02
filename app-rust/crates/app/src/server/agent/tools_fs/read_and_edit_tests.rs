use super::*;

#[test]
fn a_range_of_a_huge_file_can_be_read() {
    let (state, root) = super::super::tests::make_test_state("dev_dosya");
    let file = root.join("dev.log");
    let mut text: String = (1..=1_100_000).map(|i| format!("kayıt {i} çğ\r\n")).collect();
    text.push_str("son satır");
    fs::write(&file, &text).unwrap();
    assert!(text.len() > 16 * 1024 * 1024);
    let read = |args: Value| {
        let mut args = args;
        args["path"] = json!(file.to_string_lossy());
        try_exec_fs_tool(&state, "read_file", &args).unwrap()
    };
    assert_eq!(read(json!({"start_line": 900_000, "end_line": 900_001})), "[Satır 900000..900001 / Toplam 1100001]\n900000: kayıt 900000 çğ\n900001: kayıt 900001 çğ\n");
    assert_eq!(read(json!({"start_line": 1_100_001})), "[Satır 1100001..1100001 / Toplam 1100001]\n1100001: son satır\n");
    let whole = read(json!({}));
    assert!(whole.starts_with("[Satır 1..") && whole.contains("start_line=") && whole.chars().count() < 65_000);
    let next: usize = whole.rsplit_once("start_line=").unwrap().1.split(' ').next().unwrap().parse().unwrap();
    assert!(whole.contains(&format!("\n{}: ", next - 1)) && !whole.contains(&format!("\n{next}: ")));
    assert!(read(json!({"start_line": 5_000_000})).contains("dosya sonunu aşıyor"));
    let _ = fs::remove_dir_all(root);
}

#[test]
fn a_huge_single_line_is_not_read_into_memory() {
    let (state, root) = super::super::tests::make_test_state("dev_satir");
    let file = root.join("tek.json");
    {
        use std::io::Write;
        let mut f = fs::File::create(&file).unwrap();
        f.write_all("ilk\na".as_bytes()).unwrap();
        // Tek sayıda baytla başlar: sınır bir harfin ortasına denk gelir.
        let chunk = "ğ".repeat(1 << 19);
        for _ in 0..300 {
            f.write_all(chunk.as_bytes()).unwrap();
        }
        f.write_all("\nson".as_bytes()).unwrap();
    }
    let read = |args: Value| {
        let mut args = args;
        args["path"] = json!(file.to_string_lossy());
        try_exec_fs_tool(&state, "read_file", &args).unwrap()
    };
    let out = read(json!({ "start_line": 2, "end_line": 2 }));
    assert!(out.starts_with("[Satır 2..2 / Toplam 3]\n2: ağğğ") && out.contains("2. satır 307200 KB, yalnız başı"), "{}", out.chars().take(300).collect::<String>());
    assert!(!out.contains('\u{FFFD}') && !out.contains('Ä') && out.chars().count() < 65_000);
    assert_eq!(read(json!({ "start_line": 3 })), "[Satır 3..3 / Toplam 3]\n3: son\n");
    let all = read(json!({}));
    assert!(all.starts_with("[Satır 1..1 / Toplam 3]\n1: ilk") && all.contains("start_line=2"), "{}", all.chars().take(300).collect::<String>());
    let _ = fs::remove_dir_all(root);

    use std::io::Read;
    let mut endless = std::io::BufReader::new(std::io::repeat(b'a').take(300 << 20));
    let mut line = Vec::new();
    assert_eq!(read_line_start(&mut endless, 1_000, &mut line), Some((300 << 20) - 1_000));
    assert!(line.capacity() < 1 << 20, "{} bayt ayrıldı", line.capacity());
}

#[test]
fn an_undecodable_line_of_a_big_log_is_not_shown_empty() {
    let (state, root) = super::super::tests::make_test_state("bozuk_satir");
    let file = root.join("g.log");
    let mut bytes = "düzgün satır\n".repeat(1_300_000).into_bytes();
    bytes.extend_from_slice(b"HATA\0 kritik kayit\nson\n");
    fs::write(&file, &bytes).unwrap();
    let out = try_exec_fs_tool(&state, "read_file", &json!({ "path": file, "start_line": 1_300_001, "end_line": 1_300_001 })).unwrap();
    assert!(out.contains("kritik kayit"), "{out}");
    let _ = fs::remove_dir_all(root);
}

#[test]
fn a_wrong_name_gets_the_right_one() {
    let (state, root) = super::super::tests::make_test_state("yanlis_ad");
    fs::create_dir_all(root.join("src").join("derin")).unwrap();
    for f in ["src/tools_fs.rs", "src/derin/ayarlar.toml", "src/auth.json"] {
        fs::write(root.join(f), "x").unwrap();
    }
    let read = |p: &str| try_exec_fs_tool(&state, "read_file", &json!({ "path": root.join(p) })).unwrap();
    assert!(read("src/tool_fs.rs").contains("tools_fs.rs"), "{}", read("src/tool_fs.rs"));
    assert!(read("src/tools_fs.ts").contains("tools_fs.rs"));
    assert!(!read("src/auth.jsn").contains("auth.json"), "sır dosyasının adı önerilmez");
    assert!(read("src/bambaska_bir_ad.txt").contains("find_files"));
    let _ = fs::remove_dir_all(root);
}

#[test]
fn an_edit_reports_only_what_changed() {
    let (state, root) = super::super::tests::make_test_state("kisa_fark");
    let file = root.join("a.rs");
    let old: String = (0..60).map(|i| format!("    let x{i} = {i};\n")).collect();
    fs::write(&file, format!("fn a() {{\n{old}}}\n")).unwrap();
    let edit = |args: Value| {
        let mut args = args;
        args["path"] = json!(file.to_string_lossy());
        try_exec_fs_tool(&state, "edit_file", &args).unwrap()
    };
    let out = edit(json!({ "old_text": old, "new_text": old.replace("x7 ", "yedi ") }));
    assert!(out.contains("@@ -8,3 +8,3 @@ Satır 8\n      let x6 = 6;\n-     let x7 = 7;\n+     let yedi = 7;\n      let x8 = 8;\n```"), "{out}");
    assert!(out.chars().count() < 400, "{out}");
    let part = edit(json!({ "old_text": "= 59", "new_text": "= 60" }));
    assert!(part.contains("-     let x59 = 59;\n+     let x59 = 60;"), "satır içi düzenlemede bütün satır görünür: {part}");
    let many = edit(json!({ "old_text": "let ", "new_text": "const ", "replace_all": true }));
    assert!(many.contains("60 değişiklik") && many.matches("@@ -").count() == 3, "{many}");
    let _ = fs::remove_dir_all(root);
}

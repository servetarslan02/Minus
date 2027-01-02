use super::is_protected_windows_path;
use std::path::Path;

#[test]
fn a_call_missing_its_text_leaves_the_file_untouched() {
    use super::try_exec_fs_tool;
    use serde_json::json;
    let (state, root) = super::super::tests::make_test_state("fs_missing_text");
    let file = root.join("dolu.txt");
    std::fs::write(&file, "önemli metin").unwrap();
    let path = file.to_string_lossy().to_string();
    for (tool, args) in [("write_file", json!({"path": path})), ("edit_file", json!({"path": path, "old_text": "önemli"}))] {
        let out = try_exec_fs_tool(&state, tool, &args).unwrap();
        assert!(out.starts_with("Hata:"), "{tool}: {out}");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "önemli metin", "{tool}");
    }
    try_exec_fs_tool(&state, "write_file", &json!({"path": path, "content": ""})).unwrap();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "", "açıkça boş metin yazılabilir");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn protected_windows_path_blocks_windows_unc_ads_device_and_secret_configs() {
    assert!(is_protected_windows_path(Path::new(r"C:\Windows\System32\cmd.exe")));
    assert!(is_protected_windows_path(Path::new(r"\\.\PhysicalDrive0")));
    assert!(is_protected_windows_path(Path::new(r"\\127.0.0.1\C$\Windows\win.ini")));
    assert!(is_protected_windows_path(Path::new(r"\\?\UNC\attacker.invalid\share\secret.txt")));
    assert!(is_protected_windows_path(Path::new(r"C:relative.txt")));
    assert!(is_protected_windows_path(Path::new(r"C:\Users\serve\Minus\not.txt:evilstream")));
    assert!(is_protected_windows_path(Path::new(r"C:\Users\serve\Minus\data\auth.json")));
    assert!(is_protected_windows_path(Path::new(r"C:\Users\serve\Minus\data\auth.json.")));
    assert!(is_protected_windows_path(Path::new(r"C:\Users\serve\Minus\data\auth.json ")));
    assert!(is_protected_windows_path(Path::new(r"C:\Users\serve\Minus\data\cloud-providers.json.")));
    assert!(is_protected_windows_path(Path::new(r"C:\Users\serve\Minus\data\cloud-providers.json")));
    assert!(is_protected_windows_path(Path::new(r"C:\Users\serve\Minus\data\embed-config.json")));
    assert!(is_protected_windows_path(Path::new(r"C:\Users\serve\.ssh\id_rsa")));
    assert!(is_protected_windows_path(Path::new(r"C:\Users\serve\.aws\credentials")));
    assert!(is_protected_windows_path(Path::new(r"C:\Users\serve\.gnupg\secring.gpg")));
    assert!(is_protected_windows_path(Path::new(r"C:\Users\serve\.kube\config")));
    assert!(is_protected_windows_path(Path::new(r"C:\Users\serve\AppData\Local\Google\Chrome\User Data\Default\Cookies")));
    assert!(is_protected_windows_path(Path::new(r"C:\proj\.env")));
    assert!(is_protected_windows_path(Path::new(r"C:\proj\.env.production")));
    assert!(is_protected_windows_path(Path::new(r"C:\proj\server.pem")));
    assert!(is_protected_windows_path(Path::new(r"C:\proj\private.key")));
    assert!(is_protected_windows_path(Path::new(r"C:\proj\minus-memory.db")));
    assert!(is_protected_windows_path(Path::new(r"C:\proj\CON")));
    assert!(is_protected_windows_path(Path::new(r"C:\proj\NUL.txt")));
    assert!(is_protected_windows_path(Path::new(r"C:\proj\COM1")));
    assert!(is_protected_windows_path(Path::new("/etc/shadow")));
    assert!(!is_protected_windows_path(Path::new(r"C:\Users\serve\Minus\README.md")));
}

#[test]
fn edit_file_matcher_handles_crlf_lf_whitespace_and_diagnostics() {
    // 1. CRLF dosya + LF old_text (Windows'ta en sık hata sebebi)
    let crlf_doc = "fn alpha() {\r\n    let x = 1;\r\n    println!(\"{x}\");\r\n}\r\n";
    let (spans, mode) = super::find_edit_spans(crlf_doc, "    let x = 1;\n    println!(\"{x}\");");
    assert_eq!(mode, super::EditMatchMode::NormalizedEol);
    assert_eq!(spans.len(), 1);
    assert_eq!(&crlf_doc[spans[0].0..spans[0].1], "    let x = 1;\r\n    println!(\"{x}\");");

    // 2. Girinti / satır sonu boşluğu farkı (LineTrimmed fallback)
    let (spans_ws, mode_ws) = super::find_edit_spans(crlf_doc, "  let x = 1;  \n  println!(\"{x}\");");
    assert_eq!(mode_ws, super::EditMatchMode::LineTrimmed);
    assert_eq!(spans_ws.len(), 1);

    // 3. Dosya sonu EOL koruması
    assert_eq!(super::normalize_eol_for_file("a\nb\n", true), "a\r\nb\r\n");
    assert_eq!(super::normalize_eol_for_file("a\r\nb\r\n", false), "a\nb\n");

    // 4. Satır numarası kopyalama uyarısı ve en yakın satır ipucu
    let diag = super::build_edit_not_found_diagnostic(
        crlf_doc,
        "2: let x = 999;",
        Path::new("demo.rs"),
    );
    assert!(diag.contains("satır numarası"));
    let diag2 = super::build_edit_not_found_diagnostic(
        crlf_doc,
        "fn alpha() {\n    let x = 999;\n}",
        Path::new("demo.rs"),
    );
    assert!(diag2.contains("fn alpha()"));
}

#[test]
fn decode_text_bytes_handles_utf8_utf16le_utf16be_and_rejects_binary() {
    // 1. UTF-8 with BOM
    let utf8_bom = b"\xEF\xBB\xBFhello world\n";
    assert_eq!(super::decode_text_bytes(utf8_bom).as_deref(), Some("hello world\n"));

    // 2. UTF-16 LE with BOM (PowerShell 5.1 '>' / Out-File çıktısı)
    let mut utf16_le = vec![0xFFu8, 0xFEu8];
    for u in "warning: test\r\n".encode_utf16() {
        utf16_le.extend_from_slice(&u.to_le_bytes());
    }
    assert_eq!(super::decode_text_bytes(&utf16_le).as_deref(), Some("warning: test\r\n"));

    // 3. UTF-16 BE with BOM
    let mut utf16_be = vec![0xFEu8, 0xFFu8];
    for u in "error: fail\n".encode_utf16() {
        utf16_be.extend_from_slice(&u.to_be_bytes());
    }
    assert_eq!(super::decode_text_bytes(&utf16_be).as_deref(), Some("error: fail\n"));

    // 4. Non-UTF-8 ANSI / Windows-1254 text (no NUL bytes) -> lossy decode, never crashes
    let ansi = b"test \xFD\xFE ok\n";
    assert!(super::decode_text_bytes(ansi).unwrap().contains("test"));

    // 5. Genuine binary (NUL bytes without UTF-16 structure) -> None
    let bin = b"\x7FELF\x00\x00\x00\x01\x02\x00\x00\x00";
    assert!(super::decode_text_bytes(bin).is_none());
}

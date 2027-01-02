use super::collect_files_recursive_bounded;

#[test]
fn collect_files_recursive_bounded_respects_depth_and_file_cap() {
    let dir = std::env::temp_dir().join(format!("minus_model_scan_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let deep = dir.join("a").join("b").join("c");
    std::fs::create_dir_all(&deep).unwrap();
    std::fs::write(dir.join("root.gguf"), b"1").unwrap();
    std::fs::write(dir.join("a").join("d1.gguf"), b"2").unwrap();
    std::fs::write(deep.join("d3.gguf"), b"3").unwrap();

    let mut out = Vec::new();
    collect_files_recursive_bounded(&dir, &mut out, 0, 1, 100);
    let names: Vec<String> = out
        .iter()
        .filter_map(|(p, _)| p.file_name().and_then(|n| n.to_str()).map(String::from))
        .collect();
    assert!(names.contains(&"root.gguf".to_string()));
    assert!(names.contains(&"d1.gguf".to_string()));
    assert!(!names.contains(&"d3.gguf".to_string()), "depth > max_depth should be skipped");

    let mut capped = Vec::new();
    collect_files_recursive_bounded(&dir, &mut capped, 0, 5, 1);
    assert_eq!(capped.len(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

use super::*;

#[test]
fn a_big_tree_shows_every_branch_and_counts_the_rest() {
    let (state, root) = super::super::tests::make_test_state("agac");
    for d in 0..12 {
        let dir = root.join(format!("bolum{d:02}")).join("ic");
        fs::create_dir_all(&dir).unwrap();
        for f in 0..90 {
            fs::write(dir.join(format!("d{f:02}.txt")), "").unwrap();
        }
    }
    fs::create_dir_all(root.join("node_modules")).unwrap();
    fs::write(root.join("zz_son.txt"), "").unwrap();
    let tree = |args: Value| try_exec_fs_tool(&state, "directory_tree", &args).unwrap();
    let path = root.to_string_lossy().to_string();
    let out = tree(json!({ "path": path }));
    assert!(out.contains("bolum11/") && out.contains("zz_son.txt") && out.contains(" dosya daha"), "{out}");
    assert!(out.lines().count() <= TREE_MAX_LINES + 2 && !out.contains("node_modules"));
    let shallow = tree(json!({ "path": path, "max_depth": 0 }));
    assert!(shallow.contains("bolum03/") && !shallow.contains("ic/"), "{shallow}");
    let one = tree(json!({ "path": root.join("bolum00") }));
    assert_eq!(one.lines().filter(|l| l.contains(".txt")).count(), 90, "sığan klasör eksiksiz gösterilir");
    let _ = fs::remove_dir_all(root);
}

#[test]
fn a_crowded_folder_lists_its_first_names_in_order() {
    let (state, root) = super::super::tests::make_test_state("kalabalik");
    let dir = root.join("k");
    fs::create_dir_all(&dir).unwrap();
    for i in (0..600).rev() {
        fs::write(dir.join(format!("d{i:03}.txt")), "x").unwrap();
    }
    fs::write(dir.join("auth.json"), "sır").unwrap();
    let out = try_exec_fs_tool(&state, "list_directory", &json!({ "path": dir })).unwrap();
    let names: Vec<&str> = out.lines().filter_map(|l| l.split('\t').nth(1)).collect();
    assert_eq!((names.len(), names[0], names[249]), (250, "d000.txt", "d249.txt"));
    assert!(out.contains("600 öğeden") && !out.contains("auth.json"), "{}", &out[out.len() - 200..]);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn secrets_stay_hidden_from_search_and_find() {
    let (state, root) = super::super::tests::make_test_state("gizli_ara");
    fs::create_dir_all(root.join(".ssh")).unwrap();
    for f in ["auth.json", ".env", "anahtar.pem", ".ssh/config", "acik.txt"] {
        fs::write(root.join(f), "ARANAN").unwrap();
    }
    let path = root.to_string_lossy().to_string();
    for (tool, args) in [("search_files", json!({"path": path, "query": "aranan"})), ("find_files", json!({"path": path, "pattern": "*"})), ("directory_tree", json!({"path": path}))] {
        let out = try_exec_fs_tool(&state, tool, &args).unwrap();
        assert!(out.contains("acik.txt"), "{tool}: {out}");
        for secret in ["auth.json", ".env", "anahtar.pem", "config"] {
            assert!(!out.contains(secret), "{tool} {secret}: {out}");
        }
    }
    let _ = fs::remove_dir_all(root);
}

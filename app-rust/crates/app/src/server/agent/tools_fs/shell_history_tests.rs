use super::*;

#[test]
fn a_file_a_command_names_outside_its_folder_can_be_undone() {
    let (state, root) = super::super::tests::make_test_state("komut_disari");
    let (cwd, out) = (root.join("ic"), root.join("dış klasör"));
    fs::create_dir_all(&cwd).unwrap();
    fs::create_dir_all(&out).unwrap();
    let file = out.join("not defteri.txt");
    fs::write(&file, "eski").unwrap();
    let command = format!("Remove-Item \"{}\"", file.display());
    let done = with_shell_history(&state, None, &cwd, &command, || {
        fs::remove_file(&file).unwrap();
        ToolExecResult::from_text("ok".into(), 1)
    });
    assert_eq!(done.file_changes[0]["kind"], "deleted", "{:?}", done.file_changes);
    // Jokerli ya da bütün klasörü anan komut da geri alınabilir.
    let other = out.join("alt").join("b.txt");
    fs::create_dir_all(out.join("alt")).unwrap();
    for command in [format!("Remove-Item \"{}\\alt\\*.txt\"", out.display()), format!("Remove-Item -Recurse \"{}\"", out.join("alt").display())] {
        fs::create_dir_all(out.join("alt")).unwrap();
        fs::write(&other, "b").unwrap();
        with_shell_history(&state, None, &cwd, &command, || {
            fs::remove_dir_all(out.join("alt")).unwrap();
            ToolExecResult::from_text("ok".into(), 1)
        });
        assert!(crate::v4::system::global_file_history().undo_last_turn(&other).unwrap(), "{command}");
        assert_eq!(fs::read_to_string(&other).unwrap(), "b");
    }
    assert!(crate::v4::system::global_file_history().undo_last_turn(&file).unwrap());
    assert_eq!(fs::read_to_string(&file).unwrap(), "eski");
    let _ = fs::remove_dir_all(root);
}

#[test]
fn what_a_command_changed_can_be_undone() {
    let (state, root) = super::super::tests::make_test_state("kabuk_gecmis");
    let file = root.join("ayar.txt");
    fs::write(&file, "ilk hâl").unwrap();
    let out = with_shell_history(&state, None, &root, "", || {
        fs::write(&file, "komut yazdı").unwrap();
        ToolExecResult::success("tamam".into(), 1)
    });
    assert_eq!(out.combined, "tamam");
    assert!(crate::v4::system::global_file_history().undo_last_turn(&file).unwrap());
    assert_eq!(fs::read_to_string(&file).unwrap(), "ilk hâl");
    let _ = fs::remove_dir_all(root);
}

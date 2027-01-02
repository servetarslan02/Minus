use super::*;

#[test]
fn linked_model_files_are_seen_with_their_real_size() {
    let dir = std::env::temp_dir().join(format!("minus_hf_links_{}", std::process::id()));
    let (blobs, snapshot) = (dir.join("blobs"), dir.join("snapshots"));
    fs::create_dir_all(&blobs).unwrap();
    fs::create_dir_all(&snapshot).unwrap();
    fs::write(blobs.join("abc"), vec![0u8; 4096]).unwrap();
    #[cfg(windows)]
    let linked = std::os::windows::fs::symlink_file(blobs.join("abc"), snapshot.join("m.gguf"));
    #[cfg(unix)]
    let linked = std::os::unix::fs::symlink(blobs.join("abc"), snapshot.join("m.gguf"));
    let mut found = Vec::new();
    collect_files_recursive_bounded(&snapshot, &mut found, 0, 3, 10);
    // Windows bağlantı açmaya izin vermiyorsa (geliştirici kipi kapalı) sınanacak bir şey yoktur.
    if linked.is_ok() {
        assert_eq!(found, [(snapshot.join("m.gguf"), 4096)]);
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_model_is_offered_the_image_file_beside_it() {
    let repo = [PathBuf::from("r/Q4/mmproj-F16.gguf"), PathBuf::from("r/Q3/mmproj-F16.gguf")];
    assert_eq!(mmproj_for(Path::new("r/Q3/m.gguf"), &repo).unwrap(), repo[1].to_string_lossy());
    assert_eq!(mmproj_for(Path::new("r/m.gguf"), &repo).unwrap(), repo[0].to_string_lossy());
    assert_eq!(mmproj_for(Path::new("r/m.gguf"), &[]), None);
}

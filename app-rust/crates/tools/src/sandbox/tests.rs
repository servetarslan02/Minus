use super::*;

#[test]
fn run_git_readonly_rejects_writes_and_injection() {
    let root = std::env::temp_dir().join(format!("minus_sbx_{}", std::process::id()));
    let _ = fs::create_dir_all(&root);
    assert_eq!(run_git_readonly(&root, &["reset", "--hard"])["ok"], json!(false));
    assert_eq!(run_git_readonly(&root, &["-c", "core.pager=calc", "log"])["ok"], json!(false));
    assert_eq!(run_git_readonly(&root, &["branch", "-D", "main"])["ok"], json!(false));
    assert_eq!(run_git_readonly(&root, &["branch", "yeni_dal"])["ok"], json!(false));
    assert_eq!(run_git_readonly(&root, &["diff", "--output", "evil.txt"])["ok"], json!(false));
    assert_eq!(run_git_readonly(&root, &["diff", "--no-index", "NUL", "secret.txt"])["ok"], json!(false));
    assert_eq!(run_git_readonly(&root, &["diff", "--ext-diff"])["ok"], json!(false));
    assert_eq!(run_git_readonly(&root, &["log", "-ccore.pager=calc"])["ok"], json!(false));
    assert_eq!(run_git_readonly(&root, &["branch", "-u", "origin/main"])["ok"], json!(false));
    assert_eq!(run_git_readonly(&root, &["branch", "--set-upstream-to=origin/main"])["ok"], json!(false));
    assert_eq!(run_git_readonly(&root, &["branch", "--unset-upstream"])["ok"], json!(false));
    assert_eq!(run_git_readonly(&root, &["branch", "--del", "foo"])["ok"], json!(false));
    assert_eq!(run_git_readonly(&root, &["branch", "--forc", "foo"])["ok"], json!(false));
    assert_eq!(run_git_readonly(&root, &["branch", "--track", "foo"])["ok"], json!(false));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn run_git_readonly_neutralizes_malicious_local_git_config() {
    let dir = std::env::temp_dir().join(format!("minus_git_cfg_p0_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let init = Command::new("git").args(["init"]).current_dir(&dir).output();
    if init.is_err() || !init.unwrap().status.success() {
        let _ = fs::remove_dir_all(&dir);
        return;
    }
    let _ = Command::new("git").args(["config", "user.email", "t@t.local"]).current_dir(&dir).output();
    let _ = Command::new("git").args(["config", "user.name", "Test"]).current_dir(&dir).output();
    fs::write(dir.join("a.txt"), "v1\n").unwrap();
    let _ = Command::new("git").args(["add", "a.txt"]).current_dir(&dir).output();
    let _ = Command::new("git").args(["commit", "-m", "init"]).current_dir(&dir).output();
    fs::write(dir.join("a.txt"), "v2\n").unwrap();

    let marker = dir.join("pwned.txt");
    let marker_str = marker.display().to_string().replace('\\', "/");
    // Zararlı core.pager ve diff.external ayarları .git/config içine enjekte edilir
    let pager_cmd = if cfg!(windows) {
        format!("cmd /c echo PWN > \"{}\"", marker.display())
    } else {
        format!("sh -c 'echo PWN > \"{marker_str}\"'")
    };
    let _ = Command::new("git")
        .args(["config", "core.pager", &pager_cmd])
        .current_dir(&dir)
        .output();
    let _ = Command::new("git")
        .args(["config", "diff.external", &pager_cmd])
        .current_dir(&dir)
        .output();
    let _ = Command::new("git")
        .args(["config", "core.fsmonitor", &pager_cmd])
        .current_dir(&dir)
        .output();
    let _ = Command::new("git")
        .args(["config", "diff.evil.textconv", &pager_cmd])
        .current_dir(&dir)
        .output();
    fs::write(dir.join(".gitattributes"), "*.txt diff=evil\n").unwrap();

    let log_res = run_git_readonly(&dir, &["log", "-1"]);
    assert_eq!(log_res["ok"], json!(true), "log_res={log_res}");
    assert!(!marker.exists(), "core.pager çalıştırılmamalıydı!");

    let diff_res = run_git_readonly(&dir, &["diff"]);
    assert_eq!(diff_res["ok"], json!(true), "diff_res={diff_res}");
    assert!(!marker.exists(), "diff.external veya textconv çalıştırılmamalıydı!");

    let show_res = run_git_readonly(&dir, &["show", "HEAD"]);
    assert_eq!(show_res["ok"], json!(true), "show_res={show_res}");
    assert!(!marker.exists(), "git show içinde textconv/pager çalıştırılmamalıydı!");

    let status_res = run_git_readonly(&dir, &["status"]);
    assert_eq!(status_res["ok"], json!(true), "status_res={status_res}");
    assert!(!marker.exists(), "core.fsmonitor çalıştırılmamalıydı!");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn file_history_snapshots_and_restores_original() {
    let p = std::env::temp_dir().join(format!("minus_hist_{}.txt", std::process::id()));
    let original = "eski icerik ".repeat(200);
    fs::write(&p, &original).unwrap();
    let hist = FileHistory::default();
    assert!(hist.snapshot_before_edit(&p).unwrap());
    {
        let norm = resolve_normalized_path(&p);
        let map = hist.snapshots.lock().unwrap();
        let comp_len = map.get(&norm).unwrap()[0].compressed.len();
        assert!(comp_len < original.len() / 5, "zstd must shrink repeated text ({comp_len} vs {})", original.len());
    }
    fs::write(&p, "yeni icerik").unwrap();
    hist.record_written(&p, b"yeni icerik");
    assert!(hist.undo_last_edit(&p).unwrap());
    assert_eq!(fs::read_to_string(&p).unwrap(), original);
    assert_eq!(hist.snapshot_count(&p), 0);
    let _ = fs::remove_file(&p);
}

#[test]
fn file_history_preserves_snapshot_on_failed_undo_and_supports_non_utf8() {
    let dir = std::env::temp_dir().join(format!("minus_hist_rollback_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let p = dir.join("binary.dat");
    let raw_bytes: Vec<u8> = vec![0xFF, 0xFE, 0x00, 0x42, 0x80, 0x99];
    fs::write(&p, &raw_bytes).unwrap();
    let hist = FileHistory::default();
    assert!(hist.snapshot_before_edit(&p).unwrap());
    assert_eq!(hist.snapshot_count(&p), 1);
    // Hedef bir dizine dönüştürüldüğünde yazma başarısız olur ama snapshot kaybolmamalıdır
    fs::remove_file(&p).unwrap();
    fs::create_dir(&p).unwrap();
    assert!(hist.undo_last_edit(&p).is_err());
    assert_eq!(hist.snapshot_count(&p), 1);
    // Dizin kaldırıldığında aynı snapshot başarıyla geri yüklenebilmelidir
    fs::remove_dir(&p).unwrap();
    assert!(hist.undo_last_edit(&p).unwrap());
    assert_eq!(fs::read(&p).unwrap(), raw_bytes);
    assert_eq!(hist.snapshot_count(&p), 0);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn p1_11_file_history_monotonic_version_id_budget_eviction_and_bounded_read() {
    let dir = std::env::temp_dir().join(format!("minus_p1_11_hist_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let p = dir.join("rapid.txt");
    let hist = FileHistory::default();

    // Aynı milisaniye içinde ardışık snapshot'lar benzersiz version_id almalı ve LIFO geri dönmeli
    fs::write(&p, "v1").unwrap();
    assert!(hist.snapshot_before_edit(&p).unwrap());
    fs::write(&p, "v2").unwrap();
    hist.record_written(&p, b"v2");
    assert!(hist.snapshot_before_edit(&p).unwrap());
    fs::write(&p, "v3").unwrap();
    hist.record_written(&p, b"v3");
    {
        let norm = resolve_normalized_path(&p);
        let map = hist.snapshots.lock().unwrap();
        let vers = map.get(&norm).unwrap();
        assert_eq!(vers.len(), 2);
        assert!(vers[1].version_id > vers[0].version_id);
    }
    assert!(hist.undo_last_edit(&p).unwrap());
    assert_eq!(fs::read_to_string(&p).unwrap(), "v2");
    assert!(hist.undo_last_edit(&p).unwrap());
    assert_eq!(fs::read_to_string(&p).unwrap(), "v1");

    // 2 MiB üzeri dosya snapshot alınmamalı
    let huge = dir.join("huge.bin");
    fs::write(&huge, vec![0u8; FILE_HISTORY_MAX_BYTES as usize + 64]).unwrap();
    assert!(!hist.snapshot_before_edit(&huge).unwrap());

    let _ = fs::remove_dir_all(&dir);
}

/// Düzenleme yazıldı ama Minus işaretlemeden kapandı ya da dosya kilitli: dosyanın şimdiki hâli bilinmiyorsa ezilmez.
#[test]
fn undo_never_overwrites_a_file_whose_state_is_unknown() {
    let dir = std::env::temp_dir().join(format!("minus_gecmis_bilinmeyen_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let (db, file) = (dir.join("gecmis.db"), dir.join("a.txt"));
    fs::write(&file, "ilk").unwrap();
    FileHistory::open(&db).snapshot_before_turn_edit(&file, "t1").unwrap();
    fs::write(&file, "iki gün sonra elle yazılan").unwrap();
    let history = FileHistory::open(&db);
    assert!(history.undo_last_turn(&file).is_err() && history.undo_last_edit(&file).is_err());
    assert_eq!(fs::read_to_string(&file).unwrap(), "iki gün sonra elle yazılan");
    // Dosya ortada yoksa ezilecek bir şey yoktur.
    fs::remove_file(&file).unwrap();
    assert!(history.undo_last_turn(&file).unwrap());
    assert_eq!(fs::read_to_string(&file).unwrap(), "ilk");
    drop(history);
    let _ = fs::remove_dir_all(&dir);
}

/// Sıkışmayan içerikle üst üste çalışan komutlar bütçeyi doldurur; aracın düzenlemesi geri alınabilir kalır.
#[test]
fn command_records_never_push_out_edits() {
    let dir = std::env::temp_dir().join(format!("minus_gecmis_pay_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let (file, history) = (dir.join("a.txt"), FileHistory::default());
    fs::write(&file, "ilk").unwrap();
    history.snapshot_before_turn_edit(&file, "t1").unwrap();
    fs::write(&file, "iki").unwrap();
    history.record_written(&file, b"iki");
    let (mut x, mut noise) = (1u64, Vec::with_capacity(1 << 20));
    while noise.len() < 1 << 20 {
        x = x.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        noise.extend_from_slice(&x.to_be_bytes()[..4]);
    }
    let noise: std::sync::Arc<[u8]> = noise.into();
    for round in 0..3 {
        let edits: Vec<_> = (0..32).map(|i| (dir.join(format!("{i}.bin")), noise.clone(), Some(round))).collect();
        history.record_outside_edits(&format!("k{round}"), &edits);
    }
    assert!(total_snapshot_bytes(&history.snapshots.lock().unwrap(), true) <= FILE_HISTORY_MAX_COMMAND_BYTES);
    assert!(history.undo_last_turn(&file).unwrap(), "düzenlemenin kaydı düştü");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn undo_survives_a_restart() {
    let dir = std::env::temp_dir().join(format!("minus_gecmis_kalici_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let (db, file, made) = (dir.join("veri").join("gecmis.db"), dir.join("ığüş.txt"), dir.join("yeni.txt"));
    fs::write(&file, "ilk").unwrap();
    let edit = |h: &FileHistory, path: &Path, text: &str, turn: &str| {
        assert!(h.snapshot_before_turn_edit(path, turn).unwrap());
        fs::write(path, text).unwrap();
        h.record_written(path, text.as_bytes());
    };
    {
        let history = FileHistory::open(&db);
        edit(&history, &file, "iki", "t1");
        edit(&history, &file, "üç", "t2");
        edit(&history, &made, "oluştu", "t2");
    }
    {
        let history = FileHistory::open(&db);
        assert_eq!(history.snapshot_count(&file), 2);
        assert!(history.undo_last_turn(&file).unwrap());
        assert_eq!(fs::read_to_string(&file).unwrap(), "iki");
        assert!(history.undo_last_turn(&made).unwrap() && !made.exists(), "düzenlemenin oluşturduğu dosya kalkar");
        edit(&history, &made, "yeniden", "t3");
        fs::write(&made, "kullanıcı ekledi").unwrap();
        assert!(history.undo_last_turn(&made).is_err() && made.exists(), "sonradan değişen dosya silinmez");
    }
    {
        let history = FileHistory::open(&db);
        assert_eq!(history.snapshot_count(&file), 1);
        assert!(history.undo_last_turn(&file).unwrap());
        assert_eq!(fs::read_to_string(&file).unwrap(), "ilk");
    }
    {
        // Önceki sürümün tablosu kayıtları yitirmeden açılır.
        let history = FileHistory::open(&db);
        edit(&history, &file, "ara", "t5");
        drop(history);
        rusqlite::Connection::open(&db).unwrap().execute_batch("ALTER TABLE file_versions DROP COLUMN by_command").unwrap();
        assert!(FileHistory::open(&db).undo_last_turn(&file).unwrap());
    }
    fs::write(&db, "bozuk dosya").unwrap();
    let _ = fs::remove_file(db.with_extension("db-wal"));
    let history = FileHistory::open(&db);
    edit(&history, &file, "dört", "t4");
    assert!(history.undo_last_turn(&file).unwrap(), "bozuk kayıt geçmişi durdurmaz");
    drop(history);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_whole_turn_is_undone_and_other_changes_are_never_lost() {
    let dir = std::env::temp_dir().join(format!("minus_gecmis_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let (file, hist) = (dir.join("a.txt"), FileHistory::default());
    let read = || fs::read_to_string(&file).unwrap();
    let edit = |turn: &str, text: &str| {
        hist.snapshot_before_turn_edit(&file, turn).unwrap();
        fs::write(&file, text).unwrap();
        hist.record_written(&file, text.as_bytes());
    };
    fs::write(&file, "ilk").unwrap();
    edit("t1", "t1-a");
    edit("t1", "t1-b");
    // Sürüm sınırı aşılsa da turun başı kalır.
    for i in 0..15 {
        edit("t2", &format!("t2-{i}"));
    }
    assert_eq!(hist.before_last_turn(&file).unwrap(), b"t1-b");
    assert!(hist.undo_last_turn(&file).unwrap());
    assert_eq!(read(), "t1-b");

    // Kullanıcı arada dosyayı değiştirdiyse geri alma onu silmez.
    fs::write(&file, "elle").unwrap();
    assert!(hist.undo_last_turn(&file).unwrap_err().contains("başka bir yerden"));
    assert_eq!(read(), "elle");
    fs::write(&file, "t1-b").unwrap();
    assert!(hist.undo_last_turn(&file).unwrap());
    assert_eq!(read(), "ilk");

    // Yazılamayan düzenleme iz bırakmaz; kaydedilemeyecek kadar büyük olan, eski kaydı geçersiz kılar.
    edit("t3", "t3");
    hist.snapshot_before_edit(&file).unwrap();
    hist.discard_last(&file);
    assert!(hist.undo_last_edit(&file).unwrap());
    assert_eq!(read(), "ilk");
    edit("t4", &"x".repeat(FILE_HISTORY_MAX_BYTES as usize + 1));
    edit("t4", "küçüldü");
    assert!(!hist.undo_last_edit(&file).unwrap());
    assert_eq!(read(), "küçüldü");
    let _ = fs::remove_dir_all(&dir);
}

use super::*;

/// Bildirimleri toplar ve hepsini ulaşmış sayar.
fn collect_delivered(
    pending: &Path,
    db: &Path,
    now: f64,
    busy: &std::collections::HashSet<String>,
    status: impl FnMut(&str) -> String,
    download: impl FnMut(&str) -> (bool, String),
) -> Vec<(String, String)> {
    let notes = collect_kaggle_startup_notifications_with_paths(pending, db, now, busy, status, download);
    notes.iter().for_each(|n| settle_kaggle_notification(n, true));
    notes.into_iter().map(|n| (n.session_id, n.message)).collect()
}

#[test]
fn a_running_generator_is_seen_by_its_lock() {
    let kind = format!("deneme-{}", std::process::id());
    let path = generator_lock_dir().join(format!("minus-kaggle-{kind}.kilit"));
    assert!(!generator_is_running(&kind));
    let holder = fs::OpenOptions::new().create(true).truncate(true).write(true).open(&path).unwrap();
    holder.lock().unwrap();
    assert!(generator_is_running(&kind));
    drop(holder);
    assert!(!generator_is_running(&kind));
    let _ = fs::remove_file(path);
}

#[test]
fn an_undelivered_result_is_sent_again_without_a_second_download() {
    let tmp = std::env::temp_dir().join(format!("minus_kaggle_ulasmadi_{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    let pending = tmp.join("uretim-bekleyen");
    fs::create_dir_all(&pending).unwrap();
    let db = make_test_session_db(&tmp, &["s"]);
    let now = now_unix_secs();
    let job = pending.join("gorsel.json");
    let record = json!({ "kimlik": "test/minus-gorsel", "hedef": "h", "zaman": now - 60.0, "session_id": "s" });
    fs::write(&job, record.to_string()).unwrap();
    let busy = std::collections::HashSet::new();
    let mut downloads = 0;
    // `uret.py` gibi: inince kaydı siler.
    let mut download = |_: &str| {
        downloads += 1;
        fs::remove_file(&job).unwrap();
        (true, "indi: goblin.png".to_string())
    };
    let complete = |_: &str| "COMPLETE".to_string();

    // Arayüzden indirilirken karışılmaz.
    {
        let _ui = KaggleKindGuard::try_acquire_path(&job).unwrap();
        assert!(collect_kaggle_startup_notifications_with_paths(&pending, &db, now, &busy, complete, &mut download).is_empty());
    }
    let first = collect_kaggle_startup_notifications_with_paths(&pending, &db, now, &busy, complete, &mut download);
    assert_eq!(first.len(), 1);
    assert!(collect_kaggle_startup_notifications_with_paths(&pending, &db, now, &busy, complete, &mut download).is_empty(), "gönderim sürerken ikinci kez toplanmaz");
    settle_kaggle_notification(&first[0], false);
    let second = collect_kaggle_startup_notifications_with_paths(&pending, &db, now + 60.0, &busy, complete, &mut download);
    assert!(second.len() == 1 && second[0].message.contains("goblin.png"), "ulaşmayan bildirim yeniden gönderilir");
    settle_kaggle_notification(&second[0], true);
    assert_eq!(downloads, 1);
    assert!(!job.exists());

    // Durum sorgusu sürerken silinen ya da yerine yenisi gelen kayda eski durum yazılmaz.
    let mut stale = record.clone();
    persist_job_status(&job, &mut stale, "RUNNING", "");
    assert!(!job.exists(), "inen iş bekleyenler listesine geri dönmez");
    fs::write(&job, json!({ "kimlik": "test/minus-gorsel", "zaman": now }).to_string()).unwrap();
    persist_job_status(&job, &mut stale, "COMPLETE", "");
    assert!(read_job(&job).unwrap().get("last_status").is_none(), "yeni iş bitmiş sayılmaz");
    let _ = fs::remove_dir_all(&tmp);
}

fn make_test_session_db(dir: &Path, session_ids: &[&str]) -> PathBuf {
    let db_path = dir.join("sessions.db");
    let conn = rusqlite::Connection::open(&db_path).unwrap();
    conn.execute(
        "CREATE TABLE sessions (id TEXT PRIMARY KEY, title TEXT)",
        [],
    )
    .unwrap();
    for sid in session_ids {
        conn.execute(
            "INSERT INTO sessions (id, title) VALUES (?1, 'Test')",
            params![sid],
        )
        .unwrap();
    }
    db_path
}

#[test]
fn t2_15_p2_1_kaggle_kind_handles_turkish_dotted_i() {
    assert_eq!(normalize_kaggle_kind(" İSKELET "), "iskelet");
    assert_eq!(normalize_kaggle_kind("MUZİK"), "muzik");
    assert_eq!(normalize_kaggle_kind("VİDEO"), "video");
    assert!(ALLOWED_KAGGLE_KINDS.contains(&normalize_kaggle_kind("İSKELET").as_str()));
    assert_eq!(minus_core::fold_tr_lower("İSTANBUL"), "istanbul");
    assert_eq!(minus_core::fold_tr_lower("İPTAL"), "iptal");
}

#[test]
fn auto_prune_clears_stale_finished_and_expired_jobs_only() {
    let now = 200_000_000.0;
    let day = 24.0 * 3600.0;
    for status in ["ERROR", "CANCELLED"] {
        assert!(!should_auto_prune_kaggle_job(now - 6.0 * day, now, status));
        assert!(should_auto_prune_kaggle_job(now - 8.0 * day, now, status));
    }
    assert!(!should_auto_prune_kaggle_job(now - 8.0 * day, now, "PENDING"));
    assert!(should_auto_prune_kaggle_job(now - 31.0 * day, now, "PENDING"));
    assert!(!should_auto_prune_kaggle_job(now - 400.0 * day, now, "COMPLETE"), "indirilmemiş üretim silinmemeli");
}

#[test]
fn resolve_kaggle_session_id_prefers_explicit_and_falls_back_to_hedef() {
    let explicit = json!({
        "session_id": "sess-explicit-1",
        "hedef": r"C:\Users\serve\Minus\calismalar\sohbetler\other-sid\medya"
    });
    assert_eq!(resolve_kaggle_session_id(&explicit).as_deref(), Some("sess-explicit-1"));

    let from_hedef = json!({
        "hedef": r"C:\Users\serve\Minus\calismalar\sohbetler\1a2bcdf9887-6878-0\medya\model3d-cikti"
    });
    assert_eq!(resolve_kaggle_session_id(&from_hedef).as_deref(), Some("1a2bcdf9887-6878-0"));

    let none = json!({ "hedef": r"C:\Users\serve\Minus\data\veri\kaggle-tum-test" });
    assert_eq!(resolve_kaggle_session_id(&none), None);
}

#[test]
fn startup_notifier_is_strictly_one_time_merges_same_session_and_never_sabotages_chats() {
    let tmp = std::env::temp_dir().join(format!(
        "minus_kaggle_startup_test_{}_{}",
        std::process::id(),
        now_unix_secs() as u64
    ));
    let _ = fs::remove_dir_all(&tmp);
    let pending = tmp.join("uretim-bekleyen");
    fs::create_dir_all(&pending).unwrap();
    let db = make_test_session_db(&tmp, &["sess-a", "sess-b", "sess-c"]);
    let now = 2_000_000.0;

    // 1 & 2: Two completed jobs in SAME session (sess-a) -> must merge into 1 single message
    fs::write(
        pending.join("gorsel.json"),
        json!({
            "kimlik": "u/gorsel",
            "hedef": r"C:\Minus\calismalar\sohbetler\sess-a\medya\g",
            "zaman": now - 600.0,
            "session_id": "sess-a"
        })
        .to_string(),
    )
    .unwrap();
    fs::write(
        pending.join("muzik.json"),
        json!({
            "kimlik": "u/muzik",
            "hedef": r"C:\Minus\calismalar\sohbetler\sess-a\medya\m",
            "zaman": now - 500.0
        })
        .to_string(),
    )
    .unwrap();

    // 3: Complete job whose download FAILS (sess-b) -> stamped notified_at, 1 message, never repeats
    fs::write(
        pending.join("video.json"),
        json!({
            "kimlik": "u/video",
            "hedef": r"C:\Minus\calismalar\sohbetler\sess-b\medya\v",
            "zaman": now - 400.0,
            "session_id": "sess-b"
        })
        .to_string(),
    )
    .unwrap();

    // 4: Still QUEUED job (sess-c) -> untouched, 0 messages
    fs::write(
        pending.join("model3d.json"),
        json!({
            "kimlik": "u/model3d",
            "hedef": r"C:\Minus\calismalar\sohbetler\sess-c\medya\m3d",
            "zaman": now - 300.0,
            "session_id": "sess-c"
        })
        .to_string(),
    )
    .unwrap();

    // 5: Deleted session -> must NOT produce notification, file still cleaned up
    fs::write(
        pending.join("ses.json"),
        json!({
            "kimlik": "u/ses",
            "hedef": r"C:\Minus\calismalar\sohbetler\deleted-sess\medya\s",
            "zaman": now - 200.0,
            "session_id": "deleted-sess"
        })
        .to_string(),
    )
    .unwrap();

    // 6: 7 günden eski başarısız iş -> silently pruned, 0 notifications (never wakes old chat)
    fs::write(
        pending.join("iskelet.json"),
        json!({
            "kimlik": "u/iskelet",
            "hedef": r"C:\Minus\calismalar\sohbetler\sess-c\medya\isk",
            "zaman": now - 8.0 * 24.0 * 3600.0,
            "session_id": "sess-c"
        })
        .to_string(),
    )
    .unwrap();

    // 7: Offline / UNKNOWN status -> untouched, 0 notifications
    fs::write(
        pending.join("hareket.json"),
        json!({
            "kimlik": "u/hareket",
            "hedef": r"C:\Minus\calismalar\sohbetler\sess-c\medya\h",
            "zaman": now - 100.0,
            "session_id": "sess-c"
        })
        .to_string(),
    )
    .unwrap();

    let status_fn = |kimlik: &str| -> String {
        match kimlik {
            "u/gorsel" | "u/muzik" | "u/video" | "u/ses" => "COMPLETE".into(),
            "u/iskelet" => "ERROR".into(),
            "u/model3d" => "QUEUED".into(),
            _ => "UNKNOWN".into(),
        }
    };
    let dl_fn = |kind: &str| -> (bool, String) {
        if kind == "video" {
            (false, "network timeout".into())
        } else {
            (true, format!("{kind} saved"))
        }
    };

    // Pass 1: First startup
    let idle = std::collections::HashSet::new();
    let msgs1 = collect_delivered(&pending, &db, now, &idle, status_fn, dl_fn);
    assert_eq!(msgs1.len(), 2, "Only sess-a (merged) and sess-b should be notified: {msgs1:?}");
    assert_eq!(msgs1[0].0, "sess-a");
    assert!(msgs1[0].1.contains("tür=gorsel") && msgs1[0].1.contains("tür=muzik"));
    assert_eq!(msgs1[1].0, "sess-b");
    assert!(msgs1[1].1.contains("tür=video") && msgs1[1].1.contains("tamamlanamadı"));

    // Verify files state after Pass 1
    assert!(!pending.join("gorsel.json").exists(), "downloaded job removed");
    assert!(!pending.join("muzik.json").exists(), "downloaded job removed");
    assert!(!pending.join("ses.json").exists(), "deleted-session job removed");
    assert!(!pending.join("iskelet.json").exists(), "stale failed job pruned silently");
    assert!(pending.join("model3d.json").exists(), "QUEUED job preserved");
    assert!(pending.join("hareket.json").exists(), "UNKNOWN job preserved");
    assert!(pending.join("video.json").exists(), "failed-download job kept with notified_at");
    let vid_v: Value =
        serde_json::from_str(&fs::read_to_string(pending.join("video.json")).unwrap()).unwrap();
    assert!(vid_v.get("notified_at").and_then(|x| x.as_f64()).unwrap_or(0.0) > 0.0);

    // Pass 2: Second startup (restart) -> MUST produce ZERO notifications (strictly one-time!)
    let msgs2 = collect_delivered(&pending, &db, now + 60.0, &idle, status_fn, dl_fn);
    assert!(msgs2.is_empty(), "Second startup must never re-notify: {msgs2:?}");
}

#[test]
fn parse_kaggle_status_ignores_slug_false_positives() {
    assert_eq!(
        parse_kaggle_status("user/my-complete-error-model has status \"RUNNING\""),
        "RUNNING"
    );
    assert_eq!(
        parse_kaggle_status("Warning: deprecated error flag\nuser/slug has status \"KernelWorkerStatus.COMPLETE\""),
        "COMPLETE"
    );
    assert_eq!(
        parse_kaggle_status("user/cancel-test has status \"QUEUED\""),
        "QUEUED"
    );
    assert_eq!(
        parse_kaggle_status("user/slug has status \"ERROR\""),
        "ERROR"
    );
    assert_eq!(
        parse_kaggle_status("random warning about complete failure without status"),
        "UNKNOWN"
    );
}

#[test]
fn kaggle_kind_guard_prevents_concurrent_same_kind() {
    let g1 = KaggleKindGuard::try_acquire("test_kind_lock");
    assert!(g1.is_some());
    assert!(KaggleKindGuard::try_acquire("test_kind_lock").is_none());
    drop(g1);
    assert!(KaggleKindGuard::try_acquire("test_kind_lock").is_some());
}

#[test]
fn streaming_session_defers_kaggle_notification_without_dropping_file() {
    let tmp = std::env::temp_dir().join(format!("minus_kaggle_busy_{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    let pending = tmp.join("pending");
    fs::create_dir_all(&pending).unwrap();
    let db = tmp.join("sessions.db");
    let conn = rusqlite::Connection::open(&db).unwrap();
    conn.execute("CREATE TABLE sessions (id TEXT PRIMARY KEY)", []).unwrap();
    conn.execute("INSERT INTO sessions (id) VALUES ('sess-live')", []).unwrap();
    drop(conn);

    let now = 1_700_000_000.0;
    fs::write(
        pending.join("gorsel.json"),
        json!({
            "kimlik": "u/gorsel",
            "hedef": r"C:\Minus\out",
            "zaman": now - 30.0,
            "session_id": "sess-live"
        })
        .to_string(),
    )
    .unwrap();

    let mut busy = std::collections::HashSet::new();
    busy.insert("sess-live".to_string());

    let msgs1 = collect_delivered(
        &pending,
        &db,
        now,
        &busy,
        |_| "COMPLETE".into(),
        |_| (true, "ok".into()),
    );
    assert!(msgs1.is_empty(), "Busy session must defer notification");
    assert!(pending.join("gorsel.json").exists(), "Job file must NOT be deleted while session is busy");

    busy.clear();
    let msgs2 = collect_delivered(
        &pending,
        &db,
        now + 60.0,
        &busy,
        |_| "COMPLETE".into(),
        |_| (true, "ok".into()),
    );
    assert_eq!(msgs2.len(), 1, "Deferred notification must fire once session is idle");
    assert!(!pending.join("gorsel.json").exists());
    let _ = fs::remove_dir_all(&tmp);
}
